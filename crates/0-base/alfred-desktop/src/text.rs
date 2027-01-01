//! Строка текста, прочитанная с экрана (OCR): чужой текст, поэтому `Debug` показывает только длину.

use std::fmt;

use crate::UiRect;

/// Одна строка надписи и её место на экране.
#[derive(Clone, PartialEq, Eq)]
pub struct TextLine {
    /// Рамка строки в экранных пикселях.
    pub rect: UiRect,
    /// Распознанный текст. Живёт только в памяти, в журнал не попадает.
    pub text: Box<str>,
}

impl fmt::Debug for TextLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextLine")
            .field("rect", &self.rect)
            .field("text_len", &self.text.chars().count())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_text() {
        let line = TextLine {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            text: "секрет".into(),
        };
        let shown = format!("{line:?}");
        assert!(!shown.contains("секрет") && shown.contains('6'));
    }
}
