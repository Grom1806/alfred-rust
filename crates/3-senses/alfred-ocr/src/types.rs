//! Результат распознавания: слова, строки, рамки в пикселях картинки.

use std::fmt;

/// Прямоугольник в пикселях картинки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Левый край.
    pub x: f64,
    /// Верхний край.
    pub y: f64,
    /// Ширина.
    pub w: f64,
    /// Высота.
    pub h: f64,
}

impl Rect {
    /// Наименьший прямоугольник, накрывающий оба.
    #[must_use]
    pub fn union(self, other: Rect) -> Rect {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }

    /// Центр рамки: сюда кликать по найденному слову.
    #[must_use]
    pub fn center(self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// Слово с рамкой.
#[derive(Clone, PartialEq)]
pub struct OcrWord {
    /// Текст слова.
    pub text: String,
    /// Рамка слова.
    pub rect: Rect,
}

/// Строка: слова и общая рамка.
#[derive(Clone, PartialEq)]
pub struct OcrLine {
    /// Текст строки.
    pub text: String,
    /// Слова строки.
    pub words: Vec<OcrWord>,
    /// Рамка строки (объединение рамок слов).
    pub rect: Rect,
}

impl OcrLine {
    /// Собрать строку из слов; рамка считается по словам.
    #[must_use]
    pub fn from_words(words: Vec<OcrWord>) -> Option<OcrLine> {
        let rect = words.iter().map(|w| w.rect).reduce(Rect::union)?;
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Some(OcrLine { text, words, rect })
    }
}

/// Итог по одной картинке.
#[derive(Clone, Default)]
pub struct OcrResult {
    /// Язык движка (тег BCP-47).
    pub language: String,
    /// Строки сверху вниз.
    pub lines: Vec<OcrLine>,
}

/// Прочитанное — чужой текст: в `Debug` только длина и места, не буквы.
impl fmt::Debug for OcrWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrWord")
            .field("text_len", &self.text.chars().count())
            .field("rect", &self.rect)
            .finish()
    }
}

impl fmt::Debug for OcrLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrLine")
            .field("text_len", &self.text.chars().count())
            .field("words", &self.words.len())
            .field("rect", &self.rect)
            .finish()
    }
}

impl fmt::Debug for OcrResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrResult")
            .field("language", &self.language)
            .field("lines", &self.lines.len())
            .finish()
    }
}

/// Ошибки распознавания.
#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    /// Вызов Windows вернул ошибку.
    #[error("windows: {0}")]
    Windows(String),
    /// Нужного языка нет в системе.
    #[error("язык OCR не установлен: {0}")]
    NoLanguage(String),
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn w(t: &str, x: f64, y: f64, ww: f64, h: f64) -> OcrWord {
        OcrWord {
            text: t.into(),
            rect: Rect { x, y, w: ww, h },
        }
    }

    #[test]
    fn line_rect_is_union_of_words() {
        let l = OcrLine::from_words(vec![
            w("a", 10.0, 20.0, 30.0, 10.0),
            w("b", 50.0, 18.0, 20.0, 14.0),
        ])
        .unwrap();
        assert_eq!(l.text, "a b");
        assert_eq!(
            l.rect,
            Rect {
                x: 10.0,
                y: 18.0,
                w: 60.0,
                h: 14.0
            }
        );
        assert_eq!(l.rect.center(), (40.0, 25.0));
    }

    #[test]
    fn debug_hides_text() {
        let line = OcrLine::from_words(vec![w("секрет", 0.0, 0.0, 1.0, 1.0)]).unwrap();
        let result = OcrResult {
            language: "ru".into(),
            lines: vec![line],
        };
        let shown = format!("{result:?} {:?}", result.lines);
        assert!(!shown.contains("секрет") && shown.contains("text_len: 6"));
    }

    #[test]
    fn empty_line_is_none() {
        assert!(OcrLine::from_words(vec![]).is_none());
    }
}
