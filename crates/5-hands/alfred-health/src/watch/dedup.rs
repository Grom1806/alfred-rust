//! Подавление повторов: одна и та же беда не должна говорить чаще раза в окно.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Окно по умолчанию.
const WINDOW: Duration = Duration::from_mins(10);
/// Потолок запомненных ключей: память не растёт при потоке разных событий.
const MAX_KEYS: usize = 256;

/// Память о недавних сигналах.
#[derive(Debug)]
pub struct Dedup {
    window: Duration,
    seen: HashMap<Box<str>, Instant>,
}

impl Default for Dedup {
    fn default() -> Self {
        Self::new(WINDOW)
    }
}

impl Dedup {
    /// Сторож с заданным окном.
    #[must_use]
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            seen: HashMap::new(),
        }
    }

    /// `true`, если ключ новый или прошлый сигнал старше окна. Время передаётся снаружи: тесты без пауз.
    pub fn admit(&mut self, key: &str, now: Instant) -> bool {
        if let Some(&at) = self.seen.get(key)
            && now.saturating_duration_since(at) < self.window
        {
            return false;
        }
        if self.seen.len() >= MAX_KEYS {
            let window = self.window;
            self.seen
                .retain(|_, &mut at| now.saturating_duration_since(at) < window);
            if self.seen.len() >= MAX_KEYS {
                self.seen.clear();
            }
        }
        self.seen.insert(key.into(), now);
        true
    }
}
