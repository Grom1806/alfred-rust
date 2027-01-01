//! Значение, которое наружу не показывается.

use std::fmt;

/// Секрет: затирается нулями при освобождении, `Debug` молчит, прочитать может только этот крейт.
pub struct Secret(Box<[u8]>);

impl Secret {
    /// Обернуть прочитанное с полки или из письма.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(text.into_bytes().into_boxed_slice())
    }

    pub(crate) fn text(&self) -> &str {
        // Байты пришли из `String`, так что это всегда верный UTF-8.
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}
