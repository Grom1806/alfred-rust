//! Недоученный урок на диске: новый запуск продолжает его, а не начинает с нуля.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Course;
use crate::file;

/// Старше этого урок начинается заново.
const KEEP: u64 = 3 * 24 * 60 * 60;

#[derive(Serialize, Deserialize)]
struct Record<C> {
    at: u64,
    /// Подписи программы, по которым придуманы задания: сменились, и задания устарели.
    labels: String,
    course: C,
}

/// Место недоученного урока одной программы.
#[derive(Debug)]
pub struct Saved {
    path: PathBuf,
    labels: String,
}

impl Saved {
    /// Урок программы `app` в папке `dir`.
    #[must_use]
    pub fn new(dir: &Path, app: &str, labels: &str) -> Self {
        Self {
            path: dir.join(format!("lesson-{app}.jsonl")),
            labels: labels.to_owned(),
        }
    }

    /// Урок, который можно продолжить. Задания проходят те же проверки, что и ответ мозга: файл мог
    /// записать кто угодно.
    #[must_use]
    pub fn load(&self, now: u64, known: &dyn Fn(&str) -> bool) -> Option<Course> {
        let record = file::read_lines::<Record<Course>>(&self.path).ok()?.pop()?;
        let c = record.course;
        let good = record.labels == self.labels
            && now.saturating_sub(record.at) < KEEP
            && !c.tasks.is_empty()
            && c.pupils.len() <= c.tasks.len()
            && c.taught <= c.pupils.len()
            && c.tasks.iter().all(|t| t.fits(known));
        good.then_some(c)
    }

    /// Записать пройденное.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn store(&self, course: &Course, now: u64) -> io::Result<()> {
        let record = Record {
            at: now,
            labels: self.labels.clone(),
            course,
        };
        file::write_lines(&self.path, [record])
    }

    /// Урок кончен или продолжать его незачем.
    pub fn forget(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
