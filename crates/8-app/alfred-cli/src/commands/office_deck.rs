//! Сверка презентации: мозг видит «было» и «стало», и «сделал» говорится только после его «ok».
//! Не принял — присланные исправления выполняются под то же «верни как было», до двух кругов.

use alfred_office::{App, Options};
use alfred_windows::OfficeJob;

/// Чем кончилась сверка.
pub(super) enum Settled {
    Done,
    /// Чего не хватает, словами для хозяина.
    Left(String),
    Stopped,
}

const ROUNDS: usize = 2;
const UNCHECKED: &str = "проверить, что вышло, не удалось";

/// `deed`: сколько шло само дело.
pub(super) fn settle(
    (topic, part): (&str, &str),
    before: Option<&str>,
    deed: std::time::Duration,
    cancel: &dyn Fn() -> bool,
) -> Settled {
    let system = alfred_plan::deck_check_system();
    for round in 0..=ROUNDS {
        // Карта той презентации, где шла работа, а не той, что сейчас впереди.
        let Some(after) = alfred_windows::office_deck_map(true) else {
            return Settled::Left(UNCHECKED.to_owned());
        };
        let mut user = alfred_plan::deck_check_user(topic, before, &after.text);
        user.push_str(part);
        // Новая презентация: что из названного в просьбе код сам не нашёл на слайдах.
        if round == 0
            && before.is_none()
            && let Some(gaps) = alfred_windows::review_office(topic)
            && !gaps.is_empty()
        {
            use std::fmt::Write as _;
            let _ = write!(
                user,
                "\nNot found on the slides by code: {}",
                gaps.join("; ")
            );
        }
        let reply = crate::commands::draw::ask_look(&system, &user, deed, cancel, &mut |_| {});
        if cancel() {
            return Settled::Stopped;
        }
        let Some(verdict) = reply.as_deref().and_then(alfred_office::parse_verdict) else {
            return Settled::Left(UNCHECKED.to_owned());
        };
        if verdict.ok {
            return Settled::Done;
        }
        let why = if verdict.why.is_empty() {
            "проверка не приняла результат".to_owned()
        } else {
            format!("проверка нашла: {}", verdict.why)
        };
        if round == ROUNDS || verdict.ops.is_empty() {
            return Settled::Left(why);
        }
        let options = Options {
            resume: true,
            deck: Some(after.pin),
            may_delete: alfred_office::wants_delete(topic),
            ..Options::default()
        };
        let Ok(job) = OfficeJob::start(App::PowerPoint, options) else {
            return Settled::Left(why);
        };
        job.push(verdict.ops);
        match job.finish(cancel) {
            Ok(report) if report.stopped => return Settled::Stopped,
            Ok(report) if report.done > 0 => {}
            _ => return Settled::Left(why),
        }
    }
    Settled::Left(UNCHECKED.to_owned())
}
