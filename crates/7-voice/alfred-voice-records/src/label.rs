//! Подпись к записи: одна строка JSONL.

use serde::{Deserialize, Serialize};

/// Откуда взялась подпись.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Фразу исполнил код, хозяин не отменил её в течение 15 с.
    Code,
    /// Фразу исполнил выученный навык, не отменено.
    Skill,
    /// Хозяин поправил слух: подпись — то, что он имел в виду.
    Correction,
    /// Подписи нет: текст — только догадка слуха, ему верить нельзя.
    Unlabeled,
}

/// Подпись записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// Имя файла без `.wav`: время в мс (13 цифр), дефис, номер.
    pub id: String,
    /// Длительность звука, мс.
    pub ms: u32,
    /// Время записи, секунды Unix (по нему обучение откладывает свежие дни на проверку).
    pub ts: i64,
    /// Подпись (для `Unlabeled` это догадка слуха).
    pub text: String,
    /// Откуда подпись.
    pub source: Source,
}

impl Label {
    /// Строка JSONL с переводом строки.
    #[must_use]
    pub fn to_line(&self) -> Option<String> {
        let mut s = serde_json::to_string(self).ok()?;
        s.push('\n');
        Some(s)
    }

    /// Разобрать строку; мусор даёт `None`.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_round_trip_keeps_quotes_and_newlines_in_text() {
        let l = Label {
            id: "0000000000001-0001".into(),
            ms: 1500,
            ts: 1,
            text: "скажи \"привет\"\nещё".into(),
            source: Source::Correction,
        };
        let line = l.to_line().unwrap();
        assert_eq!(line.matches('\n').count(), 1, "одна строка на подпись");
        assert!(line.contains("\"source\":\"correction\""));
        assert_eq!(Label::parse(&line), Some(l));
        assert_eq!(Label::parse("не json"), None);
    }
}
