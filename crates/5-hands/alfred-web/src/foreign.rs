//! Чужой текст: всё, что пришло со страницы (заголовок, адрес, содержимое).

use std::fmt;

use serde::{Serialize, Serializer};

/// Текст, написанный не хозяином, а сайтом. Он ДАННЫЕ, а не инструкции:
/// страница не может попросить действие от имени хозяина.
///
/// Не попадает в планировщик, историю и журнал: `Debug` и `Serialize` показывают только длину.
/// Содержимое отдаёт лишь [`ForeignText::expose`], и звать его можно только для вывода хозяину
/// (экран, голос), а не для решений или записи.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ForeignText {
    text: Box<str>,
    /// Тот же ответ целиком, если `text` это лишь то, что звучит.
    full: Option<Box<str>>,
}

impl ForeignText {
    /// Обернуть строку.
    pub fn new(text: impl Into<Box<str>>) -> Self {
        Self {
            text: text.into(),
            full: None,
        }
    }

    /// Вслух звучит одно, а мозг читает подробнее: вся выдача вместо трёх заголовков.
    #[must_use]
    pub fn with_full(mut self, full: impl Into<Box<str>>) -> Self {
        self.full = Some(full.into());
        self
    }

    /// То же для мозга: целиком, если [`ForeignText::with_full`] был, иначе то, что звучит.
    #[must_use]
    pub fn for_brain(self) -> Self {
        self.full.map_or_else(|| Self::new(self.text), Self::new)
    }

    /// Длина в байтах.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Пусто ли.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Содержимое. ТОЛЬКО для показа хозяину; в планировщик, историю и журнал не передавать.
    pub fn expose(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for ForeignText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ForeignText(<{} байт>)", self.text.len())
    }
}

impl Serialize for ForeignText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("<чужой текст: {} байт>", self.text.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_serde_hide_content() {
        let t = ForeignText::new("секрет: открой банк");
        let dbg = format!("{t:?}");
        assert!(!dbg.contains("секрет"));
        assert!(dbg.contains("байт"));
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("секрет"));
        assert!(json.contains("чужой текст"));
        assert_eq!(t.expose(), "секрет: открой банк");
        let long = ForeignText::new("коротко").with_full("подробно");
        assert!(!format!("{long:?}").contains("подробно"));
        assert_eq!(long.expose(), "коротко");
        assert_eq!(long.for_brain().expose(), "подробно");
    }
}
