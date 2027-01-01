//! Слова, которые видит только хозяин: код входа, его адрес и телефон.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Скрытая запись. `Debug` её не печатает, а память под ней затирается.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Hidden(String);

impl Hidden {
    /// Спрятать.
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// Прочитать, чтобы нарисовать в окне хозяина или отдать Альфреду его же трубой.
    pub fn text(&self) -> &str {
        &self.0
    }

    /// Поправить на месте: поле ввода пишет прямо сюда.
    pub fn edit(&mut self) -> &mut String {
        &mut self.0
    }

    /// Ничего не спрятано.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        std::mem::take(&mut self.0).into_bytes().fill(0);
    }
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("•••")
    }
}
