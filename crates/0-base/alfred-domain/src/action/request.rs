//! Просьба о действии и отпечаток намерения.

use serde::{Deserialize, Serialize};

use super::ActionKind;
use crate::{ActionId, Origin, TurnId};

impl ActionKind {
    /// Отпечаток намерения: одинаковые цели дают одинаковый отпечаток.
    ///
    /// По нему исполнитель узнаёт повтор, а защита — к чему относится согласие.
    ///
    /// Отпечаток — это просто цель действия без служебных полей; строк не собирает.
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint(self.clone())
    }
}

/// Отпечаток намерения (см. [`ActionKind::fingerprint`]).
///
/// Сейчас совпадает с целью действия. Отдельный тип нужен, чтобы позже добавить
/// получателя, содержимое и вложения (согласие привязано ко всему этому), не меняя вызовов.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fingerprint(ActionKind);

impl Fingerprint {
    /// Цель, к которой относится отпечаток.
    pub const fn kind(&self) -> &ActionKind {
        &self.0
    }
}

/// Просьба о действии, прошедшая разбор, но ещё не защиту.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRequest {
    /// Уникальный номер действия.
    pub id: ActionId,
    /// Ход, в котором оно возникло.
    pub turn: TurnId,
    /// Что сделать.
    pub kind: ActionKind,
    /// Кто просит.
    pub origin: Origin,
}
