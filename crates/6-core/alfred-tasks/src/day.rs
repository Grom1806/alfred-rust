//! Какой это день на календаре: «в пятницу», «25-го», «по средам».

use alfred_domain::{Day, RemindDay, WhichWeek};

use crate::schedule::{Schedule, Weekdays, local_moment};

/// Когда сработает напоминание на названный день.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayDue {
    /// Расписание дела.
    pub schedule: Schedule,
    /// Первый раз: секунды Unix.
    pub at: i64,
    /// Первый раз: местный день.
    pub date: Day,
}

/// Почему день не выбрать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoDay {
    /// Подходят два дня: решает хозяин.
    Unclear,
    /// Такого дня нет или он прошёл.
    Never,
}

/// Местный день на момент `at`.
pub fn local_day(at: i64, offset: &dyn Fn(i64) -> i32) -> i64 {
    at.saturating_add(i64::from(offset(at)) * 60)
        .div_euclid(86_400)
}

/// Назначить `minute` (минута суток) на названный день. `Nearest` сюда не приходит: ближайшее
/// время считает [`crate::next_local_time`].
///
/// # Errors
/// [`NoDay`], если день не один или его не будет.
pub fn on_day(
    now: i64,
    minute: u16,
    day: RemindDay,
    offset: &dyn Fn(i64) -> i32,
) -> Result<DayDue, NoDay> {
    let today = local_day(now, offset);
    let moment = |n: i64| local_moment(n, i64::from(minute), offset);
    let ahead = |n: i64| moment(n) > now;
    let once = |n: i64| {
        let date = Day::from_number(n).ok_or(NoDay::Never)?;
        let at = moment(n);
        let due = DayDue {
            schedule: Schedule::At(at),
            at,
            date,
        };
        (at > now).then_some(due).ok_or(NoDay::Never)
    };
    match day {
        RemindDay::Nearest => once(if ahead(today) { today } else { today + 1 }),
        RemindDay::Tomorrow => once(today + 1),
        RemindDay::InDays(n) => once(today + i64::from(n)),
        RemindDay::InMonths(n) => {
            let day = Day::from_number(today).and_then(|d| d.after_months(n));
            once(day.ok_or(NoDay::Never)?.number())
        }
        RemindDay::Weekday(wanted, which) => {
            let current = i64::from(Day::from_number(today).ok_or(NoDay::Never)?.weekday());
            let wanted = i64::from(wanted);
            let near = (wanted - current).rem_euclid(7);
            let after = match (which, near) {
                // «В среду» в среду утром: сегодня или через неделю?
                (WhichWeek::Plain, 0) if ahead(today) => return Err(NoDay::Unclear),
                (WhichWeek::This, 0) if ahead(today) => 0,
                (_, 0) => 7,
                (WhichWeek::Next, near) if near != 7 - current + wanted => {
                    return Err(NoDay::Unclear);
                }
                (_, near) => near,
            };
            once(today + after)
        }
        RemindDay::Date { day, month, year } => {
            let now_is = Day::from_number(today).ok_or(NoDay::Never)?;
            // До 29 февраля бывает восемь лет.
            let years = year.map_or(now_is.year..=now_is.year.saturating_add(8), |y| y..=y);
            let months = month.map_or(1..=12, |m| m..=m);
            years
                .flat_map(|year| months.clone().map(move |month| Day { year, month, day }))
                .filter(|d| d.exists())
                .map(Day::number)
                .find(|n| ahead(*n))
                .map_or(Err(NoDay::Never), once)
        }
        RemindDay::Every(mask) => {
            let schedule = Schedule::daily(minute / 60, minute % 60, Weekdays::from_mask(mask));
            let at = schedule
                .next_fire(now.saturating_add(1), offset)
                .ok_or(NoDay::Never)?;
            let date = Day::from_number(local_day(at, offset)).ok_or(NoDay::Never)?;
            Ok(DayDue { schedule, at, date })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_day_is_one_day_or_a_question() {
        // Среда, 23.12.2026, 10:00 по Берлину; с последнего воскресенья марта там UTC+2.
        let now = 1_798_016_400;
        let berlin = |t: i64| if t >= 1_806_195_600 { 120 } else { 60 };
        let on = |minute, day| {
            on_day(now, minute, day, &berlin).map(|d| {
                assert_eq!(local_day(d.at, &berlin), d.date.number());
                (d.date.year, d.date.month, d.date.day)
            })
        };
        let week = |day, which| on(900, RemindDay::Weekday(day, which));
        let date = |day, month, year| on(900, RemindDay::Date { day, month, year });
        assert_eq!(week(4, WhichWeek::Plain), Ok((2026, 12, 25)));
        assert_eq!(week(0, WhichWeek::Next), Ok((2026, 12, 28)));
        assert_eq!(week(4, WhichWeek::Next), Err(NoDay::Unclear));
        assert_eq!(week(2, WhichWeek::Plain), Err(NoDay::Unclear));
        assert_eq!(week(2, WhichWeek::This), Ok((2026, 12, 23)));
        // Сегодняшние девять уже прошли.
        let passed = on(540, RemindDay::Weekday(2, WhichWeek::Plain));
        assert_eq!(passed, Ok((2026, 12, 30)));
        assert_eq!(on(900, RemindDay::InDays(2)), Ok((2026, 12, 25)));
        assert_eq!(on(720, RemindDay::InMonths(1)), Ok((2027, 1, 23)));
        assert_eq!(on(720, RemindDay::InMonths(12)), Ok((2027, 12, 23)));
        let last = Day {
            year: 2027,
            month: 1,
            day: 31,
        };
        let short = Day {
            month: 2,
            day: 28,
            ..last
        };
        assert_eq!(last.after_months(1), Some(short));
        assert_eq!(date(5, Some(1), None), Ok((2027, 1, 5)));
        assert_eq!(date(22, None, None), Ok((2027, 1, 22)));
        assert_eq!(date(29, Some(2), None), Ok((2028, 2, 29)));
        assert_eq!(date(31, Some(4), None), Err(NoDay::Never));
        assert_eq!(date(1, Some(1), Some(2026)), Err(NoDay::Never));
        assert_eq!(on(540, RemindDay::Every(0b101)), Ok((2026, 12, 28)));
        // После перевода часов девять утра остаются девятью утра.
        let summer = RemindDay::Date {
            day: 1,
            month: Some(4),
            year: None,
        };
        let at = on_day(now, 540, summer, &berlin).unwrap().at;
        assert_eq!((at + 7200).rem_euclid(86_400), 9 * 3600);
    }
}
