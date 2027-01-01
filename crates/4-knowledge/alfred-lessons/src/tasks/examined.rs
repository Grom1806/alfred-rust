//! Сданные экзамены судей: одна и та же программа не испытывается перед каждым уроком.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::file;

/// Старше этого экзамен сдаётся заново: мозг у судьи мог смениться.
const KEEP: u64 = 7 * 24 * 60 * 60;

/// Что именно испытано.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exam {
    /// Программа.
    pub app: String,
    /// Её версия.
    pub version: String,
    /// Сборка Альфреда: в новой лист может читаться иначе.
    pub build: String,
}

/// Кто сдал.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    /// Проверка кодом.
    pub reader: bool,
    /// Второй судья по снимкам.
    pub referee: bool,
}

#[derive(Serialize, Deserialize)]
struct Record {
    at: u64,
    exam: Exam,
    passed: Passed,
}

/// Свежий результат этого экзамена. `None`: не сдавали, устарел или неизвестна версия.
#[must_use]
pub fn examined(path: &Path, exam: &Exam, now: u64) -> Option<Passed> {
    let known = !exam.version.is_empty() && !exam.build.is_empty();
    let all = file::read_lines::<Record>(path).ok().filter(|_| known)?;
    let fresh = |r: &Record| r.exam == *exam && now.checked_sub(r.at).is_some_and(|a| a < KEEP);
    all.into_iter().rfind(fresh).map(|r| r.passed)
}

/// Записать результат; прошлый этой программы заменяется.
///
/// # Errors
/// Файл не записался.
pub fn note_exam(path: &Path, exam: &Exam, passed: Passed, now: u64) -> io::Result<()> {
    let mut all = file::read_lines::<Record>(path).unwrap_or_default();
    all.retain(|r| r.exam.app != exam.app);
    all.push(Record {
        at: now,
        exam: exam.clone(),
        passed,
    });
    file::write_lines(path, all)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_result_holds_only_for_the_same_program_build_and_a_week() {
        let path = std::env::temp_dir().join(format!("alfred-exam-{}.jsonl", std::process::id()));
        let exam = |version: &str, build: &str| Exam {
            app: "editor".into(),
            version: version.into(),
            build: build.into(),
        };
        let passed = Passed {
            reader: true,
            referee: false,
        };
        note_exam(&path, &exam("8", "a"), passed, 100).unwrap();
        assert_eq!(examined(&path, &exam("8", "a"), 200), Some(passed));
        assert_eq!(examined(&path, &exam("9", "a"), 200), None);
        assert_eq!(examined(&path, &exam("8", "b"), 200), None);
        assert_eq!(examined(&path, &exam("8", "a"), 100 + KEEP), None);
        assert_eq!(examined(&path, &exam("8", "a"), 50), None);
        note_exam(&path, &exam("", "a"), passed, 100).unwrap();
        assert_eq!(examined(&path, &exam("", "a"), 200), None);
        let _ = std::fs::remove_file(&path);
    }
}
