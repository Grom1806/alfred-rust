//! Часы через типаж: настоящие в работе, виртуальные в тестах.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Монотонные часы с ожиданием. Время считается от своего начала отсчёта.
pub trait Clock: Send + Sync {
    /// Сколько прошло с начала отсчёта.
    fn now(&self) -> Duration;
    /// Подождать `d`.
    fn sleep(&self, d: Duration);
}

/// Настоящие часы на `Instant`.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Начало отсчёта — сейчас.
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Виртуальные часы: `sleep` мгновенно сдвигает время, поэтому тесты не ждут.
#[derive(Debug, Default)]
pub struct ManualClock {
    nanos: AtomicU64,
}

impl ManualClock {
    /// Часы на нуле.
    pub fn new() -> Self {
        Self::default()
    }

    /// Сдвинуть время вперёд (насыщением, без переполнения).
    pub fn advance(&self, d: Duration) {
        let step = u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        // Результат не нужен: try_update с насыщением не может вернуть Err.
        let _ = self
            .nanos
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                Some(n.saturating_add(step))
            });
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::Relaxed))
    }

    fn sleep(&self, d: Duration) {
        self.advance(d);
    }
}

/// День недели по номеру дня с начала 1970 года.
#[must_use]
pub fn weekday_name(number: i64) -> &'static str {
    const DAYS: [&str; 7] = [
        "четверг",
        "пятница",
        "суббота",
        "воскресенье",
        "понедельник",
        "вторник",
        "среда",
    ];
    usize::try_from(number.rem_euclid(7)).map_or("", |d| DAYS[d])
}

/// Местный день и минута: «23.12.2026» и «10:05».
fn local_parts(unix: i64, offset_min: i32) -> (i64, String, String) {
    let local = unix + i64::from(offset_min) * 60;
    let (days, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let date = alfred_domain::Day::from_number(days);
    let (day, month, year) = date.map_or((0, 0, 0), |d| (d.day, d.month, d.year));
    (
        days,
        format!("{day:02}.{month:02}.{year}"),
        format!("{:02}:{:02}", secs / 3600, secs / 60 % 60),
    )
}

/// «23.12.2026 10:05»: когда изменён файл.
#[must_use]
pub fn local_stamp(unix: i64, offset_min: i32) -> String {
    let (_, date, time) = local_parts(unix, offset_min);
    format!("{date} {time}")
}

/// «среда, 23.12.2026, 10:05, UTC+01:00» из секунд Unix и местного смещения в минутах.
#[must_use]
pub fn local_line(unix: i64, offset_min: i32) -> String {
    let (days, date, time) = local_parts(unix, offset_min);
    let name = weekday_name(days);
    let (sign, off) = (if offset_min < 0 { '-' } else { '+' }, offset_min.abs());
    let (hours, minutes) = (off / 60, off % 60);
    format!("{name}, {date}, {time}, UTC{sign}{hours:02}:{minutes:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_sleep_advances_instantly() {
        let c = ManualClock::new();
        c.sleep(Duration::from_secs(5));
        assert_eq!(c.now(), Duration::from_secs(5));
    }

    #[test]
    fn manual_clock_saturates() {
        let c = ManualClock::new();
        c.advance(Duration::MAX);
        c.advance(Duration::from_secs(1));
        assert_eq!(c.now(), Duration::from_nanos(u64::MAX));
    }

    #[test]
    fn system_clock_is_monotonic() {
        let c = SystemClock::new();
        let a = c.now();
        assert!(c.now() >= a);
    }

    #[test]
    fn local_time_is_named_right_around_midnight_and_leap_day() {
        for (unix, offset, want) in [
            (1_798_016_700, 60, "среда, 23.12.2026, 10:05, UTC+01:00"),
            (1_798_758_000, 60, "пятница, 01.01.2027, 00:00, UTC+01:00"),
            (1_709_164_800, -30, "среда, 28.02.2024, 23:30, UTC-00:30"),
            (1_709_208_000, 0, "четверг, 29.02.2024, 12:00, UTC+00:00"),
        ] {
            assert_eq!(super::local_line(unix, offset), want);
        }
    }
}
