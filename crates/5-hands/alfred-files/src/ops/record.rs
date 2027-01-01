//! Запись для отмены, отпечатки объектов и результат операции.

use super::stat;
use crate::error::FilesError;
use crate::pathutil::fs_path;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Записей в копии, больше которых отмена не проверяет и поэтому не трогает.
const MAX_STAMPS: usize = 100_000;

/// Запись для отмены.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Undo {
    /// Отменять нечего (открытие, показ).
    Nothing,
    /// Перемещение или переименование: вернуть `to` на место `from`.
    Moved {
        /// Прежнее место.
        from: PathBuf,
        /// Новое место.
        to: PathBuf,
        /// Каким объект был сразу после операции: по нему отмена узнаёт «тот же ли это файл».
        /// Нет отметки - объект не вернём (нечем подтвердить).
        #[serde(default)]
        mark: Option<Mark>,
    },
    /// Копия: отмена убирает созданную копию в корзину.
    Copied {
        /// Созданная копия.
        created: PathBuf,
        /// Какой копия была сразу после создания.
        #[serde(default)]
        stamps: Vec<Stamp>,
    },
    /// Дописано в файл: отмена убирает дописанное, если после этого файл не меняли.
    Appended {
        /// Какой файл.
        path: PathBuf,
        /// С какого байта лежит дописанное.
        at: usize,
        /// Сколько в нём байт.
        added: usize,
        /// Каким он стал.
        mark: Option<Mark>,
    },
    /// Текст файла заменён: отмена кладёт прежние байты, если после этого файл не меняли.
    Edited {
        /// Какой файл.
        path: PathBuf,
        /// Что в нём было.
        was: Vec<u8>,
        /// Каким он стал.
        mark: Option<Mark>,
    },
    /// Созданная папка: отмена убирает её в корзину, если она пуста.
    CreatedDir {
        /// Созданная папка.
        path: PathBuf,
    },
    /// Раскладка по видам: отмена возвращает все файлы разом.
    Sorted {
        /// Какую папку разложили.
        dir: PathBuf,
        /// Созданные папки и переносы по порядку.
        steps: Vec<Undo>,
    },
    /// Удаление в корзину.
    Trashed {
        /// Где лежало.
        original: PathBuf,
        /// Где лежит (вне Windows).
        stored: Option<PathBuf>,
        /// Когда удалён, секунды Unix: по нему среди одноимённых записей Корзины находится нужная.
        #[serde(default)]
        deleted_at: Option<i64>,
    },
}

impl Undo {
    /// Папки, где после дела или его отмены что-то изменилось.
    #[must_use]
    pub fn dirs(&self) -> Vec<PathBuf> {
        fn add(undo: &Undo, out: &mut Vec<PathBuf>) {
            let mut beside = |path: &Path| out.extend(path.parent().map(Path::to_path_buf));
            match undo {
                Undo::Nothing => {}
                Undo::Moved { from, to, .. } => {
                    beside(from);
                    beside(to);
                }
                Undo::Copied { created: path, .. }
                | Undo::CreatedDir { path }
                | Undo::Appended { path, .. }
                | Undo::Edited { path, .. }
                | Undo::Trashed { original: path, .. } => beside(path),
                Undo::Sorted { dir, steps } => {
                    out.push(dir.clone());
                    for step in steps {
                        add(step, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        add(self, &mut out);
        out.sort();
        out.dedup();
        out
    }
}

/// Лёгкий отпечаток объекта: файл - размер и время изменения; папка - число записей в ней и
/// время изменения (меняется, когда в папку что-то добавили или убрали).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    dir: bool,
    len: u64,
    modified: Option<SystemTime>,
}

impl Mark {
    /// Вес файла.
    pub(crate) const fn bytes(&self) -> u64 {
        self.len
    }
}

/// Отпечаток пути сейчас; `None`, если снять не вышло.
pub(crate) fn mark(path: &Path) -> Option<Mark> {
    let meta = stat(path).ok()?;
    let dir = meta.is_dir();
    let len = if dir {
        u64::try_from(fs::read_dir(fs_path(path)).ok()?.take(MAX_STAMPS).count()).ok()?
    } else {
        meta.len()
    };
    Some(Mark {
        dir,
        len,
        modified: meta.modified().ok(),
    })
}

/// Отпечаток одного файла или папки внутри копии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// Путь от корня копии (пустой — сам корень).
    rel: PathBuf,
    /// Папка ли.
    dir: bool,
    /// Размер файла; у папки 0.
    len: u64,
    /// Время изменения файла; у папки не сверяется (состав виден по списку).
    modified: Option<SystemTime>,
}

/// Отпечаток дерева: все записи по порядку путей.
pub(crate) fn stamps(root: &Path) -> Result<Vec<Stamp>, FilesError> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<Stamp>) -> Result<(), FilesError> {
        let path = if rel.as_os_str().is_empty() {
            root.to_path_buf()
        } else {
            root.join(rel)
        };
        let meta = stat(&path)?;
        let dir = meta.is_dir();
        out.push(Stamp {
            rel: rel.to_path_buf(),
            dir,
            len: if dir { 0 } else { meta.len() },
            modified: if dir { None } else { meta.modified().ok() },
        });
        if dir {
            if out.len() > MAX_STAMPS {
                return Err(FilesError::UndoImpossible(
                    "копия слишком большая, чтобы проверить, не меняли ли её",
                ));
            }
            for e in fs::read_dir(fs_path(&path)).map_err(FilesError::io("read_dir"))? {
                let e = e.map_err(FilesError::io("read_dir"))?;
                walk(root, &rel.join(e.file_name()), out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, Path::new(""), &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// Результат операции.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// Итоговый путь (новое имя, копия) либо исходный, если путь не менялся.
    pub path: PathBuf,
    /// Как отменить.
    pub undo: Undo,
}
