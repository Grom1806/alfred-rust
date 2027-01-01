//! Ожидания хозяина: «скажи, когда скачается», «если закроется Excel».
//!
//! Само дело (срок, шаги, отмена, диск) живёт в `alfred-tasks`; здесь только глаза: поток, который
//! спит до сигнала Windows, смотрит, сбылось ли, и говорит исполнителю. Ничего не ждём — нет ни
//! слежения, ни пробуждений. Сигнал может потеряться, поэтому пока чего-то ждём, раз в минуту
//! смотрим и сами.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use alfred_domain::AppId;
use alfred_tasks::TaskRunner;

mod look;
mod senses;

use look::{Closing, Downloads, Installs, Look};
pub(crate) use look::{Event, downloading};
pub(crate) use look::{FileSeen, ProgramSeen};
pub(crate) use senses::system;

/// Страховка на потерянный сигнал.
const RECHECK: Duration = Duration::from_secs(60);
/// Осмотры идут не реже [`RECHECK`]; перерыв длиннее этого значит, что компьютер спал.
const ASLEEP: Duration = Duration::from_mins(5);
/// Сигналы сыплются пачками: смотрим не чаще.
const GATHER: Duration = Duration::from_millis(700);

/// О чём сигналить (вид ожиданий без подробностей Windows).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Signs {
    /// Окна программ открываются и закрываются.
    windows: bool,
    /// Процессы этих программ.
    pids: Vec<u32>,
    /// Имена в «Загрузках».
    downloads: bool,
    /// Список установленных программ.
    installs: bool,
}

impl Signs {
    fn add(&mut self, other: &Self) {
        self.windows |= other.windows;
        self.downloads |= other.downloads;
        self.installs |= other.installs;
        self.pids.extend(&other.pids);
        self.pids.sort_unstable();
        self.pids.dedup();
    }
}

/// Чем будят ждущий поток.
pub(crate) type Poke = Arc<dyn Fn() + Send + Sync>;

/// Глаза на систему. `None` — узнать не удалось, это не «нет».
pub(crate) trait Senses: Send + Sync {
    /// Окна программы: номер окна и процесса.
    fn windows(&self, app: &AppId) -> Option<Vec<(u64, u32)>>;
    /// Живо и не спрятано ли окно, даже если оно на другом рабочем столе.
    fn shown(&self, window: u64) -> bool;
    /// Что лежит в «Загрузках» (без чтения содержимого).
    fn downloads(&self) -> Option<Vec<FileSeen>>;
    /// Установленные программы.
    fn installed(&self) -> Option<Vec<ProgramSeen>>;
    /// Слушать систему, пока жив ответ.
    fn listen(&self, signs: &Signs, poke: Poke) -> Option<Box<dyn Send>>;
}

/// Имена того, чего дождались, по строке события: их скажут и откроют шаги дела.
pub(crate) type Found = Arc<Mutex<BTreeMap<String, Caught>>>;

/// Чего дождались.
#[derive(Debug, Clone, Default)]
pub(crate) struct Caught {
    /// Имена скачанного или установленного.
    pub names: Vec<String>,
    /// Пока ждали, Альфред перезапускался или компьютер спал: событие могло быть давно.
    pub late: bool,
}

enum Msg {
    /// Изменился набор ожиданий или система подала знак.
    Look,
    Stop,
}

/// Живое слежение; останавливается вместе с объектом.
pub(crate) struct Watch {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Начать следить за тем, чего ждут дела исполнителя.
pub(crate) fn start(
    runner: &Arc<TaskRunner>,
    senses: Arc<dyn Senses>,
    found: Found,
) -> Option<Watch> {
    let (tx, rx) = channel();
    let wake = tx.clone();
    runner.on_awaited(move || {
        let _ = wake.send(Msg::Look);
    });
    let weak = Arc::downgrade(runner);
    let poke = tx.clone();
    let mut watcher = Watcher {
        runner: weak,
        senses,
        found,
        armed: BTreeMap::new(),
        before: BTreeSet::new(),
        looked: SystemTime::now(),
        late: BTreeSet::new(),
        listening: None,
        poke: Arc::new(move || {
            let _ = poke.send(Msg::Look);
        }),
    };
    let thread = std::thread::Builder::new()
        .name("alfred-waits".into())
        .spawn(move || watcher.run(&rx))
        .ok()?;
    Some(Watch {
        tx,
        thread: Some(thread),
    })
}

/// Ожидание, его последние знаки и до какого времени на него не смотреть.
struct Slot {
    armed: Armed,
    signs: Signs,
    hold: Option<Instant>,
}

/// Ожидание в работе.
enum Armed {
    Download(Downloads),
    Install(Installs),
    Closing(AppId, Closing),
    Opening(AppId),
}

struct Watcher {
    runner: Weak<TaskRunner>,
    senses: Arc<dyn Senses>,
    found: Found,
    armed: BTreeMap<Box<str>, Slot>,
    /// Чего ждали при прошлом осмотре и когда он был.
    before: BTreeSet<Box<str>>,
    looked: SystemTime,
    /// Ожидания, пережившие перезапуск или сон.
    late: BTreeSet<Box<str>>,
    listening: Option<(Signs, Box<dyn Send>)>,
    poke: Poke,
}

impl Watcher {
    fn run(&mut self, rx: &Receiver<Msg>) {
        // Что ждали до запуска, могло случиться без нас.
        let mut restarted = true;
        loop {
            let Some(next) = self.round(restarted) else {
                return;
            };
            restarted = false;
            let msg = match next {
                // Ждать нечего: спим до новой просьбы.
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(t) => rx.recv_timeout(t),
            };
            match msg {
                Ok(Msg::Look) => {
                    let end = Instant::now() + GATHER;
                    while let Some(left) = end.checked_duration_since(Instant::now()) {
                        match rx.recv_timeout(left) {
                            Ok(Msg::Look) => {}
                            Err(RecvTimeoutError::Timeout) => break,
                            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Один осмотр. `None` — исполнителя больше нет; иначе через сколько смотреть снова
    /// (`Some(None)` — ждать нечего).
    #[allow(clippy::option_option)]
    fn round(&mut self, restarted: bool) -> Option<Option<Duration>> {
        let runner = self.runner.upgrade()?;
        let awaited = runner.awaited();
        self.armed.retain(|k, _| awaited.contains(k));
        self.late.retain(|k| awaited.contains(k));
        let wall = SystemTime::now();
        let slept = wall
            .duration_since(self.looked)
            .is_ok_and(|gap| gap > ASLEEP);
        if restarted {
            self.late.extend(awaited.iter().cloned());
        } else if slept {
            // Снятое с тех пор не вернётся: лишнее отсеет следующий осмотр.
            self.late.append(&mut self.before);
        }
        self.looked = wall;
        self.before.clone_from(&awaited);
        for key in &awaited {
            if !self.armed.contains_key(key)
                && let Some(armed) = Event::parse(key).and_then(|e| self.arm(e, restarted))
            {
                let slot = Slot {
                    armed,
                    signs: Signs::default(),
                    hold: None,
                };
                self.armed.insert(key.clone(), slot);
            }
        }
        let mut again = RECHECK;
        let mut done = Vec::new();
        let mut signs = Signs::default();
        let now = Instant::now();
        for (key, slot) in &mut self.armed {
            // Второй взгляд нужен через названное время, а не по первому чужому знаку.
            if let Some(left) = slot.hold.and_then(|h| h.checked_duration_since(now))
                && !left.is_zero()
            {
                again = again.min(left);
            } else {
                slot.signs = Signs::default();
                slot.hold = None;
                match look_at(&mut slot.armed, &*self.senses, &mut slot.signs) {
                    Look::No => {}
                    Look::Soon(t) => {
                        slot.hold = Some(now + t);
                        again = again.min(t);
                    }
                    Look::Yes(names) => done.push((key.clone(), names)),
                }
            }
            signs.add(&slot.signs);
        }
        self.listen(signs);
        for (key, names) in done {
            self.found
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    key.to_string(),
                    Caught {
                        names,
                        late: self.late.contains(&key),
                    },
                );
            self.armed.remove(&key);
            runner.notify_event(&key);
        }
        // Ожидание, которое не удалось начать (папка недоступна), тоже ждёт следующей попытки.
        Some((!awaited.is_empty()).then_some(again))
    }

    fn arm(&self, event: Event, restarted: bool) -> Option<Armed> {
        Some(match event {
            Event::Download { all, since } => Armed::Download(Downloads::new(
                all,
                since,
                &self.senses.downloads()?,
                restarted,
            )),
            Event::Install { since, name } => Armed::Install(Installs::new(
                since,
                &name,
                &self.senses.installed()?,
                restarted,
            )),
            Event::Closed { app, later } => Armed::Closing(app, Closing::new(later)),
            Event::Opened { app } => Armed::Opening(app),
        })
    }

    /// Сменить слежение, если нужны другие знаки. Без ожиданий слежения нет.
    fn listen(&mut self, signs: Signs) {
        if self.listening.as_ref().is_some_and(|(s, _)| *s == signs) {
            return;
        }
        self.listening = None;
        if signs != Signs::default()
            && let Some(live) = self.senses.listen(&signs, Arc::clone(&self.poke))
        {
            self.listening = Some((signs, live));
        }
    }
}

/// Посмотреть на одно ожидание и записать, какие знаки ему нужны.
fn look_at(armed: &mut Armed, senses: &dyn Senses, signs: &mut Signs) -> Look {
    match armed {
        Armed::Download(d) => {
            signs.downloads = true;
            senses.downloads().map_or(Look::No, |f| d.look(f))
        }
        Armed::Install(i) => {
            signs.installs = true;
            senses.installed().map_or(Look::No, |p| i.look(p))
        }
        Armed::Closing(app, c) => {
            signs.windows = true;
            let Some(windows) = senses.windows(app) else {
                return Look::No;
            };
            signs.pids = windows.iter().map(|(_, pid)| *pid).collect();
            let ids: Vec<u64> = windows.iter().map(|(w, _)| *w).collect();
            c.look(&ids, &|w| senses.shown(w))
        }
        Armed::Opening(app) => {
            signs.windows = true;
            match senses.windows(app) {
                Some(w) if !w.is_empty() => Look::Yes(Vec::new()),
                _ => Look::No,
            }
        }
    }
}
