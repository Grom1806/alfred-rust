//! Ошибки слуха. Только статические подписи: текст хозяина в ошибки не попадает.

use std::fmt;

/// Ошибка распознавателя или слуха.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarError {
    /// Модель не загружена или не готова.
    NotReady,
    /// Сбой внутри распознавателя (подпись без пользовательских данных).
    Backend(&'static str),
}

impl fmt::Display for EarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => f.write_str("распознаватель не готов"),
            Self::Backend(what) => write!(f, "сбой распознавателя: {what}"),
        }
    }
}

impl std::error::Error for EarError {}
