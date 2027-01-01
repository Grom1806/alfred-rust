//! Дневник попыток урока: что и когда сорвалось. Ни текста, ни заголовков, ни просьб в нём нет.

#[cfg(windows)]
use std::io::Write as _;
#[cfg(windows)]
use std::path::Path;

/// Одна попытка.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Trace<'a> {
    pub(crate) app: &'a str,
    /// Этап урока: до, учёба, после.
    pub(crate) stage: &'static str,
    /// Как делали: обычно, с подсказкой, готовым способом.
    pub(crate) how: &'static str,
    /// Чем кончилось, одним словом.
    pub(crate) code: &'static str,
    pub(crate) ms: u64,
    pub(crate) brain: bool,
    pub(crate) steps: usize,
}

impl Trace<'_> {
    /// Строка дневника.
    pub(crate) fn line(&self, at: u64) -> String {
        serde_json::json!({
            "at": at,
            "app": self.app,
            "stage": self.stage,
            "how": self.how,
            "code": self.code,
            "ms": self.ms,
            "brain": self.brain,
            "steps": self.steps,
        })
        .to_string()
    }
}

/// Файл больше этого начинается заново, прошлый остаётся рядом.
#[cfg(windows)]
const MAX_BYTES: u64 = 1024 * 1024;

/// Дописать попытку.
#[cfg(windows)]
pub(crate) fn note(path: &Path, trace: &Trace, at: u64) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        std::fs::rename(path, path.with_extension("old.jsonl"))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", trace.line(at))
}
