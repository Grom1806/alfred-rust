//! Мозг макета начинает вместе с первым мозгом: просьба хозяина и карта открытой таблицы или
//! презентации уходят ему сразу, а не после строки `draw`. До этой строки ни одна операция не
//! исполняется: ответ копится здесь. Сказал первый мозг другое — ответ выбрасывается.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use alfred_tasks::{SystemWall, WallClock as _};

/// Как часто ожидание смотрит на «стоп».
const STEP: Duration = Duration::from_millis(50);
/// Столько знаков ответа хватает, чтобы отличить дело от `{"name":"other"…`.
const ENOUGH: usize = 60;

/// Отдать ещё кусок ответа.
pub(crate) type OnChunk<'a> = &'a mut dyn FnMut(&str);

/// Ответ, который ещё пишется. Брошенный останавливает своего мозга.
pub(crate) struct Ahead {
    chunks: Receiver<String>,
    result: Receiver<Option<String>>,
    stop: Arc<AtomicBool>,
    /// Уже полученное, но никому не отданное.
    kept: String,
    /// Мозг кончил, и ответ целиком, если он дошёл.
    ended: bool,
    whole: Option<String>,
}

impl Ahead {
    /// Начать: `work` получает «пора ли остановиться» и куда отдавать куски, возвращает ответ
    /// целиком.
    pub(crate) fn start(
        work: impl FnOnce(&dyn Fn() -> bool, OnChunk<'_>) -> Option<String> + Send + 'static,
    ) -> Option<Self> {
        let (give, chunks) = channel();
        let (end, result) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("alfred-office-ahead".into())
            .spawn(move || {
                let reply = work(&|| stopped.load(Ordering::Acquire), &mut |chunk| {
                    let _ = give.send(chunk.to_owned());
                });
                let _ = end.send(reply);
            })
            .ok()?;
        Some(Self {
            chunks,
            result,
            stop,
            kept: String::new(),
            ended: false,
            whole: None,
        })
    }

    /// Следующий кусок; `None` — ответ кончился или хозяин остановил.
    fn next(&mut self, cancel: &dyn Fn() -> bool) -> Option<String> {
        while !self.ended && !cancel() {
            match self.chunks.recv_timeout(STEP) {
                Ok(chunk) => return Some(chunk),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    self.whole = self.result.recv().ok().flatten();
                }
            }
        }
        None
    }

    /// Дождаться начала ответа: `true` — мозг взялся за дело, `false` — ответил, что просьба не
    /// про этот документ, или не ответил вовсе.
    pub(crate) fn took_it(&mut self, cancel: &dyn Fn() -> bool) -> bool {
        while self.kept.len() < ENOUGH {
            let Some(chunk) = self.next(cancel) else {
                break;
            };
            self.kept.push_str(&chunk);
        }
        let start: String = self
            .kept
            .chars()
            .filter(|c| !c.is_whitespace())
            .take(ENOUGH)
            .collect();
        let failed = self.ended && self.whole.is_none();
        !failed && !start.is_empty() && !start.contains("\"name\":\"other\"")
    }

    /// Дождаться ответа целиком, никому его не отдавая; `None` — он оборвался или хозяин
    /// остановил.
    pub(crate) fn whole(&mut self, cancel: &dyn Fn() -> bool) -> Option<&str> {
        while let Some(chunk) = self.next(cancel) {
            self.kept.push_str(&chunk);
        }
        self.whole.as_deref()
    }

    /// Отдать накопленное и дальше каждый кусок сразу. Возвращает ответ целиком, как
    /// `ask_brain_stream`.
    pub(crate) fn follow(
        mut self,
        cancel: &dyn Fn() -> bool,
        on_chunk: OnChunk<'_>,
    ) -> Option<String> {
        if !self.kept.is_empty() {
            on_chunk(&std::mem::take(&mut self.kept));
        }
        while let Some(chunk) = self.next(cancel) {
            on_chunk(&chunk);
        }
        self.whole.take()
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Сегодняшнее число хозяина: «23.12.2026».
pub(crate) fn today() -> String {
    day(0)
}

/// Число хозяина через столько дней от сегодня; вчера это минус один.
pub(crate) fn day(days: i64) -> String {
    let now = SystemWall.now() + days * 86_400;
    let line = alfred_exec::local_line(now, super::tasks::utc_offset_minutes(now));
    line.split(", ").nth(1).unwrap_or_default().to_owned()
}

/// Числа, которые хозяин назвал словами; «сегодня» это сегодняшнее число.
pub(crate) fn said(phrase: &str, today: &str) -> Vec<String> {
    let mut said = alfred_intent::numbers_said(phrase);
    if phrase
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "сегодня" | "today"))
    {
        said.push(today.to_owned());
    }
    said
}

#[cfg(windows)]
mod slot {
    use std::sync::Mutex;
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    use alfred_office::{Added, App, Begun};

    use super::Ahead;

    /// Позже этого «его» едва ли о прошлом деле.
    const RECENT: Duration = Duration::from_mins(10);
    /// Столько знаков прошлого дела хватает, чтобы понять «его».
    const PAST: usize = 400;

    /// Что мозг макета видел, когда начинал.
    pub(crate) enum Seen {
        /// Карта листа и его номер.
        Sheet(String, Option<u64>),
        /// Карта презентации.
        Deck(alfred_office::DeckMap),
        /// Ничего: документ будет новый.
        Nothing,
    }

    impl Seen {
        pub(crate) fn text(&self) -> &str {
            match self {
                Self::Sheet(text, _) => text,
                Self::Deck(map) => &map.text,
                Self::Nothing => "",
            }
        }
    }

    /// Начатое наперёд дело и окно, которое в ту минуту было впереди.
    pub(crate) struct Early {
        pub(crate) begun: Begun,
        /// Окно впереди, когда хозяин это сказал.
        pub(crate) window: Option<u64>,
        /// Приходит раньше первого куска ответа; без карты дела не будет.
        pub(crate) seen: Receiver<Seen>,
        pub(crate) reply: Ahead,
    }

    /// Дело этого хода, которое мозг макета уже сделал по полным словам хозяина.
    #[derive(Clone)]
    pub(crate) struct Covered {
        pub(crate) app: App,
        /// Окно, в котором оно сделано: в другом документе этого нет.
        pub(crate) window: Option<u64>,
        pub(crate) phrase: String,
        pub(crate) reply: String,
    }

    /// Дело, сделанное последним: «убери его» и «туда же» в том же окне говорят о нём.
    struct Last {
        app: App,
        window: u64,
        topic: String,
        at: Instant,
    }

    struct Slot {
        early: Option<Early>,
        covered: Option<Covered>,
        last: Option<Last>,
    }

    static SLOT: Mutex<Slot> = Mutex::new(Slot {
        early: None,
        covered: None,
        last: None,
    });

    /// Запомнить начатое; прежнее останавливается.
    pub(crate) fn put(early: Early) {
        if let Ok(mut slot) = SLOT.lock() {
            slot.early = Some(early);
            slot.covered = None;
        }
    }

    /// Дело `topic` сделано, документ его в окне `window`. `None` — не сделано или возвращено.
    pub(crate) fn remember(done: Option<(App, u64, &str)>) {
        if let Ok(mut slot) = SLOT.lock() {
            slot.last = done.map(|(app, window, topic)| Last {
                app,
                window,
                topic: topic.chars().take(PAST).collect(),
                at: Instant::now(),
            });
        }
    }

    /// Недавнее дело в этом окне `app`.
    pub(crate) fn past(app: App, window: Option<u64>) -> Option<String> {
        let slot = SLOT.lock().ok()?;
        let last = slot.last.as_ref()?;
        let here = last.app == app && Some(last.window) == window;
        (here && last.at.elapsed() < RECENT).then(|| last.topic.clone())
    }

    /// Другое действие могло изменить открытый документ: начатое в нём бросить, а сделанное помнить,
    /// иначе вторая строка `draw` повторит его.
    pub(crate) fn drop_early() {
        if let Ok(mut slot) = SLOT.lock() {
            slot.early.take_if(|early| !early.begun.new);
        }
    }

    /// Новая просьба или конец хода.
    pub(crate) fn forget() {
        if let Ok(mut slot) = SLOT.lock() {
            slot.early = None;
            slot.covered = None;
        }
    }

    /// См. [`Begun::suits`]; `today`: сегодняшнее число хозяина.
    pub(crate) fn suits(
        begun: &Begun,
        app: App,
        task: (&str, Option<bool>),
        (source, today): (&str, &str),
    ) -> Result<Added, &'static str> {
        let said = super::said(&begun.phrase, today);
        let it = alfred_intent::says_it(&begun.phrase);
        begun.suits(app, task, source, (&said, it))
    }

    /// Первый мозг сказал `draw <topic>` на `app`: забрать начатое, если оно годится и впереди всё ещё
    /// то же окно; новому документу всё равно, что впереди.
    pub(crate) fn take(
        app: App,
        topic: (&str, Option<bool>),
        source: &str,
        window: Option<u64>,
    ) -> Option<(Early, Added)> {
        let early = SLOT.lock().ok()?.early.take()?;
        let moved = !early.begun.new && (window.is_none() || early.window != window);
        let fits = if moved {
            Err("впереди другое окно")
        } else {
            suits(&early.begun, app, topic, (source, &super::today()))
        };
        match fits {
            Ok(added) => Some((early, added)),
            Err(why) => {
                eprintln!("(макет наперёд не пригодился: {why})");
                None
            }
        }
    }

    /// Что по словам хозяина уже сделано в этом ходу в этом окне `app`.
    pub(crate) fn covered(app: App, window: Option<u64>) -> Option<Covered> {
        let slot = SLOT.lock().ok()?;
        slot.covered
            .clone()
            .filter(|c| c.app == app && c.window.is_some() && c.window == window)
    }

    /// Файл после этого дела не сохранился: вторая строка `draw` ещё может его сохранить.
    pub(crate) fn not_saved() {
        if let Ok(mut slot) = SLOT.lock()
            && let Some(done) = &mut slot.covered
        {
            done.reply = alfred_office::without_save(&done.reply);
        }
    }

    /// Дело по полным словам хозяина сделано: вторая строка `draw` того же хода его не повторит.
    pub(crate) fn cover(done: Covered) {
        if let Ok(mut slot) = SLOT.lock() {
            slot.covered = Some(done);
        }
    }
}

#[cfg(windows)]
pub(crate) use slot::{
    Covered, Early, Seen, cover, covered, drop_early, forget, not_saved, past, put, remember,
    suits, take,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn ahead(parts: &'static [&'static str], whole: Option<&'static str>) -> Ahead {
        Ahead::start(move |_, give| {
            for part in parts {
                give(part);
            }
            whole.map(str::to_owned)
        })
        .unwrap()
    }

    /// Ответ, начатый наперёд, приходит целиком и по порядку; «не про этот документ», сбой и
    /// тишина не принимаются за дело.
    #[test]
    fn a_reply_started_early_is_whole_and_a_refusal_is_not_a_deed() {
        let never = || false;
        let deed = r#"{"name":"Сумма","ops":[{"op":"on_sheet"},{"op":"autofit"}]}"#;
        let mut a = ahead(
            &[
                r#"{"name":"Сумма","ops":["#,
                r#"{"op":"on_sheet"},{"op":"autofit"}]}"#,
            ],
            Some(deed),
        );
        assert!(a.took_it(&never));
        // Дочитанный ради сверки отдаётся так же целиком.
        assert_eq!(a.whole(&never), Some(deed));
        let mut got = String::new();
        let whole = a.follow(&never, &mut |c| got.push_str(c));
        assert_eq!((got.as_str(), whole.as_deref()), (deed, Some(deed)));

        let other = "```json\n{ \"name\": \"other\", \"ops\": [] }\n```";
        assert!(
            !ahead(
                &["```json\n{ \"name\": \"oth", "er\", \"ops\": [] }\n```"],
                Some(other)
            )
            .took_it(&never)
        );
        assert!(!ahead(&[], None).took_it(&never));
        assert!(!ahead(&[r#"{"name":"Сум"#], None).took_it(&never));
    }

    #[test]
    fn today_is_a_number_the_owner_said() {
        assert_eq!(
            said("грабли привезли сегодня пятьдесят штук", "23.12.2026"),
            ["50", "23.12.2026"]
        );
        assert_eq!(said("привезли пятьдесят штук", "23.12.2026"), ["50"]);
        assert_eq!(today().split('.').count(), 3);
    }

    /// Брошенный ответ останавливает мозга, «стоп» хозяина не ждёт конца ответа.
    #[test]
    fn a_dropped_reply_stops_its_brain() {
        let (gone, seen) = channel();
        let mut a = Ahead::start(move |stop, _| {
            while !stop() {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = gone.send(());
            None
        })
        .unwrap();
        assert!(!a.took_it(&|| true));
        drop(a);
        assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
