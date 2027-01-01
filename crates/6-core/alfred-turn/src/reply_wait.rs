//! Ответы на поручения с ожиданием: что ждём, что сняли.

use alfred_domain::{
    ActionOutcome, FailReason, RemindDay, WaitOp, WaitPick, WaitPlan, WaitThen, WaitUntil,
};
use alfred_exec::{Detail, Reminded, ReminderOff, WaitNote, WaitReport};

use crate::reply::quoted;
use crate::reply_world::{common, day_words, month_name, span};

/// Отчёт просят, а откуда, не сказали. Выбирать за хозяина нельзя.
const WHICH_CHATS: &str = "Отчёт пока не поставил: какие мессенджеры читать? Скажите целиком, \
например «каждое утро в 8 расскажи, что мне написали в телеграме». Беру программы, которые \
установлены на компьютере.";
/// Говорится один раз, когда хозяин ставит отчёт.
const CHATS_LEAVE: &str = " Текст чатов для этого уйдёт мозгу по подписке. Окна мессенджеров держите \
                           открытыми, а если вы заняты, отчёт подождёт.";

/// Ответ на просьбу об ожиданиях.
pub(crate) fn text(outcome: &ActionOutcome, op: &WaitOp, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "записалось ли ожидание") {
        return t;
    }
    if let WaitOp::Start(WaitPlan {
        then: Some(WaitThen::ChatReport(chats)),
        ..
    }) = op
        && chats.is_empty()
    {
        return WHICH_CHATS.to_owned();
    }
    match op {
        WaitOp::Cancel(WaitPick::Reminder(_)) => return reminder_off(detail),
        WaitOp::Cancel(WaitPick::Planned { .. }) => return planned_off(detail),
        _ => {}
    }
    let ActionOutcome::Done { .. } = outcome else {
        return match (op, outcome) {
            (WaitOp::Start(_), ActionOutcome::Failed(FailReason::LaunchFailed { detail })) => {
                format!("Не получится этого дождаться: {detail}.")
            }
            (WaitOp::Start(_), ActionOutcome::Ambiguous { .. }) => {
                "Подходят два дня. Скажите, какое это число.".to_owned()
            }
            (WaitOp::Start(_), ActionOutcome::Failed(FailReason::NotFound)) => {
                "Такого дня уже не будет, назовите другой.".to_owned()
            }
            (WaitOp::Start(_), _) => "Не удалось поставить ожидание.".to_owned(),
            _ => "Не удалось посмотреть, чего я жду.".to_owned(),
        };
    };
    let titles: &[Box<str>] = match detail {
        Some(Detail::Waiting(WaitReport::Titles(t) | WaitReport::Listed { titles: t, .. })) => t,
        _ => &[],
    };
    match op {
        WaitOp::Start(plan) => started(plan, detail),
        WaitOp::List if titles.is_empty() => "Ничего не жду.".to_owned(),
        WaitOp::List => format!("Жду, когда {}.", titles.join("; когда ")),
        WaitOp::Agenda if titles.is_empty() => "По расписанию ничего не стоит.".to_owned(),
        WaitOp::Agenda => format!("По расписанию: {}.", named(titles)),
        WaitOp::Cancel(_) if titles.is_empty() => "Такого я и не ждал.".to_owned(),
        WaitOp::Cancel(_) => format!("Больше не жду, когда {}.", titles.join("; когда ")),
    }
}

/// Сколько напоминаний называем вслух.
const NAMED: usize = 5;

fn named(all: &[Box<str>]) -> String {
    let shown = all[..all.len().min(NAMED)].join("; ");
    match all.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown}; и ещё {more}"),
    }
}

/// Что стало с делом из расписания.
fn planned_off(detail: Option<&Detail>) -> String {
    match detail {
        Some(Detail::Waiting(WaitReport::Reminder(off))) => match off {
            ReminderOff::Gone(what) => format!("Снял с расписания: {what}."),
            ReminderOff::Which(all) => format!(
                "Что из этого снять? Подходят: {}. Назовите дело или время.",
                named(all)
            ),
            ReminderOff::Absent(all) if all.is_empty() => {
                "По расписанию ничего не стоит.".to_owned()
            }
            ReminderOff::Absent(all) => {
                format!("Такого в расписании нет. Стоят: {}.", named(all))
            }
        },
        _ => "Не удалось снять с расписания, дело ещё сработает.".to_owned(),
    }
}

/// Что стало с напоминанием. Снятое названо, спорное перечислено.
fn reminder_off(detail: Option<&Detail>) -> String {
    match detail {
        Some(Detail::Waiting(WaitReport::Reminder(off))) => match off {
            ReminderOff::Gone(what) => format!("Отменил напоминание {what}."),
            ReminderOff::Which(all) => format!(
                "Каких напоминаний больше не нужно? Подходят: {}. Назовите, о чём оно или на \
                 какое время.",
                named(all)
            ),
            ReminderOff::Absent(all) if all.is_empty() => "Напоминаний нет.".to_owned(),
            ReminderOff::Absent(all) => {
                format!("Такого напоминания нет. Стоят: {}.", named(all))
            }
        },
        _ => "Не удалось отменить напоминание, оно ещё сработает.".to_owned(),
    }
}

/// Вопрос перед постановкой. Спрашивают назначенное выключение, чужой адрес и обещание, о котором мог
/// попросить прочитанный текст.
pub(crate) fn ask(op: &WaitOp) -> String {
    if let Some(site) = crate::provenance::later_site(op) {
        return format!(
            "Открыть в срок сайт {}? В адрес вписано то, чего вы не говорили: сайт это увидит. Скажите «да».",
            alfred_intent::bare_host(site)
        );
    }
    let WaitPlan { until, say, then } = match op {
        WaitOp::Start(plan) => plan,
        WaitOp::Cancel(WaitPick::Reminder(about)) => {
            return format!(
                "Отменить напоминание {}? Скажите «да».",
                quoted(about.as_str())
            );
        }
        _ => return String::new(),
    };
    let what = match then {
        Some(WaitThen::Power { restart: true }) => "Перезагрузить компьютер".to_owned(),
        Some(WaitThen::Power { restart: false }) => "Выключить компьютер".to_owned(),
        Some(WaitThen::Ask(deed)) => format!("Сделать {}", quoted(deed.as_str())),
        Some(_) => return String::new(),
        None => "Сказать".to_owned(),
    };
    let when = match until {
        WaitUntil::After { secs } => format!(" через {}", span(*secs)),
        WaitUntil::At {
            minute, tomorrow, ..
        } => {
            let day = if *tomorrow { " завтра" } else { "" };
            format!("{day} в {}:{:02}", minute / 60, minute % 60)
        }
        WaitUntil::Day { minute, day } => {
            format!("{} в {}:{:02}", said_day(*day), minute / 60, minute % 60)
        }
        until => format!(", когда {}", until.title()),
    };
    let words = say
        .as_ref()
        .filter(|say| then.is_none() && !say.is_empty())
        .map_or_default(|say| format!(": {}", quoted(say.as_str())));
    format!("{what}{when}{words}? Скажите «да».")
}

/// День, каким его назвал хозяин: в вопросе, до того как он посчитан.
pub(crate) fn said_day(day: RemindDay) -> String {
    const DAYS: [&str; 7] = [
        "в понедельник",
        "во вторник",
        "в среду",
        "в четверг",
        "в пятницу",
        "в субботу",
        "в воскресенье",
    ];
    match day {
        RemindDay::Nearest => String::new(),
        RemindDay::Tomorrow => " завтра".to_owned(),
        RemindDay::InDays(n) => {
            let days = crate::reply_world::plural(n.into(), "день", "дня", "дней");
            format!(" через {n} {days}")
        }
        RemindDay::InMonths(n) => {
            let (n, [one, few, many]) = if n % 12 == 0 {
                (n / 12, ["год", "года", "лет"])
            } else {
                (n, ["месяц", "месяца", "месяцев"])
            };
            let unit = crate::reply_world::plural(n.into(), one, few, many);
            format!(" через {n} {unit}")
        }
        RemindDay::Weekday(d, _) => format!(" {}", DAYS[usize::from(d % 7)]),
        RemindDay::Date { day, month, .. } => month.map_or_else(
            || format!(" {day}-го числа"),
            |m| format!(" {day} {}", month_name(m)),
        ),
        RemindDay::Every(mask) => format!(" {}", RemindDay::every_words(mask)),
    }
}

fn started(plan: &WaitPlan, detail: Option<&Detail>) -> String {
    let what = match (&plan.say, &plan.then) {
        (_, None) => "Скажу".to_owned(),
        (say, Some(then)) => {
            let act = match then {
                WaitThen::Ask(words) => format!("Сделаю «{}»", words.as_str()),
                WaitThen::ChatReport(chats) => {
                    format!("Расскажу, что вам написали в {}", chats.as_str())
                }
                WaitThen::OpenInstalled => "Открою программу".to_owned(),
                WaitThen::Power { restart: false } => "Выключу компьютер".to_owned(),
                WaitThen::Power { restart: true } => "Перезагружу компьютер".to_owned(),
            };
            if say.is_some() {
                format!("{act} и скажу")
            } else {
                act
            }
        }
    };
    let note = match detail {
        Some(Detail::Waiting(WaitReport::Noted(n))) => Some(*n),
        _ => None,
    };
    let warn = match &plan.then {
        Some(WaitThen::Power { .. }) => " Перед этим предупрежу, отменит «не выключай».",
        Some(WaitThen::ChatReport(_)) => CHATS_LEAVE,
        _ => "",
    };
    // «Каждый день в 8:00»: повтор, первый раз и что будет, если Альфреда в это время нет.
    if let Some(WaitNote::At(Reminded {
        minute,
        named: Some(on),
        ..
    })) = note
    {
        let day = day_words(on);
        let at = format!("в {}:{:02}", minute / 60, minute % 60);
        if on.every == 0 {
            return format!("{what} {day}, {at}.{warn}");
        }
        let every = RemindDay::every_words(on.every);
        if let Some(WaitThen::ChatReport(_)) = &plan.then {
            return format!("{what}, {every} {at}. Первый раз {day}.{warn}");
        }
        let deed = match &plan.then {
            Some(WaitThen::Ask(words)) => format!(" «{}»", words.as_str()),
            _ => String::new(),
        };
        return format!(
            "Поставил{deed} {every} {at}. Первый раз {day}. Если меня в это время не будет, \
             скажу, что пропустил."
        );
    }
    let when = match (&plan.until, note) {
        (WaitUntil::After { secs }, _) => return format!("{what} через {}.{warn}", span(*secs)),
        (WaitUntil::At { .. }, Some(WaitNote::At(r))) => {
            let day = if r.tomorrow { "завтра " } else { "" };
            return format!(
                "{what} {day}в {}:{:02}.{warn}",
                r.minute / 60,
                r.minute % 60
            );
        }
        (until, _) => until.title(),
    };
    let now = match note {
        Some(WaitNote::NothingDownloading) => " Сейчас ничего не качается, жду новую загрузку.",
        Some(WaitNote::NotOpen) => " Сейчас она не открыта: жду, пока откроется и закроется.",
        _ => "",
    };
    format!("{what}, когда {when}.{now}{warn} Жду не дольше суток.")
}

#[cfg(test)]
mod tests {
    use alfred_domain::Target;

    use super::*;

    /// Хозяин один раз слышит, куда уйдёт текст чатов, а без имён программ отчёт не ставится.
    #[test]
    fn a_chat_report_says_where_the_text_goes() {
        let plan = |chats: &str| WaitPlan {
            until: WaitUntil::Day {
                minute: 480,
                day: RemindDay::Every(RemindDay::ALL),
            },
            say: None,
            then: Some(WaitThen::ChatReport(Target::new(chats))),
        };
        let note = Detail::Waiting(WaitReport::Noted(WaitNote::At(Reminded {
            minute: 480,
            tomorrow: true,
            named: Some(alfred_exec::NamedDay {
                date: alfred_domain::Day {
                    year: 2026,
                    month: 12,
                    day: 25,
                },
                ahead: 1,
                other_year: false,
                every: RemindDay::ALL,
            }),
        })));
        assert_eq!(
            started(&plan("Телеграм"), Some(&note)),
            format!(
                "Расскажу, что вам написали в Телеграм, каждый день в 8:00. Первый раз \
                 завтра, 25 декабря.{CHATS_LEAVE}"
            )
        );
        let failed = ActionOutcome::Failed(FailReason::NotFound);
        assert_eq!(text(&failed, &WaitOp::Start(plan("")), None), WHICH_CHATS);
    }
}
