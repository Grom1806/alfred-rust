//! Дела стола: настоящий список напоминаний и таймеров, но в своей папке и по стоящим часам.
//!
//! День срока считают и называют те же руки, что у хозяина: своя подделка звала «завтра» любой день.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use alfred_domain::ProtectionLevel;
use alfred_exec::TaskHands;
use alfred_tasks::ManualWall;
use alfred_turn::{MemoryIntentLog, SystemClock, TurnConfig, TurnEngine};

use crate::commands::tasks::{Tasks, new_link, start_by_clock, utc_offset_minutes};
use crate::hands::tasks::TaskAdapter;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

/// Среда, 23.12.2026, 10:00 по Гринвичу; часы стола показывают 10:00 в любом поясе.
const TEN: i64 = 1_798_020_000;

/// Список дел одного стола.
pub(super) struct Deeds {
    /// Пока он жив, список открыт; срок на стоящих часах не наступает.
    tasks: Option<Tasks>,
    hands: Arc<TaskAdapter>,
    dir: PathBuf,
}

impl Deeds {
    /// Пустой список. `None`: папку под него завести не вышло.
    pub(super) fn new() -> Option<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("alfred-desk-deeds-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let now = TEN - i64::from(utc_offset_minutes(TEN)) * 60;
        let clock = Arc::new(ManualWall::new(now));
        let link = new_link();
        let engine = || {
            TurnEngine::new(
                CliDesktop::fake(),
                SystemClock::new(),
                CliLog::Memory(MemoryIntentLog::new()),
                TurnConfig {
                    protection: ProtectionLevel::Normal,
                    ..TurnConfig::default()
                },
            )
        };
        let quiet = Arc::new(|_: &str| {});
        let tasks = start_by_clock(
            &dir,
            &(quiet as _),
            &link,
            Box::new(engine),
            None,
            Arc::clone(&clock) as _,
        )?;
        Some(Self {
            tasks: Some(tasks),
            hands: Arc::new(TaskAdapter::by_clock(link, clock)),
            dir,
        })
    }

    pub(super) fn hands(&self) -> Arc<dyn TaskHands> {
        Arc::clone(&self.hands) as Arc<dyn TaskHands>
    }

    /// Что стоит в списке на время: день, час и о чём.
    pub(super) fn listed(&self) -> Vec<Box<str>> {
        self.hands.agenda().unwrap_or_default()
    }
}

impl Drop for Deeds {
    fn drop(&mut self) {
        // Сначала исполнитель: на Windows открытый им файл не удалить.
        self.tasks = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
