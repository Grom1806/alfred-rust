use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_domain::CancelToken;

use crate::store::temp_dir;
use crate::*;

type Policy = Box<dyn Fn(&str, usize) -> StepResult + Send + Sync>;

/// Исполнитель-сценарий: пишет вызовы, итог выбирает политика (строка, номер вызова этой строки).
struct Script {
    log: Mutex<Vec<String>>,
    policy: Policy,
    cur: AtomicUsize,
    peak: AtomicUsize,
    release: AtomicBool,
}

impl Script {
    fn new(policy: impl Fn(&str, usize) -> StepResult + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            log: Mutex::new(Vec::new()),
            policy: Box::new(policy),
            cur: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            release: AtomicBool::new(false),
        })
    }

    fn ok() -> Arc<Self> {
        Self::new(|_, _| StepResult::Done(0))
    }

    fn calls(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl StepExecutor for Script {
    fn execute(&self, line: &str, cancel: &CancelToken) -> StepResult {
        let n = {
            let mut l = self.log.lock().unwrap();
            l.push(line.to_owned());
            l.iter().filter(|x| *x == line).count()
        };
        let now = self.cur.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        // Строки «hold…» держат шаг, пока не отменят или не истечёт страховочный срок.
        if line.starts_with("hold") {
            for _ in 0..2000 {
                if cancel.is_cancelled() || self.release.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let r = (self.policy)(line, n);
        self.cur.fetch_sub(1, Ordering::SeqCst);
        if cancel.is_cancelled() && line.starts_with("hold") {
            return StepResult::Failed(9);
        }
        r
    }
}

fn start(
    dir: &str,
    exec: &Arc<Script>,
    clock: &Arc<ManualWall>,
    cfg: RunnerConfig,
) -> (TaskRunner, Receiver<TaskEvent>) {
    let store = TaskStore::open(&temp_dir(dir)).unwrap();
    start_with(store, exec, clock, cfg)
}

fn start_with(
    store: TaskStore,
    exec: &Arc<Script>,
    clock: &Arc<ManualWall>,
    cfg: RunnerConfig,
) -> (TaskRunner, Receiver<TaskEvent>) {
    TaskRunner::start(store, exec.clone(), clock.clone(), Arc::new(|_| 0), cfg)
}

fn wait(rx: &Receiver<TaskEvent>, pred: impl Fn(&TaskEvent) -> bool) -> TaskEvent {
    loop {
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(e) if pred(&e) => return e,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => panic!("нет ожидаемого события"),
            Err(RecvTimeoutError::Disconnected) => panic!("канал закрыт"),
        }
    }
}

fn finished(rx: &Receiver<TaskEvent>, id: TaskId) -> FinishKind {
    match wait(rx, |e| matches!(e, TaskEvent::Finished(i, _) if *i == id)) {
        TaskEvent::Finished(_, k) => k,
        _ => unreachable!(),
    }
}

fn one_thread() -> RunnerConfig {
    RunnerConfig {
        max_concurrent: 1,
        ..RunnerConfig::default()
    }
}

#[test]
fn fires_in_due_order() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("order", &exec, &clock, one_thread());
    let a = r.add(reminder(100, "a")).unwrap();
    let b = r.add(reminder(50, "b")).unwrap();
    let c = r.add(reminder(200, "c")).unwrap();
    assert_eq!(exec.calls().len(), 0);
    clock.advance(60);
    r.wake();
    assert_eq!(finished(&rx, b), FinishKind::Done);
    clock.advance(200);
    r.wake();
    finished(&rx, a);
    finished(&rx, c);
    assert_eq!(exec.calls(), ["say b", "say a", "say c"]);
    assert_eq!(r.task(a).unwrap().state, TaskState::Done);
}

#[test]
fn recurring_rearms_for_next_day() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("daily", &exec, &clock, one_thread());
    let id = r
        .add(scheduled(Schedule::daily(9, 0, Weekdays::ALL), "зарядка"))
        .unwrap();
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Until(9 * 3600))
    );
    clock.advance(9 * 3600);
    r.wake();
    finished(&rx, id);
    wait(&rx, |e| matches!(e, TaskEvent::Waiting(i) if *i == id));
    let t = r.task(id).unwrap();
    assert_eq!(
        t.state,
        TaskState::Waiting(WaitFor::Until(86_400 + 9 * 3600))
    );
    assert_eq!(t.cursor, 0);
    assert_eq!(t.steps[0].state, StepState::Todo);
}

#[test]
fn recurring_cycle_is_not_repeated_after_crash_before_rearm() {
    // Сбой сразу после последнего шага: шаг записан выполненным, срок следующего цикла ещё нет.
    let dir = temp_dir("rec-cycle");
    let id = {
        let mut s = TaskStore::open(&dir).unwrap();
        let sched = Schedule::daily(9, 0, Weekdays::ALL);
        let id = s
            .create(
                NewTask::new("t", Some(sched)).step("say зарядка", true),
                0,
                TaskState::Running,
            )
            .unwrap();
        s.finish_step(id, 0, StepState::Done, 1, Some(0), TaskState::Running, 1)
            .unwrap();
        id
    };
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(9 * 3600));
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    wait(&rx, |e| matches!(e, TaskEvent::Waiting(i) if *i == id));
    assert!(
        exec.calls().is_empty(),
        "цикл повторился: {:?}",
        exec.calls()
    );
    assert!(matches!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Until(t)) if t > 9 * 3600
    ));
    // Перезапуск после переноса срока тоже ничего не запускает: метка и срок записаны вместе.
    drop(r);
    let (r2, _rx2) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    assert_eq!(exec.calls().len(), 0);
    assert_eq!(r2.task(id).unwrap().cursor, 0);
}

#[test]
fn recovery_retries_idempotent_step() {
    let dir = temp_dir("rec-idem");
    let id = {
        let mut s = TaskStore::open(&dir).unwrap();
        let id = s
            .create(
                NewTask::new("t", None).step("open notepad", true),
                0,
                TaskState::Running,
            )
            .unwrap();
        s.set_step(id, 0, StepState::Running, 1, None).unwrap();
        id
    };
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    assert_eq!(finished(&rx, id), FinishKind::Done);
    assert_eq!(exec.calls(), ["open notepad"]);
    assert_eq!(r.task(id).unwrap().steps[0].attempts, 2);
}

#[test]
fn recovery_never_repeats_non_idempotent_step() {
    let dir = temp_dir("rec-nonidem");
    let id = {
        let mut s = TaskStore::open(&dir).unwrap();
        let id = s
            .create(
                NewTask::new("t", None)
                    .step("close telegram", false)
                    .step("say ok", true),
                0,
                TaskState::Running,
            )
            .unwrap();
        s.set_step(id, 0, StepState::Running, 1, None).unwrap();
        id
    };
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    wait(
        &rx,
        |e| matches!(e, TaskEvent::NeedsOwner(i, _) if *i == id),
    );
    let t = r.task(id).unwrap();
    assert_eq!(t.state, TaskState::Waiting(WaitFor::Owner));
    assert_eq!(t.steps[0].state, StepState::Unknown);
    clock.advance(1000);
    r.wake();
    assert_eq!(exec.calls().len(), 0, "шаг повторён без хозяина");
    // хозяин: «было сделано» -> идём дальше со второго шага
    r.resolve_unknown(id, StepVerdict::WasDone);
    assert_eq!(finished(&rx, id), FinishKind::Done);
    assert_eq!(exec.calls(), ["say ok"]);
}

#[test]
fn owner_can_retry_or_abandon() {
    let dir = temp_dir("owner");
    let (a, b) = {
        let mut s = TaskStore::open(&dir).unwrap();
        let mut mk = |n: &str| {
            let id = s
                .create(NewTask::new(n, None).step(n, false), 0, TaskState::Running)
                .unwrap();
            s.set_step(id, 0, StepState::Running, 1, None).unwrap();
            id
        };
        (mk("x"), mk("y"))
    };
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    r.resolve_unknown(a, StepVerdict::Retry);
    r.resolve_unknown(b, StepVerdict::Abandon);
    assert_eq!(finished(&rx, a), FinishKind::Done);
    assert_eq!(r.task(b).unwrap().state, TaskState::Cancelled);
    assert_eq!(exec.calls(), ["x"]);
}

#[test]
fn pause_and_resume_before_fire() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("pause", &exec, &clock, one_thread());
    let id = r.add(reminder(100, "p")).unwrap();
    r.pause(id);
    assert_eq!(r.task(id).unwrap().state, TaskState::Paused);
    clock.advance(500);
    r.wake();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(exec.calls().len(), 0);
    r.resume(id);
    assert_eq!(finished(&rx, id), FinishKind::Done);
    assert_eq!(exec.calls(), ["say p"]);
}

#[test]
fn pause_between_steps_keeps_cursor() {
    let exec = Script::new(|_, _| StepResult::Done(0));
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("pause2", &exec, &clock, one_thread());
    let id = r
        .add(
            NewTask::new("t", None)
                .step("hold1", true)
                .step("say b", true),
        )
        .unwrap();
    for _ in 0..1000 {
        if exec.cur.load(Ordering::SeqCst) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    r.pause(id);
    exec.release.store(true, Ordering::SeqCst);
    wait(&rx, |e| matches!(e, TaskEvent::StepDone(_, 0)));
    // ждём, пока рабочий поток встанет на паузу
    for _ in 0..200 {
        if r.task(id).unwrap().state == TaskState::Paused {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.task(id).unwrap().state, TaskState::Paused);
    assert_eq!(r.task(id).unwrap().cursor, 1);
    r.resume(id);
    assert_eq!(finished(&rx, id), FinishKind::Done);
    assert_eq!(exec.calls(), ["hold1", "say b"]);
}

#[test]
fn cancel_running_and_waiting() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("cancel", &exec, &clock, one_thread());
    let later = r.add(reminder(1000, "later")).unwrap();
    assert!(r.cancel(later));
    assert_eq!(finished(&rx, later), FinishKind::Cancelled);
    let run = r
        .add(
            NewTask::new("t", None)
                .step("hold", true)
                .step("say never", true),
        )
        .unwrap();
    for _ in 0..1000 {
        if exec.cur.load(Ordering::SeqCst) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(r.cancel(run));
    assert_eq!(finished(&rx, run), FinishKind::Cancelled);
    assert_eq!(r.task(run).unwrap().state, TaskState::Cancelled);
    assert_eq!(exec.calls(), ["hold"]);
}

#[test]
fn concurrency_limit_is_two() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("conc", &exec, &clock, RunnerConfig::default());
    let ids: Vec<_> = (0..4)
        .map(|_| r.add(NewTask::new("t", None).step("hold", true)).unwrap())
        .collect();
    for _ in 0..400 {
        if exec.cur.load(Ordering::SeqCst) == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(exec.cur.load(Ordering::SeqCst), 2);
    exec.release.store(true, Ordering::SeqCst);
    let mut done = 0;
    while done < ids.len() {
        wait(&rx, |e| {
            matches!(e, TaskEvent::Finished(_, FinishKind::Done))
        });
        done += 1;
    }
    assert_eq!(exec.peak.load(Ordering::SeqCst), 2);
}

#[test]
fn idempotent_step_retries_with_backoff() {
    let exec = Script::new(|_, n| {
        if n == 1 {
            StepResult::Failed(7)
        } else {
            StepResult::Done(0)
        }
    });
    let clock = Arc::new(ManualWall::new(1000));
    let (r, rx) = start("retry", &exec, &clock, one_thread());
    let id = r.add(NewTask::new("t", None).step("open x", true)).unwrap();
    wait(&rx, |e| matches!(e, TaskEvent::Waiting(_)));
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Until(1005))
    );
    clock.advance(5);
    r.wake();
    assert_eq!(finished(&rx, id), FinishKind::Done);
    assert_eq!(r.task(id).unwrap().steps[0].attempts, 2);
}

#[test]
fn retries_are_bounded_and_backoff_grows() {
    let exec = Script::new(|_, _| StepResult::Failed(3));
    let clock = Arc::new(ManualWall::new(0));
    let cfg = RunnerConfig {
        max_attempts: 3,
        ..one_thread()
    };
    let (r, rx) = start("bounded", &exec, &clock, cfg);
    let id = r.add(NewTask::new("t", None).step("open x", true)).unwrap();
    wait(&rx, |e| matches!(e, TaskEvent::Waiting(_)));
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Until(5))
    );
    clock.advance(5);
    r.wake();
    wait(&rx, |e| matches!(e, TaskEvent::Waiting(_)));
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Until(15))
    );
    clock.advance(10);
    r.wake();
    assert_eq!(finished(&rx, id), FinishKind::Failed);
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Failed(FailReason::RetriesExhausted(3))
    );
}

#[test]
fn non_idempotent_failure_is_not_retried() {
    let exec = Script::new(|_, _| StepResult::Failed(4));
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("nonidem", &exec, &clock, one_thread());
    let id = r
        .add(NewTask::new("t", None).step("close x", false))
        .unwrap();
    assert_eq!(finished(&rx, id), FinishKind::Failed);
    clock.advance(10_000);
    r.wake();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(exec.calls().len(), 1);
}

#[test]
fn unknown_result_asks_owner() {
    let exec = Script::new(|_, _| StepResult::Unknown);
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("unknown", &exec, &clock, one_thread());
    let id = r
        .add(NewTask::new("t", None).step("send x", false))
        .unwrap();
    wait(&rx, |e| matches!(e, TaskEvent::NeedsOwner(..)));
    assert_eq!(
        r.task(id).unwrap().state,
        TaskState::Waiting(WaitFor::Owner)
    );
}

#[test]
fn event_schedule_wakes_on_notify() {
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("event", &exec, &clock, one_thread());
    let id = r
        .add(
            NewTask::new("после", Some(Schedule::After("app_closed:telegram".into())))
                .step("say закрыт", true),
        )
        .unwrap();
    r.notify_event("idle");
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(exec.calls().len(), 0);
    r.notify_event("app_closed:telegram");
    assert_eq!(finished(&rx, id), FinishKind::Done);
}

#[test]
fn awaited_event_survives_a_restart_and_gives_up_in_time() {
    let dir = temp_dir("await");
    let wait_for = |event: &str, until| {
        NewTask::new(
            "ожидание",
            Some(Schedule::AfterBy {
                event: event.into(),
                until,
            }),
        )
        .step("say дождался", true)
    };
    let clock = Arc::new(ManualWall::new(0));
    let (soon, late) = {
        let exec = Script::ok();
        let (r, _rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
        (
            r.add(wait_for("a", 100)).unwrap(),
            r.add(wait_for("b", 1000)).unwrap(),
        )
    };
    let exec = Script::ok();
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    assert_eq!(r.awaited().len(), 2);
    let (tx, changed) = std::sync::mpsc::channel();
    r.on_awaited(move || {
        let _ = tx.send(());
    });
    clock.advance(200);
    r.wake();
    wait(&rx, |e| *e == TaskEvent::Expired(soon));
    changed.recv_timeout(Duration::from_secs(3)).unwrap();
    // Срок вышел: событие опоздало, шаги не исполняются.
    r.notify_event("a");
    assert_eq!(r.task(soon).unwrap().state, TaskState::Cancelled);
    r.notify_event("b");
    assert_eq!(finished(&rx, late), FinishKind::Done);
    assert_eq!(exec.calls(), ["say дождался"]);
}

#[test]
fn debug_output_hides_owner_text() {
    let t = reminder(5, "секретный-текст");
    let dbg = format!("{t:?}");
    assert!(!dbg.contains("секретный"), "{dbg}");
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (r, rx) = start("redact", &exec, &clock, one_thread());
    let id = r.add(reminder(0, "секретный-текст")).unwrap();
    let ev = wait(&rx, |e| matches!(e, TaskEvent::Started(_)));
    assert!(!format!("{ev:?}").contains("секретный"));
    finished(&rx, id);
    assert!(!format!("{:?}", r.task(id).unwrap()).contains("секретный"));
}

#[test]
fn runner_survives_restart_with_waiting_task() {
    let dir = temp_dir("restart");
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let id = {
        let (r, _rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
        r.add(reminder(500, "позже")).unwrap()
    };
    let (r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    clock.advance(600);
    r.wake();
    assert_eq!(finished(&rx, id), FinishKind::Done);
}

#[allow(clippy::assert_is_empty)]
fn audit_recover_step(tag: &str, state: StepState) {
    let dir = temp_dir(tag);
    let id = {
        let mut s = TaskStore::open(&dir).unwrap();
        let id = s
            .create(
                NewTask::new("probe", None)
                    .step("one", false)
                    .step("two", true),
                0,
                TaskState::Running,
            )
            .unwrap();
        s.set_step(id, 0, StepState::Running, 1, None).unwrap();
        s.set_step(id, 0, state, 1, None).unwrap();
        id
    };
    let exec = Script::ok();
    let clock = Arc::new(ManualWall::new(0));
    let (_r, rx) = start_with(TaskStore::open(&dir).unwrap(), &exec, &clock, one_thread());
    let event = wait(
        &rx,
        |e| matches!(e, TaskEvent::Finished(i,_) | TaskEvent::NeedsOwner(i,_) if *i == id),
    );
    eprintln!(
        "audit restart: {state:?} -> {event:?}, calls={:?}",
        exec.calls()
    );
    if state == StepState::Done {
        assert_eq!(exec.calls(), ["two"]);
    } else {
        assert!(exec.calls().is_empty());
    }
}

#[test]
fn audit_crash_after_done_before_cursor() {
    audit_recover_step("audit-done", StepState::Done);
}
#[test]
fn audit_crash_after_unknown_before_wait() {
    audit_recover_step("audit-unknown", StepState::Unknown);
}
#[test]
fn audit_crash_after_failed_before_task_state() {
    audit_recover_step("audit-failed", StepState::Failed);
}

/// Неудача и долгий перерыв не снимают ежедневное дело, а срок после перерыва назван верно.
#[test]
fn a_daily_deed_outlives_a_failure_and_a_long_break() {
    struct Seen(Mutex<Vec<Due>>);
    impl StepExecutor for Seen {
        fn execute(&self, _: &str, _: &CancelToken) -> StepResult {
            unreachable!("дело со сроком")
        }
        fn execute_due(&self, _: &str, due: Due, _: &CancelToken) -> StepResult {
            self.0.lock().unwrap().push(due);
            StepResult::Failed(1)
        }
    }
    const DAY: i64 = 86_400;
    let clock = Arc::new(ManualWall::new(0));
    let exec = Arc::new(Seen(Mutex::new(Vec::new())));
    let store = TaskStore::open(&temp_dir("daily-fail")).unwrap();
    let (r, rx) = TaskRunner::start(
        store,
        exec.clone(),
        clock.clone(),
        Arc::new(|_| 0),
        RunnerConfig::default(),
    );
    let daily = Schedule::daily(8, 0, Weekdays::ALL);
    let id = r
        .add(NewTask::new("x", Some(daily)).step("do", false))
        .unwrap();
    let eight = 8 * 3600;
    for step in [eight, 4 * DAY + 300] {
        clock.advance(step);
        r.wake();
        assert_eq!(finished(&rx, id), FinishKind::Failed);
    }
    let due = |at, late, missed| Due { at, late, missed };
    assert_eq!(
        *exec.0.lock().unwrap(),
        [due(eight, 0, 0), due(4 * DAY + eight, 300, 3)]
    );
    let next = TaskState::Waiting(WaitFor::Until(5 * DAY + eight));
    assert_eq!(r.task(id).unwrap().state, next);
}
