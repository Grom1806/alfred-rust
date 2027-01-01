//! Потоки исполнителя: планировщик, запуск задач и шаги.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use alfred_domain::CancelToken;

use super::types::{Due, FinishKind, NeedsOwnerReason, StepResult, TaskEvent};
use super::{COMPACT_AT, Inner, MAX_SLEEP, Shared};
use crate::schedule::Schedule;
use crate::store::TaskStore;
use crate::task::{FailReason, StepState, TaskId, TaskState, WaitFor, initial_state};

/// Разбор после сбоя. Возвращает задачи, ждущие хозяина, и повторяющиеся дела, прерванные
/// посреди шага: те ждут следующего срока, иначе один сбой снял бы дело навсегда.
pub(super) fn recover(
    store: &mut TaskStore,
    now: i64,
    offset: &dyn Fn(i64) -> i32,
) -> (Vec<TaskId>, Vec<TaskId>) {
    let stuck: Vec<(TaskId, usize)> = store
        .tasks()
        .filter(|t| t.state == TaskState::Running)
        .map(|t| (t.id, t.cursor))
        .collect();
    let mut needs_owner = Vec::new();
    let mut interrupted = Vec::new();
    for (id, cursor) in stuck {
        let Some(step) = store.get(id).and_then(|t| t.steps.get(cursor)).cloned() else {
            let _ = store.set_state(id, TaskState::Pending, cursor);
            continue;
        };
        if step.state != StepState::Running {
            let _ = store.set_state(id, TaskState::Pending, cursor);
        } else if step.idempotent {
            let _ = store
                .set_step(id, cursor, StepState::Todo, step.attempts, None)
                .and_then(|()| store.set_state(id, TaskState::Pending, cursor));
        } else if let Some(state) = next_turn(store, id, now, offset) {
            let _ = store.rearm(id, state);
            interrupted.push(id);
        } else {
            // Сверка вместо повтора: исход неизвестен, решает хозяин.
            let _ = store
                .set_step(id, cursor, StepState::Unknown, step.attempts, None)
                .and_then(|()| store.set_state(id, TaskState::Waiting(WaitFor::Owner), cursor));
            needs_owner.push(id);
        }
    }
    (needs_owner, interrupted)
}

/// Ожидание следующего раза; `None`, если дело разовое.
fn next_turn(
    store: &TaskStore,
    id: TaskId,
    now: i64,
    offset: &dyn Fn(i64) -> i32,
) -> Option<TaskState> {
    let schedule = store.get(id)?.schedule.as_ref()?;
    schedule
        .repeats()
        .then(|| initial_state(Some(schedule), now.saturating_add(1), offset))
}

/// Больше этого пропущенных раз не считаем.
const MANY: u32 = 1000;

/// Срок, который дело дождалось. У повтора после долгого перерыва это последний из прошедших:
/// включили компьютер в 8:05, и сегодняшние 8:00 ещё в силе, даже если вчерашних не было.
fn due_of(shared: &Shared, g: &Inner, id: TaskId, now: i64) -> Option<Due> {
    let t = g.store.get(id)?;
    let TaskState::Waiting(WaitFor::Until(mut at)) = t.state else {
        return None;
    };
    let mut missed = 0;
    if let Some(s @ Schedule::Daily { .. }) = &t.schedule {
        while missed < MANY
            && let Some(next) = s.next_fire(at.saturating_add(1), &*shared.offset)
            && next <= now
        {
            at = next;
            missed += 1;
        }
    }
    Some(Due {
        at,
        late: now.saturating_sub(at),
        missed,
    })
}

pub(super) fn scheduler_loop(shared: &Arc<Shared>) {
    let mut g = shared.lock();
    while !g.shutdown {
        let now = shared.clock.now();
        g.workers.retain(|h| !h.is_finished());
        let deadline = pass(shared, &mut g, now);
        g = match deadline {
            Some(t) => {
                let secs = u64::try_from((t - now).clamp(1, MAX_SLEEP)).unwrap_or(1);
                shared
                    .cv
                    .wait_timeout(g, Duration::from_secs(secs))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => shared.cv.wait(g).unwrap_or_else(PoisonError::into_inner),
        };
    }
}

/// Запустить готовые задачи по порядку сроков; вернуть ближайший будущий срок.
fn pass(shared: &Arc<Shared>, g: &mut Inner, now: i64) -> Option<i64> {
    let mut ready: Vec<(i64, TaskId)> = Vec::new();
    let mut next: Option<i64> = None;
    let mut expired: Vec<(TaskId, usize)> = Vec::new();
    for t in g.store.tasks() {
        if matches!(t.state, TaskState::Waiting(WaitFor::Event(_)))
            && let Some(until) = t.schedule.as_ref().and_then(Schedule::gives_up_at)
        {
            if until <= now {
                expired.push((t.id, t.cursor));
            } else {
                next = Some(next.map_or(until, |n| n.min(until)));
            }
        }
        match &t.state {
            TaskState::Pending => ready.push((i64::MIN, t.id)),
            TaskState::Waiting(WaitFor::Until(at)) if *at <= now => ready.push((*at, t.id)),
            TaskState::Waiting(WaitFor::Until(at)) => next = Some(next.map_or(*at, |n| n.min(*at))),
            _ => {}
        }
    }
    for (id, cursor) in expired {
        if g.store.set_state(id, TaskState::Cancelled, cursor).is_ok() {
            shared.emit(TaskEvent::Expired(id));
        }
        g.waits_changed();
    }
    ready.sort_unstable();
    for (_, id) in ready {
        if g.running.len() >= shared.cfg.max_concurrent {
            break;
        }
        start_task(shared, g, id, now);
    }
    next
}

fn start_task(shared: &Arc<Shared>, g: &mut Inner, id: TaskId, now: i64) {
    let due = due_of(shared, g, id, now);
    let Some(cursor) = g.store.get(id).map(|t| t.cursor) else {
        return;
    };
    if g.store.set_state(id, TaskState::Running, cursor).is_err() {
        return;
    }
    let cancel = CancelToken::new();
    g.running.insert(id, cancel.clone());
    let s = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("alfred-task".into())
        .spawn(move || run_task(&s, id, due, &cancel));
    if let Ok(h) = spawned {
        g.workers.push(h);
    } else {
        g.running.remove(&id);
        let _ = g
            .store
            .set_state(id, TaskState::Failed(FailReason::Spawn), cursor);
    }
}

/// Что делать дальше после взгляда на задачу под замком.
enum Next {
    Run {
        idx: usize,
        line: Box<str>,
        idempotent: bool,
        attempts: u32,
    },
    Stop,
}

fn run_task(shared: &Shared, id: TaskId, due: Option<Due>, cancel: &CancelToken) {
    shared.emit(TaskEvent::Started(id));
    loop {
        let next = prepare_step(shared, id, cancel);
        let Next::Run {
            idx,
            line,
            idempotent,
            attempts,
        } = next
        else {
            break;
        };
        let result = match due.filter(|_| idx == 0) {
            Some(due) => shared.exec.execute_due(&line, due, cancel),
            None => shared.exec.execute(&line, cancel),
        };
        if !finish_step(shared, id, idx, idempotent, attempts, result, cancel) {
            break;
        }
    }
    let mut g = shared.lock();
    g.running.remove(&id);
    g.pause_req.remove(&id);
    if g.store.journal_lines() > COMPACT_AT {
        let _ = g.store.compact();
    }
    drop(g);
    shared.cv.notify_all();
}

/// Решить, что делать с задачей: отмена, пауза, конец или следующий шаг (с записью намерения).
fn prepare_step(shared: &Shared, id: TaskId, cancel: &CancelToken) -> Next {
    let mut g = shared.lock();
    let Some((mut cursor, mut step)) = g
        .store
        .get(id)
        .map(|t| (t.cursor, t.steps.get(t.cursor).cloned()))
    else {
        return Next::Stop;
    };
    // Журнал старого вида мог оборваться между итогом шага и указателем: сделанное
    // не повторяется.
    while step.as_ref().is_some_and(|s| s.state == StepState::Done) {
        cursor += 1;
        if g.store.set_state(id, TaskState::Running, cursor).is_err() {
            return Next::Stop;
        }
        step = g.store.get(id).and_then(|t| t.steps.get(cursor).cloned());
    }
    if cancel.is_cancelled() {
        if g.shutdown && wait_again(shared, &mut g, id, FinishKind::Cancelled) {
            return Next::Stop;
        }
        if g.store.set_state(id, TaskState::Cancelled, cursor).is_ok() {
            shared.emit(TaskEvent::Finished(id, FinishKind::Cancelled));
        }
        return Next::Stop;
    }
    if g.pause_req.remove(&id) {
        let _ = g.store.set_state(id, TaskState::Paused, cursor);
        return Next::Stop;
    }
    let Some(step) = step else {
        complete(shared, &mut g, id);
        return Next::Stop;
    };
    // Перед самым исполнением: неясный и окончательно проваленный шаг не повторяются.
    match step.state {
        StepState::Unknown => {
            if wait_again(shared, &mut g, id, FinishKind::Failed) {
                return Next::Stop;
            }
            let _ = g
                .store
                .set_state(id, TaskState::Waiting(WaitFor::Owner), cursor);
            shared.emit(TaskEvent::NeedsOwner(id, NeedsOwnerReason::UnknownOutcome));
            return Next::Stop;
        }
        StepState::Failed => {
            if wait_again(shared, &mut g, id, FinishKind::Failed) {
                return Next::Stop;
            }
            let code = step.result_summary_code.unwrap_or(0);
            let reason = if step.idempotent {
                FailReason::RetriesExhausted(code)
            } else {
                FailReason::StepFailed(code)
            };
            let _ = g.store.set_state(id, TaskState::Failed(reason), cursor);
            shared.emit(TaskEvent::Finished(id, FinishKind::Failed));
            return Next::Stop;
        }
        _ => {}
    }
    let (line, idempotent, attempts) = (
        step.line.as_str().into(),
        step.idempotent,
        step.attempts + 1,
    );
    // Намерение на диск (с fsync) до действия: без него не действуем.
    if g.store
        .set_step(id, cursor, StepState::Running, attempts, None)
        .is_err()
    {
        let _ = g
            .store
            .set_state(id, TaskState::Failed(FailReason::StoreError), cursor);
        shared.emit(TaskEvent::Finished(id, FinishKind::Failed));
        return Next::Stop;
    }
    Next::Run {
        idx: cursor,
        line,
        idempotent,
        attempts,
    }
}

/// Записать итог шага. `true` — продолжать со следующим шагом.
fn finish_step(
    shared: &Shared,
    id: TaskId,
    idx: usize,
    idempotent: bool,
    attempts: u32,
    result: StepResult,
    cancel: &CancelToken,
) -> bool {
    let mut g = shared.lock();
    match result {
        StepResult::Done(code) => {
            let ok = g
                .store
                .finish_step(
                    id,
                    idx,
                    StepState::Done,
                    attempts,
                    Some(code),
                    TaskState::Running,
                    idx + 1,
                )
                .is_ok();
            if ok {
                shared.emit(TaskEvent::StepDone(id, idx));
            }
            ok
        }
        StepResult::Failed(code) => {
            // Повторяющееся дело не снимается ни неудачей, ни закрытием Альфреда посреди шага:
            // его снимает только хозяин.
            let retry = idempotent && attempts < shared.cfg.max_attempts;
            let closing = g.shutdown;
            let gone = if cancel.is_cancelled() {
                closing.then_some(FinishKind::Cancelled)
            } else {
                (!retry).then_some(FinishKind::Failed)
            };
            if gone.is_some_and(|kind| wait_again(shared, &mut g, id, kind)) {
                return false;
            }
            let (step, state, event) = if cancel.is_cancelled() {
                (
                    StepState::Todo,
                    TaskState::Cancelled,
                    TaskEvent::Finished(id, FinishKind::Cancelled),
                )
            } else if retry {
                let at = shared.clock.now().saturating_add(shared.backoff(attempts));
                (
                    StepState::Todo,
                    TaskState::Waiting(WaitFor::Until(at)),
                    TaskEvent::Waiting(id),
                )
            } else {
                let reason = if idempotent {
                    FailReason::RetriesExhausted(code)
                } else {
                    FailReason::StepFailed(code)
                };
                (
                    StepState::Failed,
                    TaskState::Failed(reason),
                    TaskEvent::Finished(id, FinishKind::Failed),
                )
            };
            let _ = g
                .store
                .finish_step(id, idx, step, attempts, Some(code), state, idx);
            shared.emit(event);
            false
        }
        StepResult::Unknown => {
            if wait_again(shared, &mut g, id, FinishKind::Failed) {
                return false;
            }
            let _ = g.store.finish_step(
                id,
                idx,
                StepState::Unknown,
                attempts,
                None,
                TaskState::Waiting(WaitFor::Owner),
                idx,
            );
            shared.emit(TaskEvent::NeedsOwner(id, NeedsOwnerReason::UnknownOutcome));
            false
        }
    }
}

/// Повторяющееся дело ждёт следующего срока; `false`: дело разовое или срок не записался.
fn wait_again(shared: &Shared, g: &mut Inner, id: TaskId, kind: FinishKind) -> bool {
    let Some(state) = next_turn(&g.store, id, shared.clock.now(), &*shared.offset) else {
        return false;
    };
    // Одной записью: сбой между сбросом и сроком не должен запускать цикл второй раз.
    if g.store.rearm(id, state).is_err() {
        return false;
    }
    shared.emit(TaskEvent::Finished(id, kind));
    shared.emit(TaskEvent::Waiting(id));
    true
}

/// Все шаги выполнены: разовая задача завершена, повторяющаяся ждёт следующего срока.
fn complete(shared: &Shared, g: &mut Inner, id: TaskId) {
    if wait_again(shared, g, id, FinishKind::Done) {
        return;
    }
    let Some(cursor) = g.store.get(id).map(|t| t.cursor) else {
        return;
    };
    let _ = g.store.set_state(id, TaskState::Done, cursor);
    shared.emit(TaskEvent::Finished(id, FinishKind::Done));
}
