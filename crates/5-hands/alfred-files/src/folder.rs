//! Вопросы о папке: сколько весит и какие файлы в ней появились. Только чтение: ни один файл не
//! открывается, по ссылкам не ходим, облачные заглушки не скачиваются.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::FilesError;
use crate::index::millis;
use crate::pathutil::fs_path;
use crate::query::{Clock, TimeFilter, time_ok};
use crate::tidy::{hidden, unfinished};

/// Раз во сколько записей смотреть на часы и на «стоп».
const CHECK_EVERY: u32 = 64;

/// Столько папок внутри называется.
const INNER: usize = 5;

/// Сколько весит папка. Без `Debug`: имя файла в журнал не попадает.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FolderSize {
    /// Байты посчитанных файлов.
    pub bytes: u64,
    /// Сколько файлов посчитано.
    pub files: usize,
    /// Имя самого большого из посчитанных видимых файлов; пусто - такого нет.
    pub largest: String,
    /// Его вес в байтах.
    pub largest_bytes: u64,
    /// Самые тяжёлые видимые папки внутри: имя и вес всего, что в них посчитано.
    pub inner: Vec<(String, u64)>,
    /// Сколько файлов и папок лежит только в облаке: на диске их нет, в вес они не вошли.
    pub cloud: usize,
    /// Посчитано не всё: вышел срок или какая-то папка не открылась.
    pub partial: bool,
    /// Остановлено хозяином.
    pub stopped: bool,
}

/// Появившийся файл. Без `Debug`: имя в журнал не попадает.
#[derive(Clone, PartialEq, Eq)]
pub struct Came {
    /// Где лежит.
    pub path: PathBuf,
    /// Когда появился, миллисекунды Unix.
    pub at: u64,
    /// Вес в байтах.
    pub bytes: u64,
}

/// Файлы, появившиеся в папке за срок.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Fresh {
    /// Файлы, новые впереди.
    pub files: Vec<Came>,
    /// Папки в ней, новые впереди; вес у них не считан.
    pub folders: Vec<Came>,
    /// Просмотрено не всё: вышел срок.
    pub partial: bool,
    /// Остановлено хозяином.
    pub stopped: bool,
}

impl Fresh {
    /// Имена файлов, новые впереди.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        names(&self.files)
    }

    /// То же о папках.
    #[must_use]
    pub fn folder_names(&self) -> Vec<String> {
        names(&self.folders)
    }
}

fn names(all: &[Came]) -> Vec<String> {
    let name = |one: &Came| Some(one.path.file_name()?.to_string_lossy().into_owned());
    all.iter().filter_map(name).collect()
}

/// Имена это данные хозяина: печатается только их число.
impl fmt::Debug for Fresh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fresh")
            .field("files", &self.files.len())
            .field("folders", &self.folders.len())
            .field("partial", &self.partial)
            .field("stopped", &self.stopped)
            .finish()
    }
}

/// Лежит ли содержимое только в облаке. Обход такой папки скачал бы её список.
#[cfg(windows)]
pub(crate) fn in_cloud(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    /// `FILE_ATTRIBUTE_OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS`.
    const NOT_HERE: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;
    meta.file_attributes() & NOT_HERE != 0
}

/// Вне Windows заглушек нет.
#[cfg(not(windows))]
pub(crate) const fn in_cloud(_meta: &fs::Metadata) -> bool {
    false
}

/// Когда файл появился в папке. На Windows это время создания: у скопированного и распакованного
/// время изменения старое. В других системах его может не быть.
fn came(meta: &fs::Metadata) -> u64 {
    let time = if cfg!(windows) {
        meta.created()
    } else {
        meta.modified()
    };
    time.map_or(0, |t: SystemTime| millis(t))
}

/// То же по имени файла. `None`: его уже нет или система этого времени не помнит.
pub(crate) fn when_came(path: &Path) -> Option<u64> {
    let meta = fs::metadata(fs_path(path)).ok()?;
    Some(came(&meta)).filter(|at| *at > 0)
}

/// Посчитать вес папки со всем, что внутри, не дольше `limit`.
///
/// # Errors
/// Сама папка не читается.
pub fn folder_size(
    dir: &Path,
    limit: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<FolderSize, FilesError> {
    let began = Instant::now();
    let mut size = FolderSize::default();
    let mut seen = 0_u32;
    let mut left = vec![fs::read_dir(fs_path(dir)).map_err(FilesError::io("read_dir"))?];
    // Папки верхнего уровня: в последнюю из них обход сейчас и смотрит.
    let mut inner: Vec<(Option<String>, u64)> = Vec::new();
    while let Some(entries) = left.last_mut() {
        if seen.is_multiple_of(CHECK_EVERY) {
            size.stopped = stop();
            if size.stopped || began.elapsed() >= limit {
                size.partial = true;
                break;
            }
        }
        seen = seen.wrapping_add(1);
        let Some(entry) = entries.next() else {
            left.pop();
            continue;
        };
        // Данные записи берутся из списка папки: сам файл не открывается, ссылка не проходится.
        let Ok((entry, meta)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
            size.partial = true;
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if in_cloud(&meta) {
            size.cloud += 1;
        } else if meta.is_dir() {
            match fs::read_dir(entry.path()) {
                Ok(deeper) => {
                    if left.len() == 1 {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        inner.push(((!hidden(&name, &meta)).then_some(name), 0));
                    }
                    left.push(deeper);
                }
                Err(_) => size.partial = true,
            }
        } else {
            size.files += 1;
            size.bytes = size.bytes.saturating_add(meta.len());
            if left.len() > 1
                && let Some((_, weight)) = inner.last_mut()
            {
                *weight = weight.saturating_add(meta.len());
            }
            if meta.len() > size.largest_bytes {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !hidden(&name, &meta) {
                    (size.largest, size.largest_bytes) = (name, meta.len());
                }
            }
        }
    }
    let seen = inner.into_iter().filter_map(|(name, w)| Some((name?, w)));
    size.inner = seen.filter(|(_, weight)| *weight > 0).collect();
    size.inner
        .sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    size.inner.truncate(INNER);
    Ok(size)
}

/// Файлы, появившиеся в папке за срок, новые впереди. Скрытое и недокачанное не считается.
/// `inside`: смотреть и в подпапках, которые были раньше (туда складывают мессенджеры); новая
/// подпапка это распакованный архив, её файлы не скачивали. Не дольше `limit`.
///
/// # Errors
/// Папка не читается.
pub fn fresh_files(
    dir: &Path,
    inside: bool,
    time: TimeFilter,
    clock: Clock,
    limit: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<Fresh, FilesError> {
    let began = Instant::now();
    let mut fresh = Fresh::default();
    let mut seen = 0_u32;
    let mut inner = Vec::new();
    let mut look = |dir: &Path, mut inner: Option<&mut Vec<PathBuf>>| -> Result<(), FilesError> {
        for entry in fs::read_dir(fs_path(dir)).map_err(FilesError::io("read_dir"))? {
            if seen.is_multiple_of(CHECK_EVERY) {
                fresh.stopped = stop();
                fresh.partial = fresh.stopped || began.elapsed() >= limit;
            }
            if fresh.partial {
                break;
            }
            seen = seen.wrapping_add(1);
            let Ok((entry, meta)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let low = name.to_lowercase();
            if meta.file_type().is_symlink() || low.starts_with("~$") || hidden(&low, &meta) {
                continue;
            }
            let at = came(&meta);
            if meta.is_dir() {
                fresh.folders.push(Came {
                    path: dir.join(entry.file_name()),
                    at,
                    bytes: 0,
                });
                if let Some(inner) = inner.as_mut()
                    && !in_cloud(&meta)
                    && !time_ok(time, at, clock)
                {
                    inner.push(dir.join(entry.file_name()));
                }
            } else if !unfinished(&low) && time_ok(time, at, clock) {
                fresh.files.push(Came {
                    path: dir.join(entry.file_name()),
                    at,
                    bytes: meta.len(),
                });
            }
        }
        Ok(())
    };
    look(dir, inside.then_some(&mut inner))?;
    for sub in inner {
        // Одна закрытая подпапка не прячет остальное.
        let _ = look(&sub, None);
    }
    for came in [&mut fresh.files, &mut fresh.folders] {
        came.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    }
    Ok(fresh)
}
