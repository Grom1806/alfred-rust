//! Место файла словами: «Загрузки\\Проба\\бюджет.xlsx». Таким его видит мозг, и этими же словами
//! называет в следующей строке: выбирать уже не из чего.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alfred_domain::Period;
use alfred_exec::{FileFound, FileSeen, FolderTold, ForeignText};
use alfred_files::{Clock, Hit, Kind, Shell, fresh_files};

use super::words::{during, full_path, plain};
use super::{FsHands, NAMES};

/// Столько найденных файлов видит мозг.
pub(super) const SEEN: usize = 10;
/// Столько же, когда спросили, что лежит в папке.
pub(super) const SEEN_ALL: usize = 25;

/// Дольше открытую папку не читаем: она уже на экране, и дело ждать не должно.
const LIST_WAIT: Duration = Duration::from_millis(300);

/// Столько файл считается только что записанным: дело короче, а вчерашний тёзка старше.
pub(super) const FRESH_MS: u64 = 3 * 60 * 1000;

/// Миллисекунды Unix местным временем: «24.12.2026 09:41»; ноль - неизвестно.
fn stamp(ms: u64) -> Box<str> {
    let secs = i64::try_from(ms / 1000).unwrap_or(0);
    if secs == 0 {
        return Box::default();
    }
    let offset = i32::try_from(alfred_files::utc_offset_at(secs) / 60).unwrap_or(0);
    alfred_exec::local_stamp(secs, offset).into()
}

fn millis(at: SystemTime) -> u64 {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(0)
}

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Файл для мозга. Вне известных папок только имя: остальной путь не его дело.
    pub(super) fn seen(&self, path: &Path, at: u64, bytes: Option<u64>) -> FileSeen {
        let inside = self.folders.iter().filter(|(_, dir)| path.starts_with(dir));
        let root = inside.max_by_key(|(_, dir)| dir.components().count());
        let mut place = root.map_or("", |(folder, _)| folder.title()).to_owned();
        let rest = root.and_then(|(_, dir)| path.strip_prefix(dir).ok());
        let rest = rest.or_else(|| path.file_name().map(Path::new));
        for part in rest.into_iter().flat_map(Path::components) {
            if !place.is_empty() {
                place.push('\\');
            }
            place.push_str(&part.as_os_str().to_string_lossy());
        }
        FileSeen {
            place: place.into(),
            changed: stamp(at),
            bytes,
            fresh: at > 0 && millis(SystemTime::now()).saturating_sub(at) < FRESH_MS
                || self.just_put(path),
        }
    }

    /// Файл или папка, лежащие рядом с названными: данные берутся с диска.
    pub(super) fn seen_now(&self, path: &Path) -> FileSeen {
        let meta = std::fs::metadata(path).ok();
        let at = meta.as_ref().and_then(|m| m.modified().ok());
        let bytes = meta.filter(std::fs::Metadata::is_file).map(|m| m.len());
        self.seen(path, at.map_or(0, millis), bytes)
    }

    /// Что лежит в папке, которую Альфред сейчас открыл. `None`: не прочиталась.
    pub(super) fn lies_in(&self, dir: &Path) -> Option<Box<FolderTold>> {
        let ever = during(Period::Ever);
        let found = fresh_files(dir, false, ever, Clock::system(), LIST_WAIT, &|| false).ok()?;
        let dirs = found.folder_names();
        let files = found.files.iter().take(SEEN_ALL);
        Some(Box::new(FolderTold {
            files: found.files.len(),
            folders: dirs.len(),
            partial: found.partial,
            dirs: dirs
                .iter()
                .take(SEEN_ALL)
                .map(|name| ForeignText::new(name.as_str()))
                .collect(),
            seen: files
                .map(|f| self.seen(&f.path, f.at, Some(f.bytes)))
                .collect(),
            ..FolderTold::default()
        }))
    }

    /// Найденное для хозяина и мозга; `total`: сколько всего подошло.
    pub(super) fn told(&self, hits: &[Hit], total: usize) -> FileFound {
        let name = |h: &Hit| Some(h.path.file_name()?.to_string_lossy().into());
        let seen = |h: &Hit| {
            let bytes = (h.kind != Kind::Folder).then_some(h.size);
            self.seen(&h.path, millis(h.modified), bytes)
        };
        FileFound {
            indexing: false,
            total,
            names: hits.iter().take(NAMES).filter_map(name).collect(),
            files: hits.iter().take(SEEN).map(seen).collect(),
        }
    }

    /// Одно, лежащее ровно в `path`.
    pub(super) fn told_one(&self, path: &Path) -> FileFound {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        FileFound {
            indexing: false,
            total: 1,
            names: vec![name.into()],
            files: vec![self.seen_now(path)],
        }
    }

    /// Добавить к выбору известную или только что созданную папку: поиск её мог не назвать.
    pub(super) fn add_own(&self, found: &mut FileFound, query: &str) {
        let known = self.known(query).and_then(Result::ok);
        for path in known.into_iter().chain(self.made(query).map(|(p, _)| p)) {
            let own = self.seen_now(&path);
            if found.files.iter().all(|f| f.place != own.place) {
                found.files.insert(0, own);
                found.total += 1;
            }
        }
    }

    /// Где лежит названное целиком: полным путём или местом от известной папки, как его пишет
    /// [`Self::seen`]. `None`: это имя, его надо искать.
    pub(super) fn exact_path(&self, query: &str) -> Option<PathBuf> {
        full_path(query).or_else(|| self.placed(query))
    }

    /// Место от известной или только что созданной папки, если там что-то есть.
    pub(super) fn placed(&self, text: &str) -> Option<PathBuf> {
        let text = text.trim().trim_matches(['"', '«', '»', '\'']);
        let (root, rest) = text.split_once(['\\', '/'])?;
        let titled = |(folder, _): &&(_, PathBuf)| {
            plain(alfred_files::KnownFolder::title(*folder)) == plain(root)
        };
        let mut path = match self.folders.iter().find(titled) {
            Some((_, dir)) => dir.clone(),
            None => match self.known(root) {
                Some(known) => known.ok()?,
                None => match self.made(root)? {
                    (dir, true) if dir.is_dir() => dir,
                    _ => return None,
                },
            },
        };
        for part in rest.split(['\\', '/']).map(str::trim) {
            // Наверх и на другой диск место не ведёт.
            if part.is_empty()
                || part.starts_with('.') && part.trim_matches('.').is_empty()
                || part.contains(':')
            {
                return None;
            }
            path.push(part);
        }
        path.exists().then_some(path)
    }
}
