//! Назначенное для листа на экране: вид и срок. Слова дел сюда не переходят.

use alfred_domain::Day;
use alfred_exec::{Coming, ComingKind, Due};
use alfred_tasks::{Schedule, Task, local_day};

use super::{due_at, is_timer, is_wait, local_minute, planned_at};
use crate::commands::tasks::{DO, POWER, REPORT, utc_offset_minutes};
use crate::waits::Event;

/// Таймеры, напоминания и то, что назначено на время, по порядку сроков.
pub(super) fn timers(all: &[Task], now: i64) -> Vec<Coming> {
    let mut rows: Vec<(i64, ComingKind)> = all
        .iter()
        .filter_map(|t| {
            let kind = if is_timer(t) {
                ComingKind::Timer
            } else {
                ComingKind::Reminder
            };
            due_at(t).map(|at| (at, kind))
        })
        .collect();
    rows.extend(all.iter().filter(|t| is_wait(t)).filter_map(timed));
    in_order(rows, now)
}

/// Расписание: дела и напоминания; у повторов виден ближайший раз.
pub(super) fn agenda(all: &[Task], now: i64) -> Vec<Coming> {
    let row = |t: &Task| {
        let at = planned_at(t)?;
        if due_at(t).is_some() {
            return Some((at, ComingKind::Reminder));
        }
        timed(t).or_else(|| Some((at, power(t).unwrap_or(ComingKind::Deed))))
    };
    in_order(all.iter().filter_map(row).collect(), now)
}

/// Строки со сроком, ближайшая первой.
fn in_order(mut rows: Vec<(i64, ComingKind)>, now: i64) -> Vec<Coming> {
    rows.sort_by_key(|(at, _)| *at);
    rows.into_iter()
        .map(|(at, kind)| Coming {
            kind,
            due: due(at, now),
        })
        .collect()
}

/// Все ожидания: сначала со сроком, потом ждущие события.
pub(super) fn waits(all: &[Task], now: i64) -> Vec<Coming> {
    let mut rows: Vec<(Option<i64>, ComingKind)> = all
        .iter()
        .filter(|t| is_wait(t))
        .filter_map(|t| match timed(t) {
            Some((at, kind)) => Some((Some(at), kind)),
            None => awaited(t).map(|kind| (None, kind)),
        })
        .collect();
    rows.sort_by_key(|(at, _)| (at.is_none(), *at));
    rows.into_iter()
        .map(|(at, kind)| Coming {
            kind,
            due: at.and_then(|at| due(at, now)),
        })
        .collect()
}

/// Выключение или перезагрузка, если дело про это.
fn power(t: &Task) -> Option<ComingKind> {
    let mut lines = t.steps.iter().map(|s| s.line.as_str());
    let rest = lines.find_map(|line| line.strip_prefix(POWER))?;
    Some(if rest.starts_with("restart") {
        ComingKind::Restart
    } else {
        ComingKind::Shutdown
    })
}

/// Срок ожидания на время. Выключение начинается раньше срока ради предупреждения, поэтому
/// настоящий срок берётся из его шага.
fn timed(t: &Task) -> Option<(i64, ComingKind)> {
    let Some(Schedule::At(start)) = t.schedule else {
        return None;
    };
    let said = t.steps.iter().find_map(|s| {
        let line = s.line.as_str();
        let due = match line.strip_prefix(POWER) {
            Some(rest) => rest.split_whitespace().nth(1),
            None => line
                .strip_prefix(DO)
                .or_else(|| line.strip_prefix(REPORT))?
                .split_whitespace()
                .next(),
        };
        due?.parse::<i64>().ok().filter(|at| *at > 0)
    });
    Some((said.unwrap_or(start), power(t).unwrap_or(ComingKind::Deed)))
}

/// Какого события ждёт дело.
fn awaited(t: &Task) -> Option<ComingKind> {
    let Some(Schedule::AfterBy { event, .. }) = &t.schedule else {
        return None;
    };
    power(t).or_else(|| {
        Some(match Event::parse(event)? {
            Event::Download { .. } => ComingKind::Download,
            Event::Install { .. } => ComingKind::Install,
            Event::Closed { .. } => ComingKind::Closing,
            Event::Opened { .. } => ComingKind::Opening,
        })
    })
}

fn due(at: i64, now: i64) -> Option<Due> {
    let offset = |t: i64| utc_offset_minutes(t);
    let day = local_day(at, &offset);
    Some(Due {
        in_secs: u32::try_from((at - now).max(0)).unwrap_or(u32::MAX),
        minute: u16::try_from(local_minute(at)).ok()?,
        ahead: u32::try_from(day - local_day(now, &offset)).unwrap_or(0),
        date: Day::from_number(day)?,
    })
}

#[cfg(test)]
mod tests {
    use alfred_tasks::{NewTask, Step, TaskId, TaskState};

    use super::*;

    /// Выключение начинается раньше ради предупреждения: на лист идёт настоящий срок.
    #[test]
    fn a_shutdown_shows_when_it_happens_not_when_it_warns() {
        let task = Task {
            id: TaskId(1),
            title: NewTask::new("выключить", None).title,
            created: 0,
            state: TaskState::Pending,
            steps: vec![Step::new(&format!("{POWER}shutdown 1000 60 "), false)],
            cursor: 0,
            schedule: Some(Schedule::At(940)),
            owner_visible_progress: true,
        };
        let rows = timers(&[task], 100);
        let row = rows.first().map(|r| (r.kind, r.due.map(|d| d.in_secs)));
        assert_eq!(row, Some((ComingKind::Shutdown, Some(900))));
    }
}
