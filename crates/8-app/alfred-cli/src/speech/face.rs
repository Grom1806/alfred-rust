//! Лицо Альфреда: отдельная программа «Материя» показывает, что он слушает, думает, говорит,
//! делает, ждёт ответа и вышло ли. Звук и ход лицо не ждут никогда: всё идёт через очередь, а
//! полная очередь (лицо зависло) просто теряет показ. Руки ждут его в одном месте, перед переносом
//! окна, и недолго: см. [`grips`].

// Голосовая цепь собирается только на Windows, здесь лицо проверяется без неё.
#![cfg_attr(not(windows), allow(dead_code))]

mod deed;
mod grips;
mod guard;
mod hidden;
mod matter;
mod stage;
mod story;
mod talk;
mod voice;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::Instant;

use alfred_domain::{ActionId, ActionOutcome, ActionRequest, PolicyDecision, TurnEvent};
use alfred_exec::Detail;
use alfred_run::{Looks, LoopEvent, Part};
use alfred_turn::IntentLog;
use alfred_voice::SoundProbe;
use alfred_windows::Grip;

pub(crate) use self::deed::Programs;
use self::deed::{Carried, Deed};
use self::grips::Grips;
use self::guard::Ask;
pub(in crate::speech) use self::guard::brief;
pub(crate) use self::hidden::Hidden;
use self::matter::Matter;
pub(crate) use self::matter::spawn;
use self::stage::Stage;
use self::story::Story;
#[cfg_attr(not(windows), allow(unused_imports))]
pub(crate) use self::voice::FacedTts;

/// Длинный рассказ приходит от мозга разом, по сотне строк.
const QUEUE: usize = 1024;

/// Событие для лица.
#[derive(Debug, PartialEq)]
enum Cue {
    /// Нажата клавиша вызова или слух разбужен.
    Called,
    /// Хозяин заговорил с Альфредом.
    Heard,
    /// Хозяин замолчал.
    Hushed,
    /// Ход начат; `long`: им занят мозг.
    Busy {
        long: bool,
    },
    /// Слово у рассказчика.
    Telling,
    /// Беседа началась или кончилась.
    Talk(bool),
    Do(ActionId, Deed),
    /// Руки этого дела сейчас повезут окно.
    Carries(ActionId, Carried),
    /// Дело кончилось, и вот что о нём теперь известно.
    Result {
        id: ActionId,
        /// `None`: ни «вышло», ни «не вышло» (отмена, нужно уточнить).
        ok: Option<bool>,
        deed: Option<Deed>,
    },
    TurnDone,
    /// От хозяина ждут «да» или уточнения.
    Ask,
    SayStart,
    Say(Box<str>),
    /// Сказанное дальше стоит с новой строки.
    NewLine,
    /// Речь оборвана.
    Hush,
    /// Перебили.
    Cut,
    /// «Стоп».
    Stopped,
    Rest,
    /// Голос не открылся (`true`) или вернулся: без него слова только читают.
    Mute(bool),
    /// «Не показывай это».
    Looks(Looks),
}

enum Post {
    Cue(Cue),
    Level(f32),
    /// Фраза живого показа отдана голосу.
    Told {
        id: u64,
        text: Box<str>,
    },
    /// Линия картины к последней фразе.
    Draw(Box<str>),
    /// Когда зазвучит фраза `id`; `None`: не зазвучит.
    Sounds {
        id: u64,
        at: Option<Instant>,
    },
    /// Красная строка или красное окно.
    Ask(Ask),
    /// Сменилось то, что поток лица узнаёт мимо очереди.
    Wake,
}

/// Что поток лица и остальные знают друг о друге мимо очереди.
#[derive(Clone, Default)]
struct Seen {
    /// Волна сейчас видна: громкость нужна.
    wave: Arc<AtomicBool>,
    /// Картина рассказа на экране.
    drawn: Arc<AtomicBool>,
    /// Включён полный доступ. Полная очередь эту новость не теряет.
    open: Arc<AtomicBool>,
    /// Когда на экране в последний раз была фигура.
    figure: Arc<Mutex<Option<Instant>>>,
    /// Ждут ли руки, пока точки обнимут окно.
    grips: Grips,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ручка лица: дешёвая копия, любой вызов возвращается сразу.
#[derive(Clone)]
pub(crate) struct Face {
    tx: SyncSender<Post>,
    seen: Seen,
    /// Чего хозяин просил не показывать.
    hidden: Hidden,
    /// Дела, которые идут прямо сейчас. Подробность приходит в потоке своего дела.
    doing: Arc<Mutex<HashMap<ThreadId, (ActionId, Deed)>>>,
}

/// `alfred-matter` рядом с самим Альфредом.
pub(crate) fn beside() -> Option<PathBuf> {
    let exe = std::env::current_exe()
        .ok()?
        .with_file_name(if cfg!(windows) {
            "alfred-matter.exe"
        } else {
            "alfred-matter"
        });
    exe.is_file().then_some(exe)
}

impl Face {
    /// Запустить лицо; `None`: запустить не вышло, Альфред работает без него.
    pub(crate) fn start(exe: &Path, sounding: Option<SoundProbe>, hidden: Hidden) -> Option<Self> {
        let seen = Seen::default();
        let matter = match Matter::open(exe, Arc::clone(&seen.open), seen.grips.clone()) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("лицо не запустилось ({}), работаю без него", e.kind());
                return None;
            }
        };
        let (tx, rx) = sync_channel(QUEUE);
        let tells = seen.clone();
        let stage = Stage::new(hidden.clone());
        std::thread::Builder::new()
            .name("alfred-face".to_owned())
            .spawn(move || {
                show(matter, stage, &rx, &tells, sounding.as_deref());
                // Сначала закрыть очередь: просьба, которая успела в неё лечь, тоже уже ничья.
                drop(rx);
                tells.grips.let_go();
            })
            .ok()?;
        Some(Self::new(tx, seen, hidden))
    }

    fn new(tx: SyncSender<Post>, seen: Seen, hidden: Hidden) -> Self {
        Self {
            tx,
            seen,
            hidden,
            doing: Arc::default(),
        }
    }

    /// Громкость голоса 0..1: можно звать из потока звука.
    pub(crate) fn level(&self, level: f32) {
        if self.seen.wave.load(Ordering::Relaxed) {
            self.post(Post::Level(level));
        }
    }

    fn cue(&self, cue: Cue) {
        // Мимо очереди: руки у окна ждут слова уже сейчас.
        match cue {
            Cue::Stopped => self.seen.grips.stay(),
            // Заговорил о другом: перенести окно он всё-таки просил, и оно едет без показа.
            Cue::Cut => self.seen.grips.let_go(),
            _ => {}
        }
        self.post(Post::Cue(cue));
    }

    fn post(&self, post: Post) {
        let _ = self.tx.try_send(post);
    }

    fn doing(&self) -> MutexGuard<'_, HashMap<ThreadId, (ActionId, Deed)>> {
        lock(&self.doing)
    }

    /// Руки узнали подробность дела, которое идёт в этом потоке.
    pub(crate) fn learn(&self, detail: &Detail) {
        if let Some((_, deed)) = self.doing().get_mut(&std::thread::current().id()) {
            deed.learn(detail);
        }
    }

    /// Показать текст и держать его, пока хозяин отвечает: так же, как вопрос.
    pub(crate) fn hold(&self, text: &str) {
        self.cue(Cue::SayStart);
        self.cue(Cue::Ask);
        self.cue(Cue::Say(text.into()));
    }

    /// Дело, которое идёт в этом потоке, сейчас повезёт окно с номером `id` с места `from` на место
    /// `to`. В канал придёт слово точек или хозяина; закрытый канал: слова не будет, везти без них.
    /// `None`: просить некого.
    pub(crate) fn carries(&self, id: u64, from: [i32; 4], to: [i32; 4]) -> Option<Receiver<Grip>> {
        let doing = self.doing();
        let (own, deed) = doing.get(&std::thread::current().id())?;
        if self.hidden.hides_deed(deed.what()) {
            // Не показывать так не показывать: окно тогда встаёт на место сразу.
            return None;
        }
        // Сначала ждать, потом просить: иначе слово пришло бы раньше того, кто его ждёт.
        let word = self.seen.grips.wait_for(id);
        let post = Post::Cue(Cue::Carries(*own, Carried { id, from, to }));
        if self.tx.try_send(post).is_err() {
            self.seen.grips.let_go();
            return None;
        }
        Some(word)
    }

    /// Событие цикла голоса.
    pub(crate) fn observe(&self, event: &LoopEvent) {
        self.cue(match event {
            LoopEvent::Addressed => Cue::Heard,
            LoopEvent::Listening { on: true } => Cue::Called,
            LoopEvent::SpeechEnded => Cue::Hushed,
            LoopEvent::Recognized => Cue::Busy { long: false },
            LoopEvent::BrainSent { .. } => Cue::Busy { long: true },
            LoopEvent::Telling { .. } | LoopEvent::Retold => Cue::Telling,
            LoopEvent::Talking { on } => Cue::Talk(*on),
            LoopEvent::Clarify
            | LoopEvent::Turn(TurnEvent::Policy {
                decision: PolicyDecision::Ask,
                ..
            }) => Cue::Ask,
            LoopEvent::Turn(TurnEvent::Finished { .. }) | LoopEvent::BrainDone { .. } => {
                Cue::TurnDone
            }
            LoopEvent::BargeIn => Cue::Cut,
            LoopEvent::Stopped => Cue::Stopped,
            LoopEvent::Listening { on: false } => Cue::Rest,
            LoopEvent::Looks(looks) => Cue::Looks(*looks),
            LoopEvent::SpeechError => Cue::Mute(true),
            _ => return,
        });
    }
}

/// Поток лица: спит, пока ничего не меняется.
fn show(
    mut matter: Matter,
    mut stage: Stage,
    rx: &Receiver<Post>,
    seen: &Seen,
    sounding: Option<&(dyn Fn() -> Option<bool> + Send + Sync)>,
) {
    let mut story = Story::default();
    let (mut again, mut waves) = (false, false);
    while !matter.is_gone() {
        let alarm = [stage.until(), story.until(), matter.raise_at()]
            .into_iter()
            .flatten()
            .min();
        let first = match alarm {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        if matches!(first, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        let now = Instant::now();
        let telling = story.is_on();
        stage.look(story.is_drawn(), now);
        *lock(&seen.figure) = stage.figure();
        let (mut level, mut asks, mut stopped) = (None, Vec::new(), false);
        // Всё накопленное сразу: из состояний показывается только последнее.
        for post in first.into_iter().chain(rx.try_iter()) {
            match post {
                Post::Cue(cue) => {
                    if cue == Cue::Stopped {
                        // Сказано до «стоп»: на экран уже не попадёт.
                        asks.clear();
                        stopped = true;
                    }
                    stage.cue(&cue, now);
                    story.cue(&cue, now);
                }
                Post::Level(v) => level = Some(v),
                Post::Told { id, text } => story.told(id, text, now),
                Post::Draw(line) => story.draw(line, now),
                Post::Sounds { id, at } => story.sounds(id, at),
                Post::Ask(ask) => asks.push(ask),
                Post::Wake => {}
            }
        }
        let sounds = sounding.and_then(|probe| probe());
        stage.tick(now, sounds);
        story.tick(now);
        story.sign(stage.over(), now);
        if matter.raise(now) {
            stage.fell();
            again = true;
        }
        again |= matter.guard(asks, stopped);
        if story.take().iter().any(|line| !matter.send(line)) {
            story.lost();
        }
        // Показ кончился: «Материя» ещё держит его картину.
        if again || telling && !story.is_on() {
            stage.repeat();
        }
        let has_wave = stage.has_wave() || story.is_on();
        seen.wave.store(has_wave, Ordering::Relaxed);
        seen.drawn.store(story.is_drawn(), Ordering::Relaxed);
        let lines = stage.take();
        let is_free = !story.is_on();
        if is_free {
            again = lines.iter().any(|line| !matter.send(line));
        }
        let is_told = is_free && !again;
        if stage.carries().is_some_and(|among| !(among && is_told)) {
            // Точки об окне не узнали: ждать их рукам незачем.
            seen.grips.let_go();
        }
        // Он договорил, а слова ещё стоят: микрофон слышит уже комнату, и чужой голос волну не качает.
        let is_heard = stage.is_listening() || story.is_on() || sounds != Some(false);
        let level = level.filter(|v| v.is_finite() && has_wave);
        let level = level.map(|v| if is_heard { v.clamp(0.0, 1.0) } else { 0.0 });
        if let Some(v) = level.filter(|v| waves || *v > 0.0) {
            waves = v > 0.0;
            again |= !matter.send(&format!(r#"{{"level":{v:.2}}}"#));
        }
    }
    seen.wave.store(false, Ordering::Relaxed);
    seen.drawn.store(false, Ordering::Relaxed);
}

/// Журнал намерений, который показывает дело, пока оно идёт.
pub(crate) struct FacedLog<L> {
    inner: L,
    face: Option<Face>,
    programs: Programs,
}

impl<L> FacedLog<L> {
    pub(crate) const fn new(inner: L, face: Option<Face>, programs: Programs) -> Self {
        Self {
            inner,
            face,
            programs,
        }
    }
}

impl<L: IntentLog> IntentLog for FacedLog<L> {
    fn begin(&self, req: &ActionRequest) -> std::io::Result<()> {
        self.inner.begin(req)?;
        if let Some(f) = &self.face {
            let deed = Deed::of(&req.kind, self.programs);
            f.cue(Cue::Do(req.id, deed.clone()));
            f.doing()
                .insert(std::thread::current().id(), (req.id, deed));
        }
        Ok(())
    }

    fn finish(&self, id: ActionId, outcome: &ActionOutcome) {
        self.inner.finish(id, outcome);
        if let Some(f) = &self.face {
            let deed = f.doing().remove(&std::thread::current().id());
            let deed = deed.map(|(_, deed)| deed);
            let ok = match outcome {
                ActionOutcome::Ambiguous { .. } | ActionOutcome::Cancelled { .. } => None,
                o => Some(o.is_success()),
            };
            f.cue(Cue::Result { id, ok, deed });
        }
    }

    fn pending(&self) -> Vec<ActionRequest> {
        self.inner.pending()
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    /// Сколько раз запускалось лицо, которое после первой же строки выходит с кодом `code`.
    fn runs(code: i32) -> usize {
        let dir = std::env::temp_dir().join(format!("alf-face-{}-{code}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, log) = (dir.join("matter"), dir.join("log"));
        let script = format!(
            "#!/bin/sh\necho run >> '{}'\nread -r line\nexit {code}\n",
            log.display()
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, PermissionsExt::from_mode(0o755)).unwrap();
        let face = Face::start(&exe, None, Hidden::default()).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while !matches!(
            face.tx
                .try_send(Post::Cue(Cue::Do(ActionId::new(1), Deed::default()))),
            Err(std::sync::mpsc::TrySendError::Disconnected(_))
        ) {
            assert!(Instant::now() < until, "поток лица не закончил");
            std::thread::sleep(Duration::from_millis(100));
            face.cue(Cue::Cut);
            std::thread::sleep(Duration::from_millis(100));
        }
        let seen = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        seen.lines().count()
    }

    /// Упавшее поднимается трижды, ушедшее по своей причине ни разу.
    #[test]
    fn a_falling_face_is_raised_three_times_and_one_that_left_is_not() {
        assert_eq!(runs(4), 4);
        assert_eq!(runs(6), 1);
    }
}
