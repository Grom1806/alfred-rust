//! Чем кончилась проверка.

/// Итог независимой проверки способа на задании.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Verdict {
    /// Итог верный.
    Pass,
    /// Итог неверный.
    Fail,
    /// Прочитать не удалось: ни успех, ни граница.
    Unknown,
}
