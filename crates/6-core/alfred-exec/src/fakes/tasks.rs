//! Подделка дел.

use std::sync::{Arc, Mutex};

use super::lock;
use crate::services::{HandsError, Planned, Reminded, TaskHands};

/// Минута суток, «любая половина суток», день, о чём.
type TimedReminder = (u16, bool, alfred_domain::RemindDay, String);

/// Подделка дел: списки напоминаний и таймеров.
#[derive(Debug, Default)]
pub struct FakeTasks {
    reminders: Arc<Mutex<Vec<(u32, String)>>>,
    timers: Arc<Mutex<Vec<u32>>>,
    at: Arc<Mutex<Vec<TimedReminder>>>,
    waits: Arc<Mutex<Vec<alfred_domain::WaitPlan>>>,
    /// Снятое напоминание, пока его не вернули.
    gone: Mutex<Option<TimedReminder>>,
}

impl FakeTasks {
    /// Пустой список дел.
    pub fn new() -> Self {
        Self::default()
    }

    /// Напоминания: через сколько секунд и о чём.
    pub fn reminders(&self) -> Vec<(u32, String)> {
        lock(&self.reminders).clone()
    }

    /// Напоминания на время: минута суток, «любая половина суток», «завтра», о чём.
    pub fn reminders_at(&self) -> Vec<(u16, bool, alfred_domain::RemindDay, String)> {
        lock(&self.at).clone()
    }

    /// Поставленные ожидания.
    pub fn waiting(&self) -> Vec<alfred_domain::WaitPlan> {
        lock(&self.waits).clone()
    }

    /// Таймеры в секундах.
    pub fn timers(&self) -> Vec<u32> {
        lock(&self.timers).clone()
    }
}

/// Добавить дело в список; откат убирает именно его.
fn plan<T: PartialEq + Clone + Send + 'static>(list: &Arc<Mutex<Vec<T>>>, item: T) -> Planned {
    lock(list).push(item.clone());
    let list = Arc::clone(list);
    Planned {
        undo: Box::new(move || {
            let mut l = lock(&list);
            if let Some(i) = l.iter().rposition(|x| *x == item) {
                l.remove(i);
            }
            drop(l);
            Ok(false)
        }),
    }
}

/// Когда наступит это время на часах подделки. Час без «утра» и «вечера» ближайший, как и у настоящих
/// дел: «в шесть» в десять утра это 18:00.
fn nearest(minute: u16, either_half: bool, tomorrow: bool) -> Reminded {
    const NOW: u16 = 10 * 60;
    let ahead = |m: u16| (m + 1440 - NOW - 1) % 1440;
    let other = (minute + 720) % 1440;
    let is_other = either_half && !tomorrow && ahead(other) < ahead(minute);
    let minute = if is_other { other } else { minute };
    Reminded {
        minute,
        tomorrow: tomorrow || minute <= NOW,
        named: None,
    }
}

impl TaskHands for FakeTasks {
    /// Среда, 23.12.2026, 10:00 по Берлину.
    fn now(&self) -> (i64, i32) {
        (1_798_016_400, 60)
    }

    fn remind(&self, after_secs: u32, text: &str) -> Result<Planned, HandsError> {
        Ok(plan(&self.reminders, (after_secs, text.to_owned())))
    }

    fn timer(&self, secs: u32) -> Result<Planned, HandsError> {
        Ok(plan(&self.timers, secs))
    }

    fn remind_at(
        &self,
        minute: u16,
        either_half: bool,
        day: alfred_domain::RemindDay,
        text: &str,
    ) -> Result<(Reminded, Planned), HandsError> {
        let planned = plan(&self.at, (minute, either_half, day, text.to_owned()));
        let tomorrow = day == alfred_domain::RemindDay::Tomorrow;
        Ok((nearest(minute, either_half, tomorrow), planned))
    }

    fn wait(
        &self,
        wanted: &alfred_domain::WaitPlan,
    ) -> Result<(Option<crate::WaitNote>, Planned), HandsError> {
        Ok((None, plan(&self.waits, wanted.clone())))
    }

    fn soonest(&self, minute: u16, either_half: bool, tomorrow: bool) -> Option<Reminded> {
        Some(nearest(minute, either_half, tomorrow))
    }

    fn waits(&self) -> Result<Vec<Box<str>>, HandsError> {
        let waits = lock(&self.waits);
        Ok(waits.iter().map(|w| w.until.title().into()).collect())
    }

    fn cancel_waits(&self, pick: &alfred_domain::WaitPick) -> Result<Vec<Box<str>>, HandsError> {
        let mut waits = lock(&self.waits);
        let gone = if matches!(pick, alfred_domain::WaitPick::Last) {
            waits.pop().into_iter().collect()
        } else {
            std::mem::take(&mut *waits)
        };
        Ok(gone.iter().map(|w| w.until.title().into()).collect())
    }

    fn agenda(&self) -> Result<Vec<Box<str>>, HandsError> {
        let mut all = self.waits()?;
        let at = lock(&self.at);
        all.extend(at.iter().map(|(minute, _, _, text)| {
            format!("в {}:{:02} напомнить «{text}»", minute / 60, minute % 60).into()
        }));
        Ok(all)
    }

    fn cancel_planned(&self, about: &str, _all: bool) -> Result<crate::ReminderOff, HandsError> {
        self.cancel_reminder(about)
    }

    fn cancel_reminder(&self, about: &str) -> Result<crate::ReminderOff, HandsError> {
        let mut at = lock(&self.at);
        Ok(match at.iter().position(|r| r.3.contains(about)) {
            Some(i) => {
                let gone = at.remove(i);
                *lock(&self.gone) = Some(gone.clone());
                crate::ReminderOff::Gone(gone.3.into())
            }
            None => crate::ReminderOff::Absent(Vec::new()),
        })
    }

    fn take_undo(&self) -> Option<crate::UndoFn> {
        let gone = lock(&self.gone).take()?;
        let at = Arc::clone(&self.at);
        Some(Box::new(move || {
            lock(&at).push(gone);
            Ok(false)
        }))
    }

    fn timers(&self, op: alfred_domain::TimersOp) -> Result<crate::TimersReport, HandsError> {
        let mut t = lock(&self.timers);
        let count = u32::try_from(t.len()).unwrap_or(u32::MAX);
        let next = t.iter().min().copied();
        Ok(match op {
            alfred_domain::TimersOp::CancelNext => {
                if let Some(i) = t.iter().position(|s| Some(*s) == next) {
                    t.remove(i);
                }
                crate::TimersReport {
                    count: count.min(1),
                    next_in_secs: t.iter().min().copied(),
                    reminders: 0,
                    coming: Vec::new(),
                }
            }
            alfred_domain::TimersOp::CancelTimers | alfred_domain::TimersOp::CancelAll => {
                t.clear();
                crate::TimersReport {
                    count,
                    next_in_secs: None,
                    reminders: 0,
                    coming: Vec::new(),
                }
            }
            alfred_domain::TimersOp::Remaining
            | alfred_domain::TimersOp::List
            | alfred_domain::TimersOp::Watch(_) => crate::TimersReport {
                count,
                next_in_secs: next,
                reminders: 0,
                coming: Vec::new(),
            },
        })
    }
}
