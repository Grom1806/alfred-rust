use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use alfred_desktop::{Stop, UiExplore, UiSnapshot};
use alfred_domain::{AppId, WindowRef};

use crate::learn::{build_nodes, take_snapshot};
use crate::{AppMap, MapError, MapStore, explore_app, observe_merge};

/// Раз в сутки на версию программы.
const DAY: u64 = 24 * 3600;
/// После неудачи пробуем снова не раньше, чем через это.
const RETRY: u64 = 600;

/// Что сделать в потоке изучения после удачного: программа и «пора остановиться?».
pub type AfterExplore = Arc<dyn Fn(&AppId, &(dyn Fn() -> bool + Sync)) + Send + Sync>;

/// Программа впереди сейчас.
#[derive(Debug, Clone, Copy)]
pub struct Foreground<'a> {
    /// Какая программа.
    pub app: &'a AppId,
    /// Подсказка версии.
    pub version_hint: &'a str,
    /// Её окно.
    pub window: WindowRef,
}

/// Что сделал [`MapScheduler::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    /// Карта построена и сохранена.
    Learned {
        /// Сколько узлов в карте.
        nodes: usize,
    },
    /// Впереди полноэкранная игра: не трогаем.
    GameForeground,
    /// Карта этой версии уже строилась меньше суток назад.
    AlreadyLearned,
    /// Хозяин работает или процессор занят: не мешаем.
    NotIdle,
    /// Не вышло (окно ушло, диск); повтор не раньше чем через десять минут.
    Failed,
}

/// Что сделал [`MapScheduler::explore_later`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExploreTick {
    /// Изучение назначено: через паузу, если хозяин всё ещё молчит.
    Scheduled,
    /// Изучение уже идёт или ждёт своей паузы.
    Running,
    /// Эту версию программы уже изучили меньше суток назад.
    AlreadyExplored,
    /// Недавно не вышло или не закончилось: пробуем не раньше, чем через десять минут.
    Waiting,
}

/// Остановить назначенное или идущее изучение: хозяин вернулся.
#[derive(Debug, Clone)]
struct ExploreCancel {
    flag: Arc<AtomicBool>,
    wake: Sender<()>,
}

impl ExploreCancel {
    fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
        let _ = self.wake.send(());
    }
}

/// Чем кончилось фоновое изучение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobEnd {
    /// Отменено до начала.
    Cancelled,
    /// К началу хозяин уже работал, впереди другое окно или меню раскрывает другой.
    NotReady,
    /// Не вышло (окно ушло, диск).
    Failed,
    /// Изучено; оборвано или нет.
    Explored(Option<Stop>),
}

struct Job {
    key: (AppId, Box<str>),
    handle: JoinHandle<JobEnd>,
    cancel: ExploreCancel,
}

/// Фоновый учитель. Таймеров нет: вызывающий зовёт [`MapScheduler::tick`] на смене
/// программы впереди или в уже существующем цикле. Изучение с раскрытием меню идёт в своём
/// потоке и один раз спит перед началом ([`MapScheduler::explore_later`]).
pub struct MapScheduler {
    store: MapStore,
    budget: Duration,
    /// (программа, версия) → когда последний раз учили.
    learned: HashMap<(AppId, Box<str>), u64>,
    /// (программа, версия) → когда последний раз не вышло.
    failed: HashMap<(AppId, Box<str>), u64>,
    /// (программа, версия) → когда изучили с раскрытием до конца.
    explored: HashMap<(AppId, Box<str>), u64>,
    /// (программа, версия) → когда изучение не вышло или не дошло до конца.
    deep_retry: HashMap<(AppId, Box<str>), u64>,
    job: Option<Job>,
    after: Option<AfterExplore>,
}

impl std::fmt::Debug for MapScheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapScheduler")
            .field("learned", &self.learned.len())
            .field("explored", &self.explored.len())
            .field("running", &self.job.is_some())
            .finish_non_exhaustive()
    }
}

impl MapScheduler {
    /// Хранилище карт этого расписания.
    pub const fn store(&self) -> &MapStore {
        &self.store
    }

    /// Учитель, хранящий карты в `store`; на одно чтение окна — не дольше `budget`.
    pub fn new(store: MapStore, budget: Duration) -> Self {
        Self {
            store,
            budget,
            learned: HashMap::new(),
            failed: HashMap::new(),
            explored: HashMap::new(),
            deep_retry: HashMap::new(),
            job: None,
            after: None,
        }
    }

    /// После удачного изучения, в том же фоновом потоке, позвать `after` («Школа программ»).
    /// Возвращение хозяина останавливает и его.
    #[must_use]
    pub fn with_after_explore(mut self, after: AfterExplore) -> Self {
        self.after = Some(after);
        self
    }

    /// Назначить изучение окна `fg` с раскрытием меню и вкладок. Поток спит `delay`, потом, если
    /// его не отменили и `ready()` (хозяин молчит, окно то же) верно, изучает не дольше
    /// [`crate::EXPLORE_BUDGET`] и сохраняет карту. Вызывающий не ждёт. `now` — секунды Unix.
    pub fn explore_later<E>(
        &mut self,
        fg: &Foreground<'_>,
        explorer: E,
        delay: Duration,
        now: u64,
        ready: impl Fn() -> bool + Send + 'static,
    ) -> ExploreTick
    where
        E: UiExplore + 'static,
    {
        self.reap(now);
        if self.job.is_some() {
            return ExploreTick::Running;
        }
        let key = (fg.app.clone(), Box::<str>::from(fg.version_hint));
        let fresh = |t: Option<&u64>, span: u64| t.is_some_and(|t| now.saturating_sub(*t) < span);
        if fresh(self.explored.get(&key), DAY) {
            return ExploreTick::AlreadyExplored;
        }
        if fresh(self.deep_retry.get(&key), RETRY) {
            return ExploreTick::Waiting;
        }
        // Карта этой версии уже изучена раскрытием меньше суток назад (в прошлом запуске):
        // заново не открываем меню.
        if let Some(m) = self.store.load(fg.app).ok().flatten()
            && *m.version_hint == *fg.version_hint
            && m.is_explored()
            && fresh(Some(&m.built_at), DAY)
        {
            self.explored.insert(key, now);
            return ExploreTick::AlreadyExplored;
        }
        let flag = Arc::new(AtomicBool::new(false));
        let (wake, sleep) = mpsc::channel::<()>();
        let (store, app, version, window) = (
            self.store.clone(),
            fg.app.clone(),
            Box::<str>::from(fg.version_hint),
            fg.window,
        );
        let stop = Arc::clone(&flag);
        let after = self.after.clone();
        let started = now.saturating_add(delay.as_secs());
        let spawned = std::thread::Builder::new()
            .name("alfred-explore".into())
            .spawn(move || {
                // Сон прерывается отменой; таймаут — единственный «нормальный» выход из ожидания.
                if !matches!(sleep.recv_timeout(delay), Err(RecvTimeoutError::Timeout))
                    || stop.load(Ordering::Acquire)
                {
                    return JobEnd::Cancelled;
                }
                if !ready() {
                    return JobEnd::NotReady;
                }
                match explore_app(
                    &store,
                    &app,
                    &version,
                    window,
                    &explorer,
                    true,
                    started,
                    &|| stop.load(Ordering::Acquire),
                ) {
                    Ok(r) => {
                        if matches!(r.stop, None | Some(Stop::NodeCap))
                            && !stop.load(Ordering::Acquire)
                            && let Some(after) = after
                        {
                            after(&app, &|| stop.load(Ordering::Acquire));
                        }
                        JobEnd::Explored(r.stop)
                    }
                    // Меню раскрывает другой: это не неудача, ждать десять минут незачем.
                    Err(MapError::Busy) => JobEnd::NotReady,
                    Err(_) => JobEnd::Failed,
                }
            });
        let Ok(handle) = spawned else {
            self.deep_retry.insert(key, now);
            return ExploreTick::Waiting;
        };
        self.job = Some(Job {
            key,
            handle,
            cancel: ExploreCancel { flag, wake },
        });
        ExploreTick::Scheduled
    }

    /// Хозяин вернулся: назначенное или идущее изучение останавливается (раскрытое сворачивается).
    pub fn cancel_explore(&self) {
        if let Some(j) = &self.job {
            j.cancel.cancel();
        }
    }

    /// Подобрать итог закончившегося изучения.
    fn reap(&mut self, now: u64) {
        if self.job.as_ref().is_some_and(|j| j.handle.is_finished()) {
            self.finish_explore(now);
        }
    }

    /// Дождаться конца изучения (для тестов и выхода) и записать итог.
    pub fn finish_explore(&mut self, now: u64) {
        let Some(job) = self.job.take() else { return };
        match job.handle.join().unwrap_or(JobEnd::Failed) {
            JobEnd::Explored(None | Some(Stop::NodeCap)) => {
                self.explored.insert(job.key, now);
            }
            JobEnd::Explored(Some(_)) | JobEnd::Failed => {
                self.deep_retry.insert(job.key, now);
            }
            JobEnd::Cancelled | JobEnd::NotReady => {}
        }
    }

    /// Решить и, если можно, выучить программу впереди. Проверки от дешёвых к дорогим:
    /// игра, «уже учили», тишина, и только потом чтение окна. `now` — секунды Unix.
    pub fn tick(
        &mut self,
        fg: &Foreground<'_>,
        hands: &impl UiSnapshot,
        now: u64,
        is_idle: impl FnOnce() -> bool,
        game_in_front: impl FnOnce() -> bool,
    ) -> Tick {
        if game_in_front() {
            return Tick::GameForeground;
        }
        let key = (fg.app.clone(), Box::<str>::from(fg.version_hint));
        let fresh = |t: Option<&u64>, span: u64| t.is_some_and(|t| now.saturating_sub(*t) < span);
        if fresh(self.learned.get(&key), DAY) {
            return Tick::AlreadyLearned;
        }
        let old = self.store.load(fg.app).ok().flatten();
        if let Some(m) = old
            .as_ref()
            .filter(|m| *m.version_hint == *fg.version_hint && now.saturating_sub(m.built_at) < DAY)
        {
            self.learned.insert(key, m.built_at);
            return Tick::AlreadyLearned;
        }
        if fresh(self.failed.get(&key), RETRY) {
            return Tick::Failed;
        }
        if !is_idle() {
            return Tick::NotIdle;
        }
        if let Some(nodes) = self.learn_now(fg, hands, now, old) {
            self.failed.remove(&key);
            self.learned.insert(key, now);
            Tick::Learned { nodes }
        } else {
            self.failed.insert(key, now);
            Tick::Failed
        }
    }

    fn learn_now(
        &self,
        fg: &Foreground<'_>,
        hands: &impl UiSnapshot,
        now: u64,
        old: Option<AppMap>,
    ) -> Option<usize> {
        let raw = take_snapshot(fg.window, hands, self.budget).ok()?;
        // Прежняя карта той же версии хранит пункты меню, увиденные в работе: дополняем её.
        let mut map = match old.filter(|m| *m.version_hint == *fg.version_hint) {
            Some(mut m) => {
                observe_merge(&mut m, &raw);
                m.built_at = now;
                m
            }
            None => AppMap {
                app: fg.app.clone(),
                version_hint: fg.version_hint.into(),
                nodes: build_nodes(&raw),
                built_at: now,
                sections: Vec::new(),
            },
        };
        map.built_at = now;
        self.store.save(&map).ok()?;
        Some(map.nodes.len())
    }
}
