//! Долгая тишина: слух нужен только на речь, а его модель занимает память всё время.

// Слух живёт только на Windows, здесь счёт проверяется без него.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::{Duration, Instant};

/// Столько тишины считается долгой.
const LONG: Duration = Duration::from_mins(5);
/// Чаще смотреть незачем.
const LOOK: Duration = Duration::from_secs(20);
/// Столько за всю тишину сервер слуха тратит на себя самого; больше уходит только на речь.
const OWN: Duration = Duration::from_millis(500);

/// Когда пора отдать память слуха другим программам: один раз на каждую долгую тишину.
#[derive(Debug)]
pub(crate) struct Quiet {
    /// Сколько процессора слух потратил к началу тишины.
    spent: Duration,
    since: Instant,
    looked: Instant,
    rested: bool,
}

impl Quiet {
    pub(crate) const fn new(now: Instant) -> Self {
        Self {
            spent: Duration::ZERO,
            since: now,
            looked: now,
            rested: false,
        }
    }

    /// Пора ли. `spent`: сколько процессора слух потратил с запуска, спрашивается не каждый раз.
    pub(crate) fn is_due(
        &mut self,
        now: Instant,
        spent: impl FnOnce() -> Option<Duration>,
    ) -> bool {
        if now.duration_since(self.looked) < LOOK {
            return false;
        }
        self.looked = now;
        let Some(spent) = spent() else { return false };
        // Меньше прежнего бывает после перезапуска: счёт пошёл с нуля.
        let more = spent.checked_sub(self.spent);
        if more.is_none_or(|more| more > OWN) {
            *self = Self {
                spent,
                ..Self::new(now)
            };
            return false;
        }
        let due = !self.rested && now.duration_since(self.since) >= LONG;
        self.rested |= due;
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_goes_back_once_per_long_silence() {
        let start = Instant::now();
        let mut quiet = Quiet::new(start);
        let mut look = |minutes: u64, spent_ms: u64| {
            let now = start + Duration::from_mins(minutes);
            quiet.is_due(now, || Some(Duration::from_millis(spent_ms)))
        };
        // Запуск и речь: счёт тишины начинается после них.
        assert!(!look(1, 1_500));
        assert!(!look(5, 1_600));
        assert!(look(6, 1_600));
        assert!(!look(30, 1_700));
        // Заговорили: следующая тишина считается заново.
        assert!(!look(31, 9_000));
        assert!(!look(35, 9_000));
        assert!(look(36, 9_000));
        // Сервер подняли заново.
        assert!(!look(37, 10));
        assert!(look(42, 10));
    }
}
