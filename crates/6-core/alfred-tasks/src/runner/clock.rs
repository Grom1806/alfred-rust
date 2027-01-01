//! Настенные часы исполнителя: настоящие и ручные для тестов.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Настенные часы (секунды Unix) через типаж: в тестах виртуальные.
pub trait WallClock: Send + Sync {
    /// Сейчас, секунды Unix UTC.
    fn now(&self) -> i64;
}

/// Настоящие часы.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemWall;

impl WallClock for SystemWall {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }
}

/// Виртуальные часы: время двигает тест.
#[derive(Debug, Default)]
pub struct ManualWall(AtomicI64);

impl ManualWall {
    /// Часы на `t`.
    pub fn new(t: i64) -> Self {
        Self(AtomicI64::new(t))
    }

    /// Сдвинуть вперёд.
    pub fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl WallClock for ManualWall {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
