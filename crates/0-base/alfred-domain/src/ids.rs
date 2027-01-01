use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(u64);

        impl $name {
            /// Идентификатор из числа (для журналов и тестов).
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            /// Число внутри идентификатора.
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "-{}"), self.0)
            }
        }
    };
}

id_type!(
    /// Один ход: от услышанной фразы до ответа.
    TurnId,
    "turn"
);
id_type!(
    /// Одно действие внутри хода. Уникально на весь процесс.
    ActionId,
    "act"
);

/// Источник возрастающих идентификаторов, общий для процесса.
#[derive(Debug, Default)]
pub struct IdGen {
    next: AtomicU64,
}

impl IdGen {
    /// Новый источник, начинающий с единицы.
    pub const fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    /// Следующий идентификатор хода.
    pub fn turn(&self) -> TurnId {
        TurnId(self.bump())
    }

    /// Следующий идентификатор действия.
    pub fn action(&self) -> ActionId {
        ActionId(self.bump())
    }

    fn bump(&self) -> u64 {
        // Relaxed достаточно: нужна только уникальность, порядок между потоками не важен.
        self.next.fetch_add(1, Ordering::Relaxed).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_readable() {
        let ids = IdGen::new();
        let a = ids.action();
        let b = ids.action();
        assert_ne!(a, b);
        assert_eq!(TurnId::new(7).to_string(), "turn-7");
    }
}
