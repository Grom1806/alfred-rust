//! Часы через типаж: тесты не ждут и не зависят от даты.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Секунд в сутках.
pub const DAY: u64 = 86_400;

/// Источник времени в секундах Unix.
pub trait Clock: Send + Sync {
    /// Текущее время.
    fn now(&self) -> u64;
}

/// Настоящие часы.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// Часы, которые двигает вызывающий (для тестов); клоны делят одно время.
#[derive(Debug, Clone, Default)]
pub struct ManualClock(Arc<AtomicU64>);

impl ManualClock {
    /// Часы, стоящие на `t`.
    #[must_use]
    pub fn new(t: u64) -> Self {
        Self(Arc::new(AtomicU64::new(t)))
    }

    /// Сдвинуть вперёд на `secs`.
    pub fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::Relaxed);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}
