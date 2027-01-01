//! Когда сделан снимок: запись, которую оставила сама камера (JPEG, HEIC, PNG, WebP, TIFF).

use std::io::{BufRead, Seek};

use exif::{DateTime, In, Reader, Tag, Value};
use serde::{Deserialize, Serialize};

/// День и время по часам камеры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// Год.
    pub year: u16,
    /// Месяц `1..=12`.
    pub month: u8,
    /// Число `1..=31`.
    pub day: u8,
    /// Час.
    pub hour: u8,
    /// Минута.
    pub minute: u8,
    /// Секунда.
    pub second: u8,
}

/// Дата съёмки. `None`: камера её не записала или это не снимок. Дата правки сюда не подставляется.
pub fn taken(file: &mut (impl BufRead + Seek)) -> Option<Taken> {
    let found = Reader::new().read_from_container(file).ok()?;
    let field = found.get_field(Tag::DateTimeOriginal, In::PRIMARY)?;
    let Value::Ascii(lines) = &field.value else {
        return None;
    };
    let at = DateTime::from_ascii(lines.first()?).ok()?;
    // У камеры со сброшенными часами бывает «0000:00:00».
    let real = at.year > 1900
        && (1..=12).contains(&at.month)
        && (1..=31).contains(&at.day)
        && at.hour < 24
        && at.minute < 60
        && at.second < 60;
    real.then_some(Taken {
        year: at.year,
        month: at.month,
        day: at.day,
        hour: at.hour,
        minute: at.minute,
        second: at.second,
    })
}
