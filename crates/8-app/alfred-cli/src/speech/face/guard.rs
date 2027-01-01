//! Полный доступ на лице: красная точка, красная строка и красное окно.
//!
//! Согласие бывает одно: целая строка `yes` с номером этого окна от того процесса, который окно
//! показал. Лица нет, оно занято, спрятано, упало, молчит или ответило не о том: всё это «не
//! показано», и зовущий узнаёт об этом всегда. Сами вызовы ничего не ждут.
//!
//! Зовут из любого потока, своей копией [`Face`]:
//!
//! ```text
//! let warned = face.warn("Отправлю Ивану", THREE_SECONDS);
//! if warned.shown(SOON) { ждать «стоп» три секунды } else { строки хозяин не видел }
//! drop(warned);
//!
//! let on = face.ask_full(title, text, yes, no).recv() == Ok(true);
//! face.full_access(on);
//! ```

use std::cell::Cell;
use std::io::{BufRead as _, BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_exec::{Alarm, Sign};
use serde_json::{Value, json};

use super::grips::{self, Grips};
use super::{Face, Post};

/// Длиннее строку не прочесть раньше, чем выйдет её срок.
const MOST_TEXT: usize = 120;
/// Лицо закрывает окно само через минуту молчания хозяина. Дольше молчит только зависшее.
const SILENT: Duration = Duration::from_secs(90);
/// Длиннее ответ лица не бывает.
const LONGEST: u64 = 256;

/// Красная строка. Она на экране, пока это значение живо, и не дольше своего срока.
#[must_use = "уроненная строка сразу уходит с экрана"]
pub(crate) struct Warned {
    said: Receiver<Said>,
    seen: Cell<bool>,
    _need: Need,
}

impl Warned {
    /// Дождаться, пока строку можно прочесть, но не дольше `within`. `false`: хозяин её не видит.
    /// Срок на «стоп» идёт от `true`.
    ///
    /// В конце срока можно спросить ещё раз: `false`, если лицо с тех пор упало, строку сменила
    /// другая или хозяин сказал «стоп».
    pub(crate) fn shown(&self, within: Duration) -> bool {
        let seen = self.seen.get() || self.said.recv_timeout(within) == Ok(Said::Shown);
        // О видимой строке лицо больше не говорит. Новое слово и закрытый канал значат, что её нет.
        let seen = seen && self.said.try_recv() == Err(TryRecvError::Empty);
        self.seen.set(seen);
        seen
    }
}

/// Пока это живо, просьба нужна. Уронить: лицо уберёт её с экрана.
struct Need {
    lives: Arc<AtomicBool>,
    face: Face,
}

impl Drop for Need {
    fn drop(&mut self) {
        self.lives.store(false, Ordering::SeqCst);
        // В полную очередь это не влезет, но тогда поток лица и так не спит.
        self.face.post(Post::Wake);
    }
}

impl Face {
    /// Зажечь красную строку: что Альфред сейчас сделает. `hold`: сколько ей гореть.
    pub(crate) fn warn(&self, text: &str, hold: Duration) -> Warned {
        let text = brief(text, MOST_TEXT);
        let ms = u32::try_from(hold.as_millis()).unwrap_or(u32::MAX);
        let (said, need) = self.ask(
            "warn",
            |id| json!({"warn": {"id": id, "text": text, "ms": ms}}),
        );
        Warned {
            said,
            seen: Cell::new(false),
            _need: need,
        }
    }

    /// Красная точка у лица: полный доступ включён. Она переживает и смену состояний, и новый
    /// процесс лица.
    pub(crate) fn full_access(&self, on: bool) {
        self.seen.open.store(on, Ordering::SeqCst);
        self.post(Post::Wake);
    }

    /// Спросить хозяина красным окном. Ответ придёт ровно один, что бы ни случилось с лицом;
    /// `true` в нём значит, что хозяин сам нажал «включить».
    ///
    /// «Стоп» убирает окно сразу. Если ответа больше не ждут, оно уйдёт само через минуту, и его
    /// «включить» ничего не включит.
    pub(crate) fn ask_full(&self, title: &str, text: &str, yes: &str, no: &str) -> Receiver<bool> {
        let (said, need) = self.ask(
            "red",
            |id| json!({"red": {"id": id, "title": title, "text": text, "yes": yes, "no": no}}),
        );
        let (tx, pressed) = channel();
        let unheard = tx.clone();
        // Срок держит свой поток: поток лица сам может стоять, пока зависшее лицо не читает.
        let waits = move || {
            let on = said.recv_timeout(SILENT) == Ok(Said::Yes);
            drop(need);
            let _ = tx.send(on);
        };
        let waiting = std::thread::Builder::new().name("alfred-red".to_owned());
        if waiting.spawn(waits).is_err() {
            let _ = unheard.send(false);
        }
        pressed
    }

    /// Отдать просьбу лицу. Очередь полна или лица нет: просьба пропала, и ждущий узнаёт об этом
    /// сразу, по закрытому каналу.
    fn ask(&self, what: &'static str, line: impl FnOnce(u32) -> Value) -> (Receiver<Said>, Need) {
        /// Номера не повторяются, пока жива программа: старый ответ не подойдёт к новой просьбе.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (said, answer) = sync_channel(1);
        let lives = Arc::new(AtomicBool::new(true));
        if let Ok(id) = u32::try_from(NEXT.fetch_add(1, Ordering::Relaxed)) {
            self.post(Post::Ask(Ask {
                id,
                what,
                line: line(id).to_string(),
                needed: Arc::clone(&lives),
                said: Some(said),
            }));
        }
        let face = self.clone();
        (answer, Need { lives, face })
    }
}

/// Теми же вызовами красное зовут руки, не зная о лице.
impl Alarm for Face {
    fn warn(&self, text: &str, hold: Duration, within: Duration) -> Option<Box<dyn Sign>> {
        let warned = Self::warn(self, text, hold);
        // Непоказанная строка уходит вместе с `warned`: догонять дело она не должна.
        let is_shown = warned.shown(within);
        is_shown.then(|| Box::new(warned) as Box<dyn Sign>)
    }

    fn full_access(&self, on: bool) {
        Self::full_access(self, on);
    }

    fn ask_full(&self, title: &str, text: &str, yes: &str, no: &str) -> Receiver<bool> {
        Self::ask_full(self, title, text, yes, no)
    }
}

impl Sign for Warned {
    fn shown(&self) -> bool {
        Self::shown(self, Duration::ZERO)
    }
}

/// Чужие слова одной строкой: без переводов и не длиннее `most` знаков, лишнее обрезано по целому
/// слову.
pub(in crate::speech) fn brief(text: &str, most: usize) -> String {
    let seen: String = text.chars().filter(|c| !is_sly(*c)).collect();
    let words = seen.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let text = words.join(" ");
    let mut marks = text.char_indices().skip(most - 1);
    let (Some((last, _)), Some((end, _))) = (marks.next(), marks.next()) else {
        return text;
    };
    // На месте последнего знака встанет «…».
    let cut = text[..end].rfind(' ').unwrap_or(last);
    format!("{}…", &text[..cut])
}

/// Знак, которого не видно, а соседние слова он переставляет. Имя в красной строке бывает чужое, и
/// переписать предупреждение оно не должно.
const fn is_sly(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{feff}')
}

/// Что ответило лицо.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Shown,
    Yes,
    No,
    /// Спрятано или что-то незнакомое.
    Hidden,
}

/// Номер и ответ из строки лица. `None`: это не ответ.
fn answer(line: &[u8]) -> Option<(u32, Said)> {
    let line: Value = serde_json::from_slice(line).ok()?;
    let id = u32::try_from(line.get("id")?.as_u64()?).ok()?;
    let said = match line.get("said")?.as_str()? {
        "shown" => Said::Shown,
        "yes" => Said::Yes,
        "no" => Said::No,
        _ => Said::Hidden,
    };
    Some((id, said))
}

/// Просьба, на которую лицо ответит строкой с её номером.
pub(super) struct Ask {
    id: u32,
    /// `warn` или `red`.
    what: &'static str,
    line: String,
    needed: Arc<AtomicBool>,
    /// Уронить: ждущий узнаёт, что ответа не будет.
    said: Option<SyncSender<Said>>,
}

impl Ask {
    /// Нужна ли она ещё тому, кто просил.
    pub(super) fn is_needed(&self) -> bool {
        self.needed.load(Ordering::SeqCst)
    }

    /// Забрать строку, которой просьба идёт к лицу.
    pub(super) fn take_line(&mut self) -> String {
        std::mem::take(&mut self.line)
    }
}

/// Просьбы, на которые отвечает один процесс лица. `None`: его больше нет.
///
/// У нового процесса свой список, поэтому за прежний он не ответит, какой бы номер ни назвал.
pub(super) struct Awaited(Mutex<Option<Vec<Ask>>>);

impl Awaited {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(Some(Vec::new())))
    }

    fn asks(&self) -> MutexGuard<'_, Option<Vec<Ask>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Есть ли ещё кому отвечать.
    pub(super) fn is_open(&self) -> bool {
        self.asks().is_some()
    }

    /// Ждать ответа. Ответить уже некому: просьба пропала.
    pub(super) fn add(&self, ask: Ask) {
        if let Some(asks) = self.asks().as_mut() {
            // На экране одна строка и одно окно: новая просьба стирает прежнюю.
            for old in asks.iter_mut().filter(|old| old.what == ask.what) {
                old.said = None;
            }
            asks.push(ask);
        }
    }

    /// Забыть просьбы, которые больше не нужны; `all`: не нужна ни одна. Ответ: строки, которые
    /// уберут их с экрана, и было ли среди них окно.
    pub(super) fn idle(&self, all: bool) -> (Vec<String>, bool) {
        let mut asks = self.asks();
        let idle = asks
            .iter_mut()
            .flat_map(|asks| asks.extract_if(.., |ask| all || !ask.is_needed()));
        let (mut away, mut window) = (Vec::new(), false);
        for Ask { id, what, .. } in idle {
            away.push(json!({ what: { "id": id } }).to_string());
            window |= what == "red";
        }
        (away, window)
    }

    /// Процесса больше нет: все, кто ждал его ответа, узнают об этом сейчас, и руки у окна тоже.
    ///
    /// Вывод прежнего процесса кончается и позже, чем поднят новый. Второй раз отпускать некого:
    /// руки ждут уже не его.
    pub(super) fn close(&self, grips: &Grips) {
        if self.asks().take().is_some() {
            grips.let_go();
        }
    }

    /// Читать ответы процесса до самого его конца: о красном и об окне, которое ждут руки. Читаются
    /// они, даже если их никто не ждёт: иначе лицо встало бы на полном выводе и перестало слушать
    /// нас.
    pub(super) fn hear(&self, out: impl Read, grips: &Grips) {
        let mut out = BufReader::new(out);
        let mut line = Vec::new();
        let mut is_tail = false;
        loop {
            line.clear();
            let read = out.by_ref().take(LONGEST).read_until(b'\n', &mut line);
            if !matches!(read, Ok(1..)) {
                break;
            }
            // Ответ это целая строка, а не хвост длинной и не обрывок в самом конце.
            let is_whole = line.ends_with(b"\n");
            if is_whole && !is_tail {
                if let Some((id, said)) = answer(&line) {
                    self.answer(id, said);
                } else if let Some((id, holds)) = grips::read(&line)
                    && self.is_open()
                {
                    grips.tell(id, holds);
                }
            }
            is_tail = !is_whole;
        }
        self.close(grips);
    }

    fn answer(&self, id: u32, said: Said) {
        let mut asks = self.asks();
        let mut asks = asks.iter_mut().flatten();
        if let Some(ask) = asks.find(|ask| ask.id == id) {
            if let Some(tx) = &ask.said {
                let _ = tx.try_send(said);
            }
            // Канал видимой строки остаётся открыт, пока она на экране.
            if said != Said::Shown {
                ask.said = None;
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::{Cue, Hidden, Seen};
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    /// Ответ, который должен быть сразу, приходит намного раньше [`SILENT`].
    const SOON: Duration = Duration::from_secs(20);
    const HOLD: Duration = Duration::from_secs(3);

    /// Чем кончится окно номер 8, если его процесс напишет `said` и кончится сам.
    fn pressed(said: &str) -> bool {
        let (tx, answer) = sync_channel(1);
        let awaited = Awaited::new();
        awaited.add(Ask {
            id: 8,
            what: "red",
            line: String::new(),
            needed: Arc::new(AtomicBool::new(true)),
            said: Some(tx),
        });
        awaited.hear(said.as_bytes(), &Grips::default());
        answer.try_recv() == Ok(Said::Yes)
    }

    #[test]
    fn only_a_whole_yes_about_this_very_window_turns_it_on() {
        const YES: &str = r#"{"id":8,"said":"yes"}"#;
        let long = " ".repeat(300);
        let garbage = r#"[8] {"id":"8","said":"yes"} {"id":8} {"id":-8,"said":"no"} мусор"#;
        let garbage = garbage.replace(' ', "\n");
        for (said, ends) in [
            (format!("{YES}\n"), true),
            // Непонятное пропускается, и ответ после него слышен.
            (format!("{garbage}\n\n{long}\n{YES}\n"), true),
            // Ответ один: переменить его нельзя.
            (format!("{{\"id\":8,\"said\":\"no\"}}\n{YES}\n"), false),
            (format!("{{\"id\":8,\"said\":\"hidden\"}}\n{YES}\n"), false),
            (format!("{{\"id\":8,\"said\":\"shown\"}}\n{YES}\n"), false),
            // Чужой номер, хвост слишком длинной строки, оборванная строка и тишина.
            (YES.replace('8', "7") + "\n", false),
            (format!("{long}{YES}\n"), false),
            (YES.to_owned(), false),
            (String::new(), false),
        ] {
            assert_eq!(pressed(&said), ends, "{said}");
        }
    }

    #[test]
    fn a_full_queue_and_a_gone_face_refuse_at_once() {
        let (tx, queue) = sync_channel(1);
        let face = Face::new(tx, Seen::default(), Hidden::default());
        let ask = || face.ask_full("Полный доступ", "Опасно", "Включить", "Нет");
        let waits = ask();
        assert!(waits.recv_timeout(Duration::from_millis(50)).is_err());
        // В очереди больше нет места, а красную точку она не теряет.
        assert_eq!(ask().recv_timeout(SOON), Ok(false));
        let begun = Instant::now();
        assert!(Alarm::warn(&face, "Отправлю Ивану", HOLD, SOON).is_none());
        assert!(begun.elapsed() < SOON);
        face.full_access(true);
        assert!(face.seen.open.load(Ordering::SeqCst));
        // Поток лица кончился, а просьба так и лежала в очереди.
        drop(queue);
        assert_eq!(waits.recv_timeout(SOON), Ok(false));
        assert_eq!(ask().recv_timeout(SOON), Ok(false));
    }

    #[test]
    fn a_long_warning_is_cut_at_a_whole_word() {
        let said = "Отправлю\r\nИвану \u{202e}в  Telegram\n";
        let brief = |text: &str| brief(text, MOST_TEXT);
        assert_eq!(brief(said), "Отправлю Ивану в Telegram");
        let words = ["слово"; 20].join(" ");
        assert_eq!(brief(&words), words);
        assert_eq!(brief(&format!("{words} и ещё")), format!("{words}…"));
        assert_eq!(brief(&"я".repeat(200)), "я".repeat(119) + "…");
    }

    /// Поддельное лицо: пишет в `log`, что ему сказали, и отвечает по словам просьбы.
    fn fake(dir: &Path) -> (PathBuf, PathBuf) {
        const SCRIPT: &str = r#"#!/bin/sh
echo run >> 'LOG'
while read -r line; do
    printf '%s\n' "$line" >> 'LOG'
    id=${line##*'"id":'}
    id=${id%%[!0-9]*}
    case "$line" in
    *видно*) echo "{\"id\":$id,\"said\":\"shown\"}" ;;
    *согласен*)
        head -c 200000 /dev/zero | tr '\0' x
        echo
        echo "{\"id\":$id,\"said\":\"yes\"}"
        ;;
    *падает*)
        echo "{\"id\":$((id - 1)),\"said\":\"yes\"}"
        echo "{\"id\":$((id + 1)),\"said\":\"yes\"}"
        exit 4
        ;;
    esac
done
"#;
        std::fs::create_dir_all(dir).unwrap();
        let (exe, log) = (dir.join("matter"), dir.join("log"));
        std::fs::write(&exe, SCRIPT.replace("LOG", &log.display().to_string())).unwrap();
        std::fs::set_permissions(&exe, PermissionsExt::from_mode(0o755)).unwrap();
        (exe, log)
    }

    /// Всё происходит в другом потоке, как и у хода.
    #[test]
    fn a_face_answers_another_thread_and_its_fall_is_an_answer_too() {
        let dir = std::env::temp_dir().join(format!("alf-guard-{}", std::process::id()));
        let (exe, log) = fake(&dir);
        let own = Face::start(&exe, None, Hidden::default()).unwrap();
        let face = own.clone();
        std::thread::spawn(move || {
            let ask = |title: &str| face.ask_full(title, "Опасно", "Включить", "Нет");
            let told = |what: &str, is: &dyn Fn(&str) -> bool| {
                let until = Instant::now() + SOON;
                while !std::fs::read_to_string(&log).is_ok_and(|log| is(&log)) {
                    assert!(Instant::now() < until, "лицу не сказано: {what}");
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            face.full_access(true);
            let first = face.warn("видно", HOLD);
            assert!(first.shown(SOON) && first.shown(Duration::ZERO));
            // Эта молчит, а прежнюю она с экрана стёрла.
            let second = face.warn("молчит", HOLD);
            told("вторая строка", &|log| log.contains("молчит"));
            assert!(!second.shown(Duration::from_millis(50)) && !first.shown(Duration::ZERO));
            drop(second);
            told("вторую убрать", &|log| {
                let last = log.lines().last().unwrap_or_default();
                last.starts_with(r#"{"warn":{"id":"#) && !last.contains("text")
            });

            let on = ask("согласен");
            assert_eq!(on.recv_timeout(SOON), Ok(true));
            assert!(on.recv().is_err());
            // Так строку держат руки.
            let third = Alarm::warn(&face, "видно", HOLD, SOON).unwrap();
            assert!(third.shown());
            let fell = ask("падает");
            assert_eq!(fell.recv_timeout(SOON), Ok(false));
            assert!(fell.recv().is_err() && !third.shown());

            // Новый процесс прежде всего узнаёт о полном доступе.
            face.cue(Cue::Heard);
            let raised = "run\n{\"open\":true}\n{\"state\":\"listen\"}\n";
            told("полный доступ", &|log| log.ends_with(raised));
            // «Стоп» убирает окно, и под ним снова то, что было.
            let waits = ask("стоит");
            told("окно", &|log| log.contains("стоит"));
            face.cue(Cue::Stopped);
            assert_eq!(waits.recv_timeout(SOON), Ok(false));
            told("окно убрать", &|log| {
                let after = log.rsplit_once(r#"{"red":{"id":"#).map(|(_, after)| after);
                after.is_some_and(|after| {
                    !after.contains("стоит") && after.ends_with("}}\n{\"state\":\"listen\"}\n")
                })
            });
        })
        .join()
        .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
