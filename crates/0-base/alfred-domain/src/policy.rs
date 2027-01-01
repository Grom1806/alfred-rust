use serde::{Deserialize, Serialize};

/// Уровень защиты, выбранный хозяином (решение 11.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectionLevel {
    /// «да» на любое изменение.
    Careful,
    /// «да» только на необратимое.
    #[default]
    Normal,
    /// Без вопросов, кроме трат денег.
    Free,
}

/// Почему защита отказала.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    /// Просьба пришла из чужого текста, а не от хозяина.
    ForeignOrigin,
    /// Действие запрещено для этого канала (например, ввод с телефона).
    ChannelNotAllowed,
    /// Хозяин просил сделать это позже, а отложить такое нельзя: сейчас не трогаем.
    PutOff,
    /// Хозяин сам закрыл это в таблице защиты ([`crate::Safety`]).
    ClosedByOwner,
    /// Напоминание на другой день или с повтором, а ставится только ближайшее.
    AnotherDay,
    /// Названному имени подходят две переписки: какую открыть, решает хозяин.
    WhichChat,
}

/// Решение защиты по одной просьбе о действии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision")]
pub enum PolicyDecision {
    /// Можно делать.
    Allow,
    /// Нужно «да» хозяина на это конкретное действие.
    Ask,
    /// Нельзя.
    Deny(DenyReason),
}
