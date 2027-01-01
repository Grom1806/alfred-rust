//! Часы поиска: местные сутки, месяцы и проверка фильтра времени.

use super::{DAY_MS, TimeFilter};
use crate::index::millis;
use std::time::SystemTime;

/// Часы: «сейчас» и смещение местного времени от UTC. Передаются явно, чтобы тесты были точными.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// Сейчас.
    pub now: SystemTime,
    /// Секунды к востоку от UTC.
    pub utc_offset_secs: i64,
}

/// Смещение местного времени от UTC в секундах на момент `at` (секунды Unix). Не узнали - 0.
#[must_use]
pub fn utc_offset_at(at: i64) -> i64 {
    #[cfg(windows)]
    return crate::sys::utc_offset_at(at).unwrap_or(0);
    #[cfg(not(windows))]
    {
        let _ = at;
        0
    }
}

impl Clock {
    /// Системные часы. Смещение пояса берётся у Windows, в других системах считается нулём.
    #[must_use]
    pub fn system() -> Self {
        let now = SystemTime::now();
        Self {
            now,
            utc_offset_secs: utc_offset_at(i64::try_from(millis(now) / 1000).unwrap_or(0)),
        }
    }

    /// Границы самого недавнего месяца `m` (1..=12), который уже начался, в миллисекундах эпохи.
    fn month_range_ms(self, m: u8) -> (u64, u64) {
        let m = i64::from(m.clamp(1, 12));
        let local_days = (i64::try_from(millis(self.now)).unwrap_or(0) / 1000
            + self.utc_offset_secs)
            .div_euclid(86_400);
        let (cy, cm) = year_month_of_days(local_days);
        let y = if m <= cm { cy } else { cy - 1 };
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        (
            self.local_day_ms(days_from_civil(y, m, 1)),
            self.local_day_ms(days_from_civil(ny, nm, 1)),
        )
    }

    /// Начало местного дня с таким номером от 1970-01-01, в миллисекундах эпохи.
    fn local_day_ms(self, day: i64) -> u64 {
        u64::try_from((day * 86_400 - self.utc_offset_secs) * 1000).unwrap_or(0)
    }

    fn day_start_ms(self) -> u64 {
        let now = i128::from(millis(self.now));
        let off = i128::from(self.utc_offset_secs) * 1000;
        let day = i128::from(DAY_MS);
        let local = now + off;
        let start = local - local.rem_euclid(day) - off;
        u64::try_from(start.max(0)).unwrap_or(0)
    }
}

pub(crate) fn time_ok(f: TimeFilter, mtime: u64, clock: Clock) -> bool {
    let now = millis(clock.now);
    match f {
        TimeFilter::Any | TimeFilter::Latest => true,
        TimeFilter::Today => mtime >= clock.day_start_ms() && mtime <= now.saturating_add(DAY_MS),
        TimeFilter::Yesterday => {
            let today = clock.day_start_ms();
            mtime >= today.saturating_sub(DAY_MS) && mtime < today
        }
        TimeFilter::LastDays(n) => mtime >= now.saturating_sub(u64::from(n) * DAY_MS),
        TimeFilter::DayBeforeYesterday => {
            let today = clock.day_start_ms();
            mtime >= today.saturating_sub(2 * DAY_MS) && mtime < today.saturating_sub(DAY_MS)
        }
        TimeFilter::LastWeek => {
            mtime >= now.saturating_sub(14 * DAY_MS) && mtime < now.saturating_sub(7 * DAY_MS)
        }
        TimeFilter::Days(from, to) => {
            mtime >= clock.local_day_ms(from) && mtime < clock.local_day_ms(to + 1)
        }
        TimeFilter::Month(m) => {
            let (from, to) = clock.month_range_ms(m);
            mtime >= from && mtime < to
        }
    }
}

/// Дни от 1970-01-01 до гражданской даты (алгоритм Говарда Хиннанта, григорианский календарь).
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Год и месяц по дням от 1970-01-01.
fn year_month_of_days(z: i64) -> (i64, i64) {
    let (y, m, _) = civil_from_days(z);
    (y, m)
}

/// Гражданская дата по дням от 1970-01-01.
pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, doy - (153 * mp + 2) / 5 + 1)
}
