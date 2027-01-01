//! Прежние имена на диске: переименование их стирает, а память кончается вместе с Альфредом.
//!
//! Первая строка файла это все шаги целиком, она ложится на диск до первого переноса. Дальше по
//! строке на сделанный шаг. После сбоя «верни» возвращает по ним и оставшееся под временным именем.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::error::FilesError;
use crate::ops::Undo;
use crate::pathutil::fs_path;

/// Дольше прежние имена не хранятся: через день «верни» уже о другом.
const KEPT: Duration = Duration::from_hours(24);
const EXT: &str = "each";

/// Папка с записями о больших делах.
#[derive(Debug, Clone)]
pub struct EachLog(PathBuf);

/// Запись, которая сейчас ведётся.
#[derive(Debug)]
pub(super) struct Writing(fs::File);

impl Writing {
    /// Шаг сделан.
    pub(super) fn done(&mut self, step: usize) -> bool {
        writeln!(self.0, "{step}").is_ok()
    }
}

impl EachLog {
    /// Записи лежат в папке `dir`; она создаётся, когда понадобится.
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self(dir)
    }

    fn files(&self) -> Vec<(SystemTime, PathBuf)> {
        let all = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut files: Vec<_> = all
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == EXT))
            .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
            .collect();
        files.sort();
        files
    }

    fn old(at: SystemTime) -> bool {
        at.elapsed().is_ok_and(|age| age > KEPT)
    }

    /// Записать все шаги до первого из них.
    pub(super) fn begin(&self, steps: &[Undo]) -> Result<(PathBuf, Writing), FilesError> {
        for (at, path) in self.files() {
            if Self::old(at) {
                let _ = fs::remove_file(path);
            }
        }
        fs::create_dir_all(&self.0).map_err(FilesError::io("each_log"))?;
        let mut line = serde_json::to_vec(steps).map_err(|_| FilesError::InvalidName)?;
        line.push(b'\n');
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = format!("{}.{EXT}", now.unwrap_or_default().as_nanos());
        let path = self.0.join(name);
        let mut file = fs::File::create_new(&path).map_err(FilesError::io("each_log"))?;
        let kept = file.write_all(&line).and_then(|()| file.sync_all());
        kept.map_err(FilesError::io("each_log"))?;
        Ok((path, Writing(file)))
    }

    /// Последнее дело за сутки, которое ещё можно вернуть: его запись и сделанные шаги.
    #[must_use]
    pub fn last(&self) -> Option<(PathBuf, Undo)> {
        let (_, path) = self.files().pop().filter(|(at, _)| !Self::old(*at))?;
        let text = fs::read_to_string(&path).ok()?;
        let mut lines = text.lines();
        let steps: Vec<Undo> = serde_json::from_str(lines.next()?).ok()?;
        let done: Vec<usize> = lines.filter_map(|l| l.parse().ok()).collect();
        // Сбой мог случиться между переносом и строкой о нём: такой шаг виден по диску. Чужой файл
        // на том же месте отсеет отпечаток.
        let here = |p: &Path| fs::symlink_metadata(fs_path(p)).is_ok();
        let next = done.last().map_or(0, |i| i + 1);
        let happened = |i: usize, step: &Undo| match step {
            Undo::Moved { from, to, .. } => i >= next && !here(from) && here(to),
            _ => false,
        };
        let steps: Vec<Undo> = steps
            .into_iter()
            .enumerate()
            .filter(|(i, step)| done.contains(i) || happened(*i, step))
            .map(|(_, step)| step)
            .collect();
        let dir = path.clone();
        (!steps.is_empty()).then_some((path, Undo::Sorted { dir, steps }))
    }

    /// Дело возвращено: запись больше не нужна.
    pub fn forget(path: &Path) {
        let _ = fs::remove_file(path);
    }
}
