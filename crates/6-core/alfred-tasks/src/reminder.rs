//! Напоминания, таймеры и будильники: обычные задачи из одного шага `say <текст>`.

use std::time::Duration;

use crate::schedule::{Schedule, Weekdays};
use crate::task::NewTask;

/// Строка плана без переводов строки: иначе текст хозяина развалил бы план.
fn say_line(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("say {}", flat.trim())
}

fn say_task(text: &str, schedule: Schedule) -> NewTask {
    // Повторное «say» безвредно, поэтому шаг идемпотентен.
    NewTask::new(text, Some(schedule))
        .step(&say_line(text), true)
        .visible()
}

/// Напомнить в момент `at`.
pub fn reminder(at: i64, text: &str) -> NewTask {
    say_task(text, Schedule::At(at))
}

/// Ближайший момент (секунды Unix) после `now`, когда местные часы покажут `minute` (минута
/// суток 0..1440). Время уже прошло сегодня - значит завтра; `tomorrow` пропускает и сегодняшнее
/// время, даже если оно ещё впереди. `offset` - местное смещение в минутах на момент UTC.
pub fn next_local_time(
    now: i64,
    minute: u16,
    tomorrow: bool,
    offset: &dyn Fn(i64) -> i32,
) -> Option<i64> {
    let (hh, mm) = (minute / 60, minute % 60);
    let from = if tomorrow {
        let local = now.saturating_add(i64::from(offset(now)) * 60);
        let midnight = local
            .div_euclid(86_400)
            .saturating_add(1)
            .saturating_mul(86_400);
        // Смещение берётся на самой полуночи: у границы летнего времени оно другое.
        let guess = midnight - i64::from(offset(now)) * 60;
        midnight - i64::from(offset(guess)) * 60
    } else {
        now.saturating_add(1)
    };
    Schedule::daily(hh, mm, Weekdays::ALL).next_fire(from, offset)
}

/// Таймер: сказать `text` через `after` от `now`.
pub fn timer(now: i64, after: Duration, text: &str) -> NewTask {
    let secs = i64::try_from(after.as_secs()).unwrap_or(i64::MAX);
    say_task(text, Schedule::At(now.saturating_add(secs)))
}

/// Напоминание по готовому расписанию: разовое или с повтором.
pub fn scheduled(schedule: Schedule, text: &str) -> NewTask {
    say_task(text, schedule)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_is_single_say_step() {
        let t = reminder(100, "позвонить\nв банк");
        assert_eq!(t.steps.len(), 1);
        assert_eq!(t.steps[0].line.as_str(), "say позвонить в банк");
        assert_eq!(t.schedule, Some(Schedule::At(100)));
    }

    #[test]
    fn local_time_rolls_to_tomorrow_when_passed() {
        let msk = |_: i64| 180; // UTC+3
        let day = 20_000 * 86_400; // полночь UTC некоторого дня
        let at = |h: i64, m: i64| day + (h * 60 + m) * 60 - 3 * 3600; // местное время этого дня
        let now = at(14, 0);
        // 15:00 ещё впереди - сегодня; 13:00 прошло - завтра; «завтра в 15:00» - завтра.
        assert_eq!(next_local_time(now, 15 * 60, false, &msk), Some(at(15, 0)));
        assert_eq!(
            next_local_time(now, 13 * 60, false, &msk),
            Some(at(13, 0) + 86_400)
        );
        assert_eq!(
            next_local_time(now, 15 * 60, true, &msk),
            Some(at(15, 0) + 86_400)
        );
        // Ровно сейчас - уже прошло: сегодня не повторяем.
        assert_eq!(
            next_local_time(now, 14 * 60, false, &msk),
            Some(at(14, 0) + 86_400)
        );
        // Ночью «завтра в 9» - это следующие сутки по местному календарю, а не по UTC.
        let night = at(0, 30);
        assert_eq!(
            next_local_time(night, 9 * 60, true, &msk),
            Some(at(9, 0) + 86_400)
        );
    }

    #[test]
    fn timer_adds_duration() {
        let t = timer(1000, Duration::from_secs(90), "чай");
        assert_eq!(t.schedule, Some(Schedule::At(1090)));
    }
}
