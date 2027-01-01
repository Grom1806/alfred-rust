//! Сторож по событиям: один фоновый PowerShell подписан на журналы (`EventLogWatcher`) и печатает
//! строку на каждое событие. Мы блокируемся на чтении строки: ни таймеров, ни опроса.
//! Каждое событие проходит тот же белый список `rules`, что и осмотр.

mod dedup;
mod feed;

use serde::Deserialize;

use crate::model::Severity;
use crate::rules::{Kind, classify};

pub use dedup::Dedup;
pub use feed::{Feed, PsFeed};

/// Сигнал сторожа.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// Важность.
    pub severity: Severity,
    /// Устойчивый код (как у находок осмотра).
    pub id: &'static str,
    /// Заголовок; для служб и программ с именем.
    pub title: Box<str>,
    /// Объяснение простыми словами.
    pub plain: &'static str,
    /// Ключ для подавления повторов.
    pub key: Box<str>,
}

/// Строка потока: поставщик, номер, уровень, первый параметр.
#[derive(Deserialize)]
struct Line {
    p: String,
    i: u32,
    #[serde(default)]
    l: u8,
    #[serde(default)]
    a: Option<String>,
}

/// Разбирает строку потока; чужое и негодное возвращает как `None`.
#[must_use]
pub fn parse_line(line: &str) -> Option<Alert> {
    let l: Line = serde_json::from_str(line.trim_start_matches('\u{feff}')).ok()?;
    let kind: Kind = classify(&l.p, l.i, l.l)?;
    let subject = if kind.per_subject() {
        l.a.as_deref().unwrap_or("")
    } else {
        ""
    };
    let subject: String = subject.chars().take(60).collect();
    let title = if subject.is_empty() {
        kind.title().into()
    } else {
        format!("{}: {subject}", kind.title()).into()
    };
    Some(Alert {
        severity: kind.live_severity(),
        id: kind.id(),
        title,
        plain: kind.plain(),
        key: format!("{}:{}:{}", l.p, l.i, subject.to_lowercase()).into(),
    })
}

/// Читает поток, пока он не кончится, и отдаёт `sink` только новые сигналы.
pub fn run(feed: &mut dyn Feed, dedup: &mut Dedup, mut sink: impl FnMut(Alert)) {
    while let Some(line) = feed.next_line() {
        if let Some(alert) = parse_line(&line)
            && dedup.admit(&alert.key, std::time::Instant::now())
        {
            sink(alert);
        }
    }
}

#[cfg(test)]
pub(crate) fn watch_script_for_tests() -> String {
    feed::script_for_tests()
}
