//! Текст хозяина: на диске лежит как есть (иначе напоминание не сказать), в `Debug` и журнале нет.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Строка хозяина. `Debug` печатает только длину.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(Box<str>);

impl Secret {
    /// Обернуть текст.
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    /// Текст. Только для исполнителя и хранилища.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(len={})", self.0.chars().count())
    }
}
