//! Убрать в Корзину отобранное по правилу. Сперва только счёт: что именно уйдёт, видно до согласия
//! хозяина, и после него уходит ровно посчитанное, а не подошедшее заново.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::Which;
use crate::error::FilesError;
use crate::ops::{FileOps, Mark, Undo, mark};
use crate::safety::{Role, Scope};
use crate::shell::Shell;
use crate::tidy::busy;

/// Дольше дело не идёт: остальное называется числом.
const LIMIT: Duration = Duration::from_mins(2);

/// Посчитанное, но ещё не тронутое. Без `Debug`: имена в журнал не попадают.
#[derive(Clone, PartialEq, Eq)]
pub struct Counted {
    dir: PathBuf,
    /// Файл и каким он был при счёте.
    files: Vec<(PathBuf, Mark)>,
    /// Сколько все они весят.
    pub bytes: u64,
    /// Подходящие, которые не берутся: качаются, лежат только в облаке или недоступны.
    pub skipped: usize,
}

impl Counted {
    /// Имена по порядку.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let name = |(p, _): &(PathBuf, Mark)| Some(p.file_name()?.to_string_lossy().into_owned());
        self.files.iter().filter_map(name).collect()
    }
}

/// Чем кончилось. Без `Debug`: в записи отмены имена.
#[derive(Clone, PartialEq, Eq)]
pub struct Binned {
    /// Убранные.
    pub gone: Vec<PathBuf>,
    /// Сколько изменилось после счёта или уже пропало: их не тронули.
    pub changed: usize,
    /// Сколько заняты, защищены или не помещаются в Корзину: остались на месте.
    pub failed: usize,
    /// До скольких не дошло: «стоп» или вышло время.
    pub left: usize,
    /// Одна запись отмены на всё.
    pub undo: Undo,
}

impl<S: Shell> FileOps<S> {
    /// Посчитать, что подходит под отбор. Только из папок хозяина; ничего не меняется.
    ///
    /// # Errors
    /// Отказ защиты, папки нет, файлов слишком много или вместе они в Корзину не помещаются.
    pub fn count_for_bin(&self, dir: &Path, which: Which) -> Result<Counted, FilesError> {
        let picked = self.pick_each(dir, &which.by_arrival(), Scope::InRoots)?;
        let mut counted = Counted {
            dir: dir.to_path_buf(),
            files: Vec::with_capacity(picked.items.len()),
            bytes: 0,
            skipped: picked.skipped,
        };
        for item in picked.items {
            let allowed = self
                .guard()
                .check(&item.path, Scope::InRoots, Role::Subject);
            match mark(&item.path).filter(|_| allowed.is_ok()) {
                Some(mark) => {
                    counted.bytes = counted.bytes.saturating_add(mark.bytes());
                    counted.files.push((item.path, mark));
                }
                None => counted.skipped += 1,
            }
        }
        // Лишнее Windows стёрла бы из Корзины насовсем, начиная с давнего.
        if self
            .shell()
            .bin_cap(dir)
            .is_some_and(|cap| counted.bytes > cap)
        {
            return Err(FilesError::NotRecyclable);
        }
        Ok(counted)
    }

    /// Убрать посчитанное. Файл, который с тех пор изменился, остаётся; сбой на одном не мешает
    /// остальным.
    pub fn bin_counted(&self, counted: &Counted, stop: &dyn Fn() -> bool) -> Binned {
        let mut out = Binned {
            gone: Vec::new(),
            changed: 0,
            failed: 0,
            left: 0,
            undo: Undo::Nothing,
        };
        let mut steps = Vec::new();
        let started = Instant::now();
        for (i, (path, was)) in counted.files.iter().enumerate() {
            if stop() || started.elapsed() > LIMIT {
                out.left = counted.files.len() - i;
                break;
            }
            if mark(path).as_ref() != Some(was) {
                out.changed += 1;
            } else if busy(path) {
                out.failed += 1;
            } else if let Ok(done) = self.delete(path, Scope::InRoots) {
                steps.push(done.undo);
                out.gone.push(path.clone());
            } else {
                out.failed += 1;
            }
        }
        if !steps.is_empty() {
            out.undo = Undo::Sorted {
                dir: counted.dir.clone(),
                steps,
            };
        }
        out
    }
}
