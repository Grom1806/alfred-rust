//! Руки в дела: `TaskHands` поверх запущенного `TaskRunner`.
//!
//! Напоминание и таймер - задачи из одного шага `say <текст>`: исполнитель сам скажет их в срок
//! через `deliver` (печать в текстовом режиме, речь в голосовом). Исполнитель создаётся позже рук,
//! поэтому здесь слабая ссылка: ушёл исполнитель - дела недоступны, а не зависают.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_domain::{Day, RemindDay, TimersOp, WaitPick, WaitPlan, WaitThen, WaitUntil};
use alfred_exec::{
    Coming, HandsError, NamedDay, Planned, Reminded, ReminderOff, TaskHands, TimersReport, UndoFn,
    WaitNote,
};
use alfred_tasks::{
    NewTask, NoDay, Schedule, SystemWall, Task, TaskId, TaskState, WaitFor, WallClock, local_day,
    next_local_time, on_day, reminder, scheduled, timer,
};

use crate::commands::tasks::{
    DO, INSTALL, OPEN_INSTALLED, POWER, POWER_WARN, REMOVE, REPORT, TELL, TaskLink,
};
use crate::waits::{Event, Senses};

mod coming;

/// Что говорим, когда таймер без текста сработал.
pub(crate) const TIMER_TEXT: &str = "Таймер сработал.";

/// Дольше суток ничего не ждём: забытое ожидание не должно сработать через неделю.
const WAIT_SECS: i64 = 86_400;

/// Руки в дела хозяина.
pub(crate) struct TaskAdapter {
    link: TaskLink,
    /// Те же часы, по которым идёт исполнитель.
    clock: Arc<dyn WallClock>,
    senses: Option<Arc<dyn Senses>>,
    /// Как вернуть снятое последним.
    undo: Mutex<Option<UndoFn>>,
}

impl TaskAdapter {
    /// Руки, которые найдут исполнитель по связке, когда он запустится.
    pub(crate) fn new(link: TaskLink) -> Self {
        Self::by_clock(link, Arc::new(SystemWall))
    }

    /// Те же руки по другим часам: у поддельного стола день всегда один и тот же.
    pub(crate) fn by_clock(link: TaskLink, clock: Arc<dyn WallClock>) -> Self {
        Self {
            link,
            clock,
            senses: None,
            undo: Mutex::new(None),
        }
    }

    /// С глазами: сразу видно, качается ли что-нибудь и открыта ли программа.
    pub(crate) fn with_senses(mut self, senses: Option<Arc<dyn Senses>>) -> Self {
        self.senses = senses;
        self
    }

    /// Чего ждать строкой события и что об этом сказать сразу.
    fn event(&self, until: &WaitUntil, now: i64) -> Option<(Event, Option<WaitNote>)> {
        let senses = self.senses.as_deref();
        Some(match until {
            WaitUntil::Downloaded { all } => {
                let idle = senses
                    .and_then(Senses::downloads)
                    .is_some_and(|f| !crate::waits::downloading(&f));
                let event = Event::Download {
                    all: *all,
                    since: now,
                };
                (event, idle.then_some(WaitNote::NothingDownloading))
            }
            WaitUntil::Installed { name } => (
                Event::Install {
                    since: now,
                    name: name.as_str().to_owned(),
                },
                None,
            ),
            WaitUntil::Closed { app, .. } => {
                // Не узнали, открыта ли: сначала увидим её открытой, потом поверим закрытию.
                let open = senses.and_then(|s| s.windows(app)).map(|w| !w.is_empty());
                let later = open != Some(true);
                let event = Event::Closed {
                    app: app.clone(),
                    later,
                };
                (event, (open == Some(false)).then_some(WaitNote::NotOpen))
            }
            WaitUntil::Opened { app, .. } => (Event::Opened { app: app.clone() }, None),
            WaitUntil::After { .. } | WaitUntil::At { .. } | WaitUntil::Day { .. } => return None,
        })
    }

    fn runner(&self) -> Result<std::sync::Arc<alfred_tasks::TaskRunner>, HandsError> {
        self.link
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or(HandsError::Unavailable)
    }

    /// Погасить звонок, который звенит сейчас, и назвать его. `about`: о чём просьба; если не о нём,
    /// он звенит дальше.
    fn hush_bell(&self, about: &str) -> Option<String> {
        const ABOUT_BELL: [&str; 3] = ["будильник", "таймер", "звонок"];
        let low = about.to_lowercase();
        let about_it = |w: &str| ABOUT_BELL.iter().any(|b| w.starts_with(b));
        let words = low.split(|c: char| !c.is_alphanumeric());
        if words.filter(|w| !w.is_empty()).all(about_it) {
            self.link.hush()
        } else {
            None
        }
    }

    /// Запомнить снятое, чтобы «верни как было» поставило его снова на то же время.
    fn keep(&self, runner: &std::sync::Arc<alfred_tasks::TaskRunner>, gone: Vec<Task>) {
        if gone.is_empty() {
            return;
        }
        let runner = std::sync::Arc::downgrade(runner);
        let undo: UndoFn = Box::new(move || {
            let runner = runner.upgrade().ok_or(HandsError::Unavailable)?;
            for task in gone {
                runner
                    .add(task.again())
                    .map_err(|_| HandsError::Failed("не всё вернулось"))?;
            }
            Ok(false)
        });
        *self.undo.lock().unwrap_or_else(PoisonError::into_inner) = Some(undo);
    }

    /// Снять поставленное на время по словам или часу `about`: одно или, если просят, всё.
    fn call_off(
        &self,
        about: &str,
        every: bool,
        at: impl Fn(&Task) -> Option<i64>,
        name: impl Fn(&Task, i64, i64) -> Box<str>,
    ) -> Result<ReminderOff, HandsError> {
        let runner = self.runner()?;
        let now = self.clock.now();
        let all = runner.tasks();
        let mut placed: Vec<(i64, &Task)> =
            all.iter().filter_map(|t| at(t).map(|at| (at, t))).collect();
        placed.sort_unstable_by_key(|(at, t)| (*at, t.id));
        let about = About::new(about);
        let picked: Vec<&(i64, &Task)> = placed.iter().filter(|(at, t)| about.is(t, *at)).collect();
        let named = |(at, t): &(i64, &Task)| name(t, *at, now);
        Ok(match picked.as_slice() {
            [] => ReminderOff::Absent(placed.iter().map(named).collect()),
            many if many.len() == 1 || every => {
                // Каждую отмену сверяем: не записалась, значит дело ещё сработает.
                let gone: Vec<Task> = many
                    .iter()
                    .filter(|p| runner.cancel(p.1.id))
                    .map(|p| p.1.clone())
                    .collect();
                let whole = gone.len() == many.len();
                self.keep(&runner, gone);
                if !whole {
                    return Err(HandsError::Failed("не отменилось"));
                }
                let gone_names: Vec<Box<str>> = many.iter().map(|p| named(p)).collect();
                ReminderOff::Gone(gone_names.join("; ").into())
            }
            many => ReminderOff::Which(many.iter().map(|p| named(p)).collect()),
        })
    }

    /// Записать дело; откат снимает именно его, даже если рядом есть более близкое.
    fn plan(&self, task: alfred_tasks::NewTask) -> Result<Planned, HandsError> {
        let runner = self.runner()?;
        let id = runner
            .add(task)
            .map_err(|_| HandsError::Failed("дело не записалось"))?;
        let runner = std::sync::Arc::downgrade(&runner);
        Ok(Planned {
            undo: Box::new(move || {
                let runner = runner.upgrade().ok_or(HandsError::Unavailable)?;
                if runner.cancel(id) {
                    Ok(false)
                } else {
                    Err(HandsError::Failed("оно уже сработало или снято"))
                }
            }),
        })
    }
}

impl TaskHands for TaskAdapter {
    fn now(&self) -> (i64, i32) {
        let now = self.clock.now();
        (now, crate::commands::tasks::utc_offset_minutes(now))
    }

    fn remind(&self, after_secs: u32, text: &str) -> Result<Planned, HandsError> {
        let at = self.clock.now().saturating_add(i64::from(after_secs));
        self.plan(reminder(at, text))
    }

    fn remind_at(
        &self,
        minute: u16,
        either_half: bool,
        day: RemindDay,
        text: &str,
    ) -> Result<(Reminded, Planned), HandsError> {
        let now = self.clock.now();
        let (schedule, said) = if matches!(day, RemindDay::Nearest | RemindDay::Tomorrow) {
            let (at, said) = next_time(now, minute, either_half, day == RemindDay::Tomorrow)?;
            (Schedule::At(at), said)
        } else {
            named_time(now, minute, day)?
        };
        let planned = self.plan(scheduled(schedule, text))?;
        Ok((said, planned))
    }

    fn timer(&self, secs: u32) -> Result<Planned, HandsError> {
        self.plan(timer(
            self.clock.now(),
            Duration::from_secs(u64::from(secs)),
            TIMER_TEXT,
        ))
    }

    fn wait(&self, plan: &WaitPlan) -> Result<(Option<WaitNote>, Planned), HandsError> {
        if matches!(&plan.then, Some(WaitThen::ChatReport(chats)) if chats.is_empty()) {
            return Err(HandsError::Failed("не названо, какие мессенджеры читать"));
        }
        let now = self.clock.now();
        let (schedule, note, title, due) = match &plan.until {
            WaitUntil::After { secs } => {
                let at = now.saturating_add(i64::from(*secs));
                let offset = i64::from(crate::commands::tasks::utc_offset_minutes(at)) * 60;
                let minute = (at + offset).rem_euclid(86_400) / 60;
                let title = format!("наступит {}:{:02}", minute / 60, minute % 60);
                (Schedule::At(at), None, title, at)
            }
            WaitUntil::At {
                minute,
                either_half,
                tomorrow,
            } => {
                let (at, said) = next_time(now, *minute, *either_half, *tomorrow)?;
                let day = if said.tomorrow { "завтра " } else { "" };
                let title = format!("наступит {day}{}:{:02}", said.minute / 60, said.minute % 60);
                (Schedule::At(at), Some(WaitNote::At(said)), title, at)
            }
            WaitUntil::Day { minute, day } => {
                let (schedule, said) = named_time(now, *minute, *day)?;
                let date = said.named.map_or_else(String::new, |on| {
                    format!("{}.{:02} ", on.date.day, on.date.month)
                });
                let title = format!("наступит {date}{}:{:02}", minute / 60, minute % 60);
                // У повтора срок каждый раз свой, его называет исполнитель.
                let at = match schedule {
                    Schedule::At(at) => at,
                    _ => 0,
                };
                (schedule, Some(WaitNote::At(said)), title, at)
            }
            until => {
                let (event, note) = self
                    .event(until, now)
                    .ok_or(HandsError::Failed("непонятно, чего ждать"))?;
                let schedule = Schedule::AfterBy {
                    event: event.key().into(),
                    until: now.saturating_add(WAIT_SECS),
                };
                (schedule, note, until.title(), 0)
            }
        };
        let event = match &schedule {
            Schedule::AfterBy { event, .. } => event.to_string(),
            _ => String::new(),
        };
        // Шаг выключения начинается раньше срока: последнюю минуту он предупреждает.
        let warn = if due > 0 {
            (due - now).clamp(0, POWER_WARN)
        } else {
            POWER_WARN
        };
        let schedule = match schedule {
            Schedule::At(at) if matches!(plan.then, Some(WaitThen::Power { .. })) => {
                Schedule::At(at - warn)
            }
            other => other,
        };
        let title = title_with(title, plan.then.as_ref());
        let mut task = NewTask::new(&one_line(&title), Some(schedule)).visible();
        if let Some(say) = &plan.say {
            // Повторить слова безвредно, дело второй раз само не повторится.
            task = if say.is_empty() {
                let news = one_line(&plan.until.news());
                task.step(&format!("{TELL}{event}\t{news}"), true)
            } else {
                task.step(&format!("say {}", one_line(say.as_str())), true)
            };
        }
        match &plan.then {
            Some(WaitThen::Ask(words)) => {
                task = task.step(&format!("{DO}{due} {}", one_line(words.as_str())), false);
            }
            Some(WaitThen::ChatReport(chats)) => {
                let chats = one_line(chats.as_str());
                task = task.step(&format!("{REPORT}{due} {chats}"), false);
            }
            Some(WaitThen::OpenInstalled) => {
                task = task.step(&format!("{OPEN_INSTALLED}{event}"), false);
            }
            Some(WaitThen::Power { restart }) => {
                let what = if *restart { "restart" } else { "shutdown" };
                task = task.step(&format!("{POWER}{what} {due} {warn} {event}"), false);
            }
            None => {}
        }
        Ok((note, self.plan(task)?))
    }

    fn soonest(&self, minute: u16, either_half: bool, tomorrow: bool) -> Option<Reminded> {
        next_time(self.clock.now(), minute, either_half, tomorrow)
            .ok()
            .map(|(_, said)| said)
    }

    fn waits(&self) -> Result<Vec<Box<str>>, HandsError> {
        let tasks = self.runner()?.tasks();
        Ok(tasks
            .iter()
            .filter(|t| is_wait(t))
            .map(|t| t.title.as_str().into())
            .collect())
    }

    fn wait_rows(&self, planned: bool) -> Vec<Coming> {
        let Ok(runner) = self.runner() else {
            return Vec::new();
        };
        let (all, now) = (runner.tasks(), self.clock.now());
        if planned {
            coming::agenda(&all, now)
        } else {
            coming::waits(&all, now)
        }
    }

    fn cancel_waits(&self, pick: &WaitPick) -> Result<Vec<Box<str>>, HandsError> {
        let runner = self.runner()?;
        let mut picked: Vec<(TaskId, Box<str>)> = runner
            .tasks()
            .iter()
            .filter(|t| is_wait(t) && is_picked(t, pick))
            .map(|t| (t.id, t.title.as_str().into()))
            .collect();
        picked.sort_unstable();
        if matches!(pick, WaitPick::Last) {
            picked.drain(..picked.len().saturating_sub(1));
        }
        // Каждую отмену сверяем: не записалась, значит дело ещё сработает.
        let failed = picked.iter().filter(|(id, _)| !runner.cancel(*id));
        if failed.count() > 0 {
            return Err(HandsError::Failed("не всё отменилось"));
        }
        Ok(picked.into_iter().map(|(_, title)| title).collect())
    }

    fn take_undo(&self) -> Option<UndoFn> {
        self.undo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn agenda(&self) -> Result<Vec<Box<str>>, HandsError> {
        let all = self.runner()?.tasks();
        let mut planned: Vec<(i64, &Task)> = all
            .iter()
            .filter_map(|t| planned_at(t).map(|at| (at, t)))
            .collect();
        planned.sort_unstable_by_key(|(at, t)| (*at, t.id));
        let now = self.clock.now();
        Ok(planned
            .iter()
            .map(|(at, t)| planned_name(t, *at, now))
            .collect())
    }

    fn cancel_planned(&self, about: &str, every: bool) -> Result<ReminderOff, HandsError> {
        self.call_off(about, every, planned_at, planned_name)
    }

    fn cancel_reminder(&self, about: &str) -> Result<ReminderOff, HandsError> {
        // «Выключи будильник», пока звенит: это о нём, а завтрашний остаётся.
        if let Some(text) = self.hush_bell(about) {
            return Ok(ReminderOff::Gone(format!("«{text}»").into()));
        }
        let reminder = |t: &Task| due_at(t).filter(|_| !is_timer(t));
        let off = self.call_off(about, false, reminder, reminder_name)?;
        // «Отмени напоминание про телеграм», а стоит дело «открой телеграм».
        if matches!(off, ReminderOff::Absent(_)) && !about.trim().is_empty() {
            let deed = self.call_off(about, false, planned_at, planned_name)?;
            if !matches!(deed, ReminderOff::Absent(_)) {
                return Ok(deed);
            }
        }
        Ok(off)
    }

    fn timers(&self, op: TimersOp) -> Result<TimersReport, HandsError> {
        let rang = op.cancels() && self.hush_bell("").is_some();
        // «Выключи таймер», пока звенит: это о нём, а следующий остаётся. «Отмени всё» снимает и их.
        if rang && op != TimersOp::CancelAll {
            return Ok(TimersReport {
                count: 1,
                next_in_secs: None,
                reminders: 0,
                coming: Vec::new(),
            });
        }
        let runner = self.runner()?;
        let now = self.clock.now();
        // Только напоминания и таймеры: одиночное «say» на момент; долгие дела хозяина не трогаем.
        let all = runner.tasks();
        let mut pending: Vec<(i64, TaskId)> = all
            .iter()
            .filter_map(|t| due_at(t).map(|at| (at, t.id)))
            .collect();
        let mut reminders = 0;
        if matches!(op, TimersOp::CancelNext | TimersOp::CancelTimers) {
            let every = pending.len();
            pending.retain(|(_, id)| all.iter().any(|t| t.id == *id && is_timer(t)));
            reminders = every - pending.len();
        }
        pending.sort_unstable();
        let cancelled: Vec<_> = match op {
            TimersOp::CancelNext => pending.drain(..pending.len().min(1)).collect(),
            TimersOp::CancelTimers | TimersOp::CancelAll => std::mem::take(&mut pending),
            TimersOp::Remaining | TimersOp::List | TimersOp::Watch(_) => Vec::new(),
        };
        // Каждую отмену сверяем: не записалась, значит таймер ещё прозвонит.
        let gone: Vec<Task> = cancelled
            .iter()
            .filter(|(_, id)| runner.cancel(*id))
            .filter_map(|(_, id)| all.iter().find(|t| t.id == *id).cloned())
            .collect();
        let whole = gone.len() == cancelled.len();
        self.keep(&runner, gone);
        if !whole {
            return Err(HandsError::Failed("не всё отменилось"));
        }
        let coming = if op.cancels() {
            Vec::new()
        } else {
            coming::timers(&all, now)
        };
        let count = if op.cancels() {
            cancelled.len() + usize::from(rang)
        } else {
            pending.len()
        };
        Ok(TimersReport {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            next_in_secs: pending
                .first()
                .map(|(at, _)| u32::try_from((at - now).max(0)).unwrap_or(u32::MAX)),
            reminders: u32::try_from(reminders).unwrap_or(u32::MAX),
            coming,
        })
    }
}

/// Ближайший момент местного времени и как его назвать.
fn next_time(
    now: i64,
    minute: u16,
    either_half: bool,
    tomorrow: bool,
) -> Result<(i64, Reminded), HandsError> {
    let offset = |t: i64| crate::commands::tasks::utc_offset_minutes(t);
    // Час без «утра/вечера»: из двух половин суток берётся та, что наступит раньше.
    let other = (minute + 720) % 1440;
    let halves = [Some(minute), either_half.then_some(other)];
    let (at, minute) = halves
        .into_iter()
        .flatten()
        .filter_map(|m| next_local_time(now, m, tomorrow, &offset).map(|at| (at, m)))
        .min()
        .ok_or(HandsError::Failed("время не разобрать"))?;
    let said = Reminded {
        minute,
        tomorrow: local_day(at, &offset) != local_day(now, &offset),
        named: None,
    };
    Ok((at, said))
}

/// Момент в названный хозяином день и как его назвать.
fn named_time(now: i64, minute: u16, day: RemindDay) -> Result<(Schedule, Reminded), HandsError> {
    let offset = |t: i64| crate::commands::tasks::utc_offset_minutes(t);
    let due = on_day(now, minute, day, &offset).map_err(|why| match why {
        NoDay::Unclear => HandsError::Ambiguous(2),
        NoDay::Never => HandsError::NotFound,
    })?;
    let today = local_day(now, &offset);
    let ahead = due.date.number() - today;
    let named = NamedDay {
        date: due.date,
        ahead,
        other_year: Day::from_number(today).is_some_and(|d| d.year != due.date.year),
        every: match day {
            RemindDay::Every(mask) => mask,
            _ => 0,
        },
    };
    let said = Reminded {
        minute,
        tomorrow: ahead == 1,
        named: Some(named),
    };
    Ok((due.schedule, said))
}

/// Ждёт ли дело события или назначенного времени по просьбе «дождись и сделай».
fn is_wait(t: &Task) -> bool {
    let waiting = matches!(
        t.state,
        TaskState::Waiting(WaitFor::Event(_) | WaitFor::Until(_)) | TaskState::Pending
    );
    let power = is_power(t);
    let deed = power || is_deed(t);
    // Последнюю минуту перед выключением дело уже идёт, но снять его ещё можно.
    (waiting || (power && matches!(t.state, TaskState::Running)))
        && match &t.schedule {
            Some(Schedule::AfterBy { .. }) => true,
            Some(Schedule::At(_)) => deed,
            _ => false,
        }
}

/// Название ожидания вместе с тем, ради чего ждём.
fn title_with(title: String, then: Option<&WaitThen>) -> String {
    match then {
        Some(WaitThen::Ask(words)) => format!("{title}, чтобы «{}»", words.as_str()),
        Some(WaitThen::ChatReport(chats)) => {
            format!("{title}, чтобы рассказать о сообщениях: {}", chats.as_str())
        }
        Some(WaitThen::OpenInstalled) => format!("{title}, чтобы открыть программу"),
        Some(WaitThen::Power { restart: false }) => {
            format!("{title}, чтобы выключить компьютер")
        }
        Some(WaitThen::Power { restart: true }) => {
            format!("{title}, чтобы перезагрузить компьютер")
        }
        None => title,
    }
}

/// Просьба хозяина на потом или отчёт о сообщениях.
fn is_deed(t: &Task) -> bool {
    let deed = |line: &str| line.starts_with(DO) || line.starts_with(REPORT);
    t.steps.iter().any(|s| deed(s.line.as_str()))
}

/// Назначенное выключение или перезагрузка.
fn is_power(t: &Task) -> bool {
    t.steps.iter().any(|s| s.line.as_str().starts_with(POWER))
}

/// Об этом ли ожидании просьба «не жди …».
fn is_picked(t: &Task, pick: &WaitPick) -> bool {
    let event = match &t.schedule {
        Some(Schedule::AfterBy { event, .. }) => Event::parse(event),
        _ => None,
    };
    match (pick, event) {
        (WaitPick::Power, _) => is_power(t),
        (WaitPick::PowerNow, _) => is_power(t) && matches!(t.state, TaskState::Running),
        (WaitPick::Last | WaitPick::All, _)
        | (WaitPick::Download, Some(Event::Download { .. }))
        | (WaitPick::Install, Some(Event::Install { .. })) => true,
        (WaitPick::App(a), Some(Event::Closed { app, .. } | Event::Opened { app })) => app == *a,
        _ => false,
    }
}

/// Дело или напоминание, поставленное на время, и когда оно сработает; таймеры не в счёт.
fn planned_at(t: &Task) -> Option<i64> {
    let deed = is_power(t) || is_deed(t);
    if !deed {
        return due_at(t).filter(|_| !is_timer(t));
    }
    match (&t.schedule, &t.state) {
        (Some(Schedule::Daily { .. }), TaskState::Waiting(WaitFor::Until(at)))
        | (Some(Schedule::At(at)), TaskState::Waiting(_) | TaskState::Pending) => Some(*at),
        _ => None,
    }
}

/// Слова дела или напоминания без служебного начала строки.
fn deed_text(t: &Task) -> Cow<'_, str> {
    if is_power(t) {
        return "выключить компьютер".into();
    }
    let report = |s: &alfred_tasks::Step| {
        let chats = s.line.as_str().strip_prefix(REPORT)?.split_once(' ')?.1;
        Some(format!("отчёт о сообщениях: {chats}"))
    };
    if let Some(report) = t.steps.iter().find_map(report) {
        return report.into();
    }
    let deed = |s: &'_ alfred_tasks::Step| s.line.as_str().starts_with(DO);
    let Some(step) = t.steps.iter().find(|s| deed(s)).or(t.steps.first()) else {
        return "".into();
    };
    let line = step.line.as_str();
    if line.starts_with(INSTALL) || line.starts_with(REMOVE) {
        return t.title.as_str().into();
    }
    line.strip_prefix(DO)
        .and_then(|rest| rest.split_once(' '))
        .map_or_else(|| line.strip_prefix("say ").unwrap_or(line), |(_, w)| w)
        .into()
}

/// Название прерванного дела.
pub(crate) fn interrupted_name(t: &Task) -> String {
    format!("«{}»", deed_text(t))
}

/// «каждый день в 8:00 «открой телеграм»», «завтра в 9:00 напомнить «таблетки»».
fn planned_name(t: &Task, at: i64, now: i64) -> Box<str> {
    let when = match &t.schedule {
        Some(Schedule::Daily { weekdays, .. }) => {
            format!("{} ", RemindDay::every_words(weekdays.mask()))
        }
        _ => day_name(at, now),
    };
    let minute = local_minute(at);
    let remind = if due_at(t).is_some() {
        "напомнить "
    } else {
        ""
    };
    format!(
        "{when}в {}:{:02} {remind}«{}»",
        minute / 60,
        minute % 60,
        deed_text(t)
    )
    .into()
}

/// День срока перед часом: пусто, «завтра », «25.12 ».
pub(crate) fn day_name(at: i64, now: i64) -> String {
    let offset = |t: i64| crate::commands::tasks::utc_offset_minutes(t);
    let day = local_day(at, &offset);
    match day - local_day(now, &offset) {
        0 => String::new(),
        1 => "завтра ".to_owned(),
        -1 => "вчера ".to_owned(),
        _ => {
            Day::from_number(day).map_or_else(String::new, |d| format!("{}.{:02} ", d.day, d.month))
        }
    }
}

/// Таймер без текста, а не напоминание.
fn is_timer(t: &Task) -> bool {
    t.steps.len() == 1 && t.steps[0].line.as_str().strip_prefix("say ") == Some(TIMER_TEXT)
}

/// Минута суток по местному времени.
pub(crate) fn local_minute(at: i64) -> i64 {
    let offset = i64::from(crate::commands::tasks::utc_offset_minutes(at));
    (at.div_euclid(60) + offset).rem_euclid(1440)
}

/// Напоминание словами хозяина и когда оно звучит.
fn reminder_name(t: &Task, at: i64, now: i64) -> Box<str> {
    let line = t.steps[0].line.as_str();
    let when = if matches!(t.schedule, Some(Schedule::Daily { .. })) {
        "с повтором, ".to_owned()
    } else {
        day_name(at, now)
    };
    let minute = local_minute(at);
    let text = line.strip_prefix("say ").unwrap_or(line);
    format!("«{text}» {when}в {}:{:02}", minute / 60, minute % 60).into()
}

/// О каком напоминании просьба: слова текста и, если назван, час («на 9 утра», «в 21:30»).
struct About {
    words: String,
    /// Число, принятое за час, и все слова вместе с ним: «подарок на 8 марта» стоит в самом тексте
    /// напоминания, и час тут ни при чём.
    quoted: Option<(String, String)>,
    hour: Option<i64>,
    minute: Option<i64>,
    /// Половина суток названа или ясна из часа: из двух годится одна.
    exact: bool,
}

impl About {
    fn new(about: &str) -> Self {
        const HALF: &[&str] = &["утра", "ночи", "дня", "вечера"];
        const FILLER: &[&str] = &["на", "в", "час", "часа", "часов", "каждый", "ежедневное"];
        let low = about.to_lowercase();
        let parts: Vec<&str> = low
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        // Время это число после «в» или «на», остальное слова: «таблетки 2 штуки».
        let number = |w: &str| {
            let said = alfred_intent::numbers_said(w);
            w.parse::<i64>()
                .ok()
                .or_else(|| said.first()?.parse().ok())
                .filter(|h| (0..24).contains(h))
        };
        let at = parts
            .windows(2)
            .position(|p| matches!(p[0], "в" | "на") && number(p[1]).is_some());
        let mut words = parts.clone();
        words.retain(|w| !FILLER.contains(w));
        let quoted = at.map(|i| (parts[i + 1].to_owned(), words.join(" ")));
        words.clone_from(&parts);
        let (mut hour, mut minute, mut exact) = (None, None, false);
        if let Some(i) = at {
            hour = number(parts[i + 1]);
            minute = parts.get(i + 2).and_then(|m| m.parse::<i64>().ok());
            words.drain(i..i + 2 + usize::from(minute.is_some()));
            if let Some(half) = words.iter().position(|w| HALF.contains(w)) {
                exact = true;
                hour = hour.map(|h| match (words[half], h) {
                    ("утра" | "ночи" | "вечера", 12) => 0,
                    ("дня" | "вечера", 1..12) | ("ночи", 9..12) => h + 12,
                    _ => h,
                });
                words.remove(half);
            }
            // «В 21» и «в 0» двух толкований не имеют.
            exact |= hour.is_some_and(|h| h == 0 || h > 12);
        }
        words.retain(|w| !FILLER.contains(w));
        Self {
            words: words.join(" "),
            quoted,
            hour,
            minute,
            exact,
        }
    }

    fn is(&self, t: &Task, at: i64) -> bool {
        let text = deed_text(t);
        let quoted = self.quoted.as_ref().is_some_and(|(number, words)| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == number)
                && alfred_memory::mentions(&text, words)
        });
        if quoted {
            return true;
        }
        let minute = local_minute(at);
        let hour = self
            .hour
            .is_none_or(|h| minute / 60 == h || !self.exact && minute / 60 % 12 == h % 12);
        hour && self.minute.is_none_or(|m| minute % 60 == m)
            && (self.words.is_empty() || alfred_memory::mentions(&text, &self.words))
    }
}

/// Слова хозяина одной строкой: шаг дела это строка.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Когда сработает напоминание или таймер: задача ждёт момента и состоит из одного «say».
fn due_at(t: &Task) -> Option<i64> {
    let waiting = matches!(t.state, TaskState::Pending | TaskState::Waiting(_));
    let single_say = t.steps.len() == 1 && t.steps[0].line.as_str().starts_with("say ");
    match (waiting && single_say, &t.schedule, &t.state) {
        (true, Some(Schedule::At(at)), _)
        // «Каждый день в 9»: ближайший раз.
        | (true, Some(Schedule::Daily { .. }), TaskState::Waiting(WaitFor::Until(at))) => Some(*at),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tasks::bell::{Bell as _, BellKind, FakeBell};
    use crate::commands::tasks::{Deliver, new_link, start};
    use alfred_tasks::Schedule;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn unavailable_until_the_runner_starts() {
        let hands = TaskAdapter::new(new_link());
        assert_eq!(hands.remind(5, "x").unwrap_err(), HandsError::Unavailable);
        assert_eq!(hands.timer(5).unwrap_err(), HandsError::Unavailable);
    }

    #[test]
    fn remind_and_timer_become_tasks_and_are_spoken_when_due() {
        let dir = std::env::temp_dir().join(format!("alfred-th-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (tx, rx) = channel::<String>();
        let deliver: Deliver = Arc::new(move |t| {
            let _ = tx.send(t.to_owned());
        });
        let link = new_link();
        let hands = TaskAdapter::new(Arc::clone(&link));
        let tasks = start(
            &dir,
            &deliver,
            &link,
            Box::new(|| unreachable!("шагов плана нет")),
        )
        .unwrap();
        let now = SystemWall.now();
        hands.remind(1, "позвонить маме").unwrap();
        hands.timer(3600).unwrap();
        let all = tasks.runner().tasks();
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|t| matches!(
            t.schedule,
            Some(Schedule::At(at)) if (now..=now + 3).contains(&at)
        )));
        assert!(all.iter().any(|t| matches!(
            t.schedule,
            Some(Schedule::At(at)) if (now + 3599..=now + 3602).contains(&at)
        )));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(6)).unwrap(),
            "позвонить маме"
        );
        // Исполнитель закрыт: руки честно говорят «недоступно», а не висят.
        drop(tasks);
        assert_eq!(hands.timer(5).unwrap_err(), HandsError::Unavailable);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// «Выключи будильник», пока он звенит, гасит его, а завтрашний остаётся. В тишине та же просьба
    /// снимает завтрашний.
    #[test]
    fn a_ringing_alarm_is_hushed_and_the_next_one_stays() {
        let dir = std::env::temp_dir().join(format!("alfred-bell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let deliver: Deliver = Arc::new(|_| {});
        let (link, bell) = (new_link(), FakeBell::default());
        link.ringing(bell.clone());
        let hands = TaskAdapter::new(Arc::clone(&link));
        let steps = Box::new(|| unreachable!("шагов плана нет"));
        let tasks = start(&dir, &deliver, &link, steps).unwrap();
        let daily = RemindDay::Every(RemindDay::ALL);
        hands.remind_at(420, false, daily, "Пора вставать").unwrap();
        hands.timer(3600).unwrap();
        let left = || hands.timers(TimersOp::List).unwrap().count;
        let rings = || bell.ring(BellKind::Alarm, "Пора вставать");
        for about in ["", "будильник"] {
            rings();
            let off = hands.cancel_reminder(about).unwrap();
            assert!(matches!(off, ReminderOff::Gone(_)) && link.hush().is_none());
            assert_eq!(left(), 2, "{about}");
        }
        for op in [TimersOp::CancelNext, TimersOp::CancelTimers] {
            rings();
            assert_eq!(hands.timers(op).unwrap().count, 1);
            assert!(link.hush().is_none() && left() == 2, "{op:?}");
        }
        // Просьба о другом звонок не трогает, а просьба обо всём снимает и его, и остальное.
        rings();
        assert!(matches!(
            hands.cancel_reminder("врача").unwrap(),
            ReminderOff::Absent(_)
        ));
        assert_eq!(hands.timers(TimersOp::CancelAll).unwrap().count, 3);
        assert!(link.hush().is_none() && left() == 0);
        drop(tasks);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// «Каждый день в 9» видно в списке и снимается вместе с остальными.
    #[test]
    fn a_daily_reminder_is_listed_and_cancelled() {
        let dir = std::env::temp_dir().join(format!("alfred-td-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let deliver: Deliver = Arc::new(|_| {});
        let link = new_link();
        let hands = TaskAdapter::new(Arc::clone(&link));
        let steps = Box::new(|| unreachable!("шагов плана нет"));
        let tasks = start(&dir, &deliver, &link, steps).unwrap();
        let daily = RemindDay::Every(RemindDay::ALL);
        let (said, _) = hands.remind_at(540, false, daily, "таблетки").unwrap();
        let named = said.named.unwrap();
        assert!((0..=1).contains(&named.ahead) && named.every == RemindDay::ALL);
        let left = hands.timers(TimersOp::List).unwrap();
        assert!(left.count == 1 && left.next_in_secs.is_some_and(|s| s <= 86_400));
        // «Отмени таймер» повтор не трогает, а говорит о нём; снимается он по словам или часу.
        let none = hands.timers(TimersOp::CancelNext).unwrap();
        assert_eq!((none.count, none.reminders), (0, 1));
        hands.remind_at(1260, false, daily, "таблетки").unwrap();
        let off = |about: &str| hands.cancel_reminder(about).unwrap();
        assert!(matches!(off("врача"), ReminderOff::Absent(all) if all.len() == 2));
        for either in ["таблетки", "таблетки в 9"] {
            assert!(matches!(off(either), ReminderOff::Which(all) if all.len() == 2));
        }
        for other in ["на 22", "на 12 ночи"] {
            assert!(matches!(off(other), ReminderOff::Absent(_)), "{other}");
        }
        let evening = "«таблетки» с повтором, в 21:00".into();
        assert_eq!(off("таблетку в 21"), ReminderOff::Gone(evening));
        // Осталось утреннее: ни «в 21», ни полночь к нему не относятся.
        for other in ["в 21", "на девять вечера", "на 12 ночи"] {
            assert!(matches!(off(other), ReminderOff::Absent(_)), "{other}");
        }
        // Число стоит в самом тексте напоминания: это не час.
        hands
            .remind_at(600, false, daily, "купить подарок на 8 марта")
            .unwrap();
        assert!(matches!(off("подарок на 9 мая"), ReminderOff::Absent(_)));
        assert!(matches!(off("подарок на 8 марта"), ReminderOff::Gone(_)));
        hands.take_undo().unwrap()().unwrap();
        assert!(matches!(off("подарок"), ReminderOff::Gone(_)));
        hands.take_undo();
        // «Верни как было»: вечернее снова стоит на своём часу и снимается теми же словами.
        hands.remind_at(1260, false, daily, "таблетки").unwrap();
        assert!(matches!(off("таблетку в 21"), ReminderOff::Gone(_)));
        hands.take_undo().unwrap()().unwrap();
        assert!(hands.take_undo().is_none());
        assert!(matches!(off("в 21"), ReminderOff::Gone(_)));
        assert_eq!(hands.timers(TimersOp::CancelAll).unwrap().count, 1);
        assert_eq!(hands.timers(TimersOp::List).unwrap().count, 0);
        drop(tasks);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
