//! Фоновый исполнитель: один поток-планировщик спит до ближайшего срока или толчка;
//! шаги идут в коротких рабочих потоках (не больше `max_concurrent` задач сразу).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use alfred_domain::CancelToken;

mod clock;
mod types;
mod worker;

pub use self::clock::{ManualWall, SystemWall, WallClock};
pub use self::types::{
    Due, FinishKind, NeedsOwnerReason, RunnerConfig, StepExecutor, StepResult, StepVerdict,
    TaskEvent,
};

use self::worker::{recover, scheduler_loop};
use crate::store::{StoreError, TaskStore};
use crate::task::{NewTask, StepState, Task, TaskId, TaskState, WaitFor, initial_state};

/// Дольше этого планировщик не спит без пересчёта: часы могли скакнуть (сон, смена времени).
/// Windows не считает сон компьютера временем ожидания, поэтому после пробуждения срок заметен
/// не позже чем через минуту. Без назначенных сроков планировщик не просыпается совсем.
const MAX_SLEEP: i64 = 60;
/// Журнал сжимается, когда в нём больше строк.
const COMPACT_AT: usize = 2000;

type OffsetFn = dyn Fn(i64) -> i32 + Send + Sync;

struct Inner {
    store: TaskStore,
    running: BTreeMap<TaskId, CancelToken>,
    pause_req: BTreeSet<TaskId>,
    workers: Vec<JoinHandle<()>>,
    shutdown: bool,
    /// Кого звать, когда набор ожидаемых событий изменился.
    waits: Option<Box<dyn Fn() + Send>>,
}

impl Inner {
    fn waits_changed(&self) {
        if let Some(f) = &self.waits {
            f();
        }
    }
}

struct Shared {
    inner: Mutex<Inner>,
    cv: Condvar,
    clock: Arc<dyn WallClock>,
    offset: Arc<OffsetFn>,
    exec: Arc<dyn StepExecutor>,
    events: Sender<TaskEvent>,
    cfg: RunnerConfig,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(&self, e: TaskEvent) {
        // Получатель мог уйти: исполнитель от этого не останавливается.
        let _ = self.events.send(e);
    }

    fn backoff(&self, attempts: u32) -> i64 {
        let shift = attempts.saturating_sub(1).min(20);
        self.cfg
            .backoff_base
            .saturating_mul(1_i64 << shift)
            .min(self.cfg.backoff_cap)
    }
}

/// Фоновый исполнитель долгих дел.
pub struct TaskRunner {
    shared: Arc<Shared>,
    scheduler: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for TaskRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TaskRunner")
    }
}

impl TaskRunner {
    /// Запустить. После сбоя: идемпотентный шаг с записанным намерением будет повторён,
    /// неидемпотентный получит `Unknown`, а задача станет ждать хозяина (событие `NeedsOwner`).
    pub fn start(
        mut store: TaskStore,
        exec: Arc<dyn StepExecutor>,
        clock: Arc<dyn WallClock>,
        offset: Arc<OffsetFn>,
        cfg: RunnerConfig,
    ) -> (Self, Receiver<TaskEvent>) {
        let (tx, rx) = channel();
        let (recovered, interrupted) = recover(&mut store, clock.now(), &*offset);
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                store,
                running: BTreeMap::new(),
                pause_req: BTreeSet::new(),
                workers: Vec::new(),
                shutdown: false,
                waits: None,
            }),
            cv: Condvar::new(),
            clock,
            offset,
            exec,
            events: tx,
            cfg,
        });
        for id in recovered {
            shared.emit(TaskEvent::NeedsOwner(id, NeedsOwnerReason::UnknownOutcome));
        }
        for id in interrupted {
            shared.emit(TaskEvent::Interrupted(id));
        }
        let s = Arc::clone(&shared);
        let scheduler = std::thread::Builder::new()
            .name("alfred-tasks".into())
            .spawn(move || scheduler_loop(&s))
            .ok();
        (Self { shared, scheduler }, rx)
    }

    /// Добавить задачу.
    pub fn add(&self, new: NewTask) -> Result<TaskId, StoreError> {
        let now = self.shared.clock.now();
        let state = initial_state(new.schedule.as_ref(), now, &*self.shared.offset);
        let mut g = self.shared.lock();
        let id = g.store.create(new, now, state)?;
        g.waits_changed();
        drop(g);
        self.shared.cv.notify_all();
        Ok(id)
    }

    /// Копия задачи.
    pub fn task(&self, id: TaskId) -> Option<Task> {
        self.shared.lock().store.get(id).cloned()
    }

    /// Копии всех задач.
    pub fn tasks(&self) -> Vec<Task> {
        self.shared.lock().store.tasks().cloned().collect()
    }

    /// Приостановить: идущая задача встанет после текущего шага.
    pub fn pause(&self, id: TaskId) {
        let mut g = self.shared.lock();
        if g.running.contains_key(&id) {
            g.pause_req.insert(id);
        } else if let Some(t) = g.store.get(id)
            && matches!(t.state, TaskState::Pending | TaskState::Waiting(_))
        {
            let cursor = t.cursor;
            let _ = g.store.set_state(id, TaskState::Paused, cursor);
        }
    }

    /// Продолжить. Начатая задача идёт дальше сразу, не начатая ждёт своего срока.
    pub fn resume(&self, id: TaskId) {
        let now = self.shared.clock.now();
        let mut g = self.shared.lock();
        g.pause_req.remove(&id);
        if let Some(t) = g.store.get(id)
            && t.state == TaskState::Paused
        {
            let state = if t.cursor > 0 {
                TaskState::Pending
            } else {
                initial_state(t.schedule.as_ref(), now, &*self.shared.offset)
            };
            let cursor = t.cursor;
            let _ = g.store.set_state(id, state, cursor);
        }
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Отменить: идущий шаг получает сигнал отмены, дальше шаги не начинаются. `false`: отменять
    /// уже нечего (дело кончилось) или отмена не записалась и дело ещё сработает.
    #[must_use]
    pub fn cancel(&self, id: TaskId) -> bool {
        let mut g = self.shared.lock();
        let mut done = false;
        if let Some(tok) = g.running.get(&id) {
            tok.cancel();
            done = true;
        } else if let Some(t) = g.store.get(id)
            && !t.is_terminal()
        {
            let cursor = t.cursor;
            if g.store.set_state(id, TaskState::Cancelled, cursor).is_ok() {
                self.shared
                    .emit(TaskEvent::Finished(id, FinishKind::Cancelled));
                done = true;
            }
            g.waits_changed();
        }
        drop(g);
        self.shared.cv.notify_all();
        done
    }

    /// Каких событий ждут задачи сейчас, без повторов.
    pub fn awaited(&self) -> BTreeSet<Box<str>> {
        let g = self.shared.lock();
        g.store
            .tasks()
            .filter_map(|t| match &t.state {
                TaskState::Waiting(WaitFor::Event(e)) => Some(e.clone()),
                _ => None,
            })
            .collect()
    }

    /// Звать `f`, когда набор ожидаемых событий мог измениться. `f` зовётся под замком
    /// исполнителя: она должна только разбудить слушателя.
    pub fn on_awaited(&self, f: impl Fn() + Send + 'static) {
        self.shared.lock().waits = Some(Box::new(f));
    }

    /// Сообщить о событии (`app_closed:telegram`, `idle`): ждущие его задачи запускаются.
    pub fn notify_event(&self, event: &str) {
        let mut g = self.shared.lock();
        let ids: Vec<(TaskId, usize)> = g
            .store
            .tasks()
            .filter(|t| matches!(&t.state, TaskState::Waiting(WaitFor::Event(e)) if &**e == event))
            .map(|t| (t.id, t.cursor))
            .collect();
        for (id, cursor) in ids {
            let _ = g.store.set_state(id, TaskState::Pending, cursor);
        }
        g.waits_changed();
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Ответ хозяина по задаче, ждущей решения.
    pub fn resolve_unknown(&self, id: TaskId, verdict: StepVerdict) {
        let mut g = self.shared.lock();
        let Some(t) = g.store.get(id) else { return };
        if t.state != TaskState::Waiting(WaitFor::Owner) {
            return;
        }
        let (idx, attempts) = (t.cursor, t.steps.get(t.cursor).map_or(0, |s| s.attempts));
        let _ = match verdict {
            StepVerdict::WasDone => g.store.finish_step(
                id,
                idx,
                StepState::Done,
                attempts,
                None,
                TaskState::Pending,
                idx + 1,
            ),
            StepVerdict::Retry => g.store.finish_step(
                id,
                idx,
                StepState::Todo,
                attempts,
                None,
                TaskState::Pending,
                idx,
            ),
            StepVerdict::Abandon => g.store.set_state(id, TaskState::Cancelled, idx),
        };
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Разбудить планировщик (после сдвига виртуальных часов в тестах).
    pub fn wake(&self) {
        // Взять замок до толчка: иначе толчок может попасть между чтением часов и сном планировщика.
        drop(self.shared.lock());
        self.shared.cv.notify_all();
    }
}

impl Drop for TaskRunner {
    fn drop(&mut self) {
        let workers = {
            let mut g = self.shared.lock();
            g.shutdown = true;
            for tok in g.running.values() {
                tok.cancel();
            }
            std::mem::take(&mut g.workers)
        };
        self.shared.cv.notify_all();
        if let Some(h) = self.scheduler.take() {
            let _ = h.join();
        }
        for w in workers {
            let _ = w.join();
        }
        // Рабочие, запущенные планировщиком в последний момент.
        let rest = std::mem::take(&mut self.shared.lock().workers);
        for w in rest {
            let _ = w.join();
        }
    }
}
