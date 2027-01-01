//! Платформенные действия: открыть, показать в проводнике, убрать в корзину, вернуть.
//! За трейтом, чтобы тесты не запускали программы.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::FilesError;
use crate::pathutil::fs_path;

/// Куда попал удалённый объект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recycled {
    /// Где он лежал.
    pub original: PathBuf,
    /// Где лежит сейчас, если это известно (вне Windows); в Корзине Windows запись ищется по
    /// прежнему пути и времени удаления.
    pub stored: Option<PathBuf>,
    /// Когда удалён, секунды Unix.
    pub deleted_at: Option<i64>,
}

/// Секунды Unix сейчас.
pub(crate) fn unix_now() -> Option<i64> {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    i64::try_from(d.as_secs()).ok()
}

/// На сколько секунд время удаления в Корзине может отличаться от записанного нами: оболочка
/// округляет время, а часы читаются до и после операции.
const DELETED_AT_SLACK: i64 = 120;

/// Какая запись Корзины - наша: тот же прежний путь (без учёта регистра) и ближайшее по времени
/// удаление. Время известно - дальше допуска записи не берутся (одноимённый файл удалили позже
/// и это уже другой файл); неизвестно - берётся самая свежая.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pick_bin(items: &[Recycled], want: &Recycled) -> Option<usize> {
    let same = |a: &Path, b: &Path| {
        a.as_os_str()
            .to_string_lossy()
            .to_lowercase()
            .eq(&b.as_os_str().to_string_lossy().to_lowercase())
    };
    let near = items
        .iter()
        .enumerate()
        .filter(|(_, it)| same(&it.original, &want.original));
    match want.deleted_at {
        Some(t) => near
            .filter_map(|(i, it)| {
                let d = (it.deleted_at? - t).abs();
                (d <= DELETED_AT_SLACK).then_some((d, i))
            })
            .min()
            .map(|(_, i)| i),
        None => near.max_by_key(|(_, it)| it.deleted_at).map(|(i, _)| i),
    }
}

/// Предел Корзины по умолчанию: десятая часть первых 40 ГБ диска и двадцатая остального.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn default_bin_cap(disk: u64) -> u64 {
    const FIRST: u64 = 40 << 30;
    if disk <= FIRST {
        disk / 10
    } else {
        FIRST / 10 + (disk - FIRST) / 20
    }
}

/// Помещается ли файл или папка целиком в `cap` байт. Ссылки не раскрываются; непрочитанная
/// часть папки это ошибка: размер неизвестен, обещать Корзину нельзя.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fits(path: &Path, cap: u64) -> Result<bool, FilesError> {
    let mut left = cap;
    let mut queue = vec![path.to_path_buf()];
    while let Some(p) = queue.pop() {
        let meta = std::fs::symlink_metadata(fs_path(&p)).map_err(FilesError::io("stat"))?;
        if meta.is_dir() {
            for e in std::fs::read_dir(fs_path(&p)).map_err(FilesError::io("read_dir"))? {
                queue.push(p.join(e.map_err(FilesError::io("read_dir"))?.file_name()));
            }
        } else {
            match left.checked_sub(meta.len()) {
                Some(rest) => left = rest,
                None => return Ok(false),
            }
        }
    }
    Ok(true)
}

/// Платформенный слой.
pub trait Shell {
    /// Открыть программой по умолчанию.
    fn open(&self, path: &Path) -> Result<(), FilesError>;
    /// Показать в проводнике с выделением.
    fn reveal(&self, path: &Path) -> Result<(), FilesError>;
    /// Убрать в корзину. Окончательного удаления нет.
    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError>;
    /// Сколько байт вмещает Корзина диска, где лежит `path`; `None`: неизвестно.
    fn bin_cap(&self, _path: &Path) -> Option<u64> {
        None
    }
    /// Вернуть из корзины на прежнее место. Занятый путь не перезаписывается (вызывающий
    /// проверяет заранее; оболочка при гонке переименовывает, а не затирает).
    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError>;
    /// Что сейчас лежит в корзине и откуда это взято (для «верни файл … из корзины»).
    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError>;
}

/// Запуск программы с одним путём в аргументе. Шов для тестов: настоящие процессы не нужны.
pub trait Spawn: Send + Sync {
    /// Запустить `exe` с аргументом `arg` и не ждать завершения.
    fn spawn(&self, exe: &Path, arg: &Path) -> std::io::Result<()>;
}

/// Настоящий запуск процесса.
#[derive(Debug, Clone, Copy)]
struct ProcessSpawn;

impl Spawn for ProcessSpawn {
    fn spawn(&self, exe: &Path, arg: &Path) -> std::io::Result<()> {
        let mut cmd = std::process::Command::new(exe);
        alfred_env::scrub_all_secrets(&mut cmd);
        cmd.arg(arg).spawn().map(drop)
    }
}

/// Настоящая система.
#[derive(Clone)]
pub struct SysShell {
    /// Каталог «корзины» вне Windows.
    #[cfg_attr(windows, allow(dead_code))]
    trash_dir: PathBuf,
    /// Файловый менеджер хозяина вместо Проводника (например, `RustyFiles`).
    file_manager: Option<PathBuf>,
    spawner: Arc<dyn Spawn>,
    /// Что убрано в «корзину» этим запуском (вне Windows: у каталога-корзины нет своей описи).
    #[cfg_attr(windows, allow(dead_code))]
    trashed: Arc<std::sync::Mutex<Vec<Recycled>>>,
}

impl std::fmt::Debug for SysShell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SysShell")
            .field("trash_dir", &self.trash_dir)
            .field("file_manager", &self.file_manager)
            .finish_non_exhaustive()
    }
}

/// Каталог «корзины» по умолчанию вне Windows: `$XDG_DATA_HOME/alfred/trash`.
#[must_use]
pub fn default_trash_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("alfred").join("trash")
}

impl SysShell {
    /// Система с корзиной в указанном каталоге (вне Windows; на Windows каталог не нужен).
    #[must_use]
    pub fn new(trash_dir: PathBuf) -> Self {
        Self {
            trash_dir,
            file_manager: None,
            spawner: Arc::new(ProcessSpawn),
            trashed: Arc::default(),
        }
    }

    /// Папки и «показать в папке» открывать в этом файловом менеджере; `None` - как раньше.
    #[must_use]
    pub fn with_file_manager(mut self, exe: Option<PathBuf>) -> Self {
        self.file_manager = exe;
        self
    }

    /// Подменить запуск процессов (тесты).
    #[must_use]
    pub fn with_spawner(mut self, spawner: Arc<dyn Spawn>) -> Self {
        self.spawner = spawner;
        self
    }

    /// Открыть папку в файловом менеджере. `true` - запущено; `false` - менеджера нет, это не
    /// папка или запуск не вышел: вызывающий возвращается к обычному поведению.
    fn manager_open_dir(&self, dir: &Path) -> bool {
        match &self.file_manager {
            Some(exe) if dir.is_dir() => self.spawner.spawn(exe, dir).is_ok(),
            _ => false,
        }
    }

    /// «Показать файл»: менеджер открывает папку файла (синтаксиса выделения у него нет).
    fn manager_reveal(&self, path: &Path) -> bool {
        match path.parent() {
            Some(dir) if path.exists() => self.manager_open_dir(dir),
            _ => false,
        }
    }
}

impl Default for SysShell {
    fn default() -> Self {
        Self::new(default_trash_dir())
    }
}

/// Перенос с запасным путём через копирование, когда диски разные. Источник удаляется только
/// после полного копирования: это перенос, а не удаление.
pub(crate) fn move_path(from: &Path, to: &Path) -> Result<(), FilesError> {
    let (f, t) = (fs_path(from), fs_path(to));
    // Обычный `rename` на Windows заменяет готовый файл.
    #[cfg(windows)]
    let moved = crate::sys::move_new(&f, &t);
    #[cfg(not(windows))]
    let moved = std::fs::rename(&f, &t);
    match moved {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => copy_then_remove(from, to),
        Err(e) => Err(FilesError::io("move")(e)),
    }
}

/// Перенос между дисками. Скопировалось не всё (внутри ссылки): исходник остаётся, иначе
/// непереписанное пропало бы насовсем.
fn copy_then_remove(from: &Path, to: &Path) -> Result<(), FilesError> {
    let copied = crate::ops::copy_whole(from, to)?;
    if copied.skipped > 0 {
        return Err(FilesError::UndoImpossible(
            "внутри есть ссылки, они не переносятся; исходное осталось на месте, рядом копия",
        ));
    }
    remove_copied(&copied)
}

/// Убрать ровно то, что скопировано. Файл, изменённый за время копирования, и всё, что
/// появилось рядом, остаётся: папка убирается, только если пуста.
fn remove_copied(copied: &crate::ops::Copied) -> Result<(), FilesError> {
    let mut left = false;
    for (path, len, modified) in &copied.files {
        let path = fs_path(path);
        let same = std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() == *len && m.modified().ok() == *modified);
        left |= !same || std::fs::remove_file(&path).is_err();
    }
    for dir in copied.dirs.iter().rev() {
        left |= std::fs::remove_dir(fs_path(dir)).is_err();
    }
    if left {
        return Err(FilesError::UndoImpossible(
            "скопировал, но часть исходного изменилась или занята, она осталась на старом месте",
        ));
    }
    Ok(())
}

#[cfg(windows)]
impl Shell for SysShell {
    fn open(&self, path: &Path) -> Result<(), FilesError> {
        // Только папки идут в менеджер; файлы по-прежнему открывает система.
        if self.manager_open_dir(path) {
            return Ok(());
        }
        crate::sys::open(path)
    }

    fn reveal(&self, path: &Path) -> Result<(), FilesError> {
        use std::os::windows::process::CommandExt;
        if self.manager_reveal(path) {
            return Ok(());
        }
        // raw_arg: проводник сам разбирает кавычки в `/select,"путь с пробелами"`.
        let mut cmd = std::process::Command::new("explorer.exe");
        alfred_env::scrub_all_secrets(&mut cmd);
        cmd.raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .map(drop)
            .map_err(FilesError::io("reveal"))
    }

    fn bin_cap(&self, path: &Path) -> Option<u64> {
        crate::sys::bin_cap(path)
    }

    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError> {
        let before = unix_now();
        crate::sys::recycle(path)?;
        // Время удаления - середина окна вокруг операции; допуск сравнения шире окна.
        let deleted_at = match (before, unix_now()) {
            (Some(a), Some(b)) => Some(a + (b - a) / 2),
            (a, b) => a.or(b),
        };
        Ok(Recycled {
            original: path.to_path_buf(),
            stored: None,
            deleted_at,
        })
    }

    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError> {
        crate::sys::restore(rec)
    }

    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        crate::sys::bin_items()
    }
}

#[cfg(not(windows))]
impl Shell for SysShell {
    fn open(&self, path: &Path) -> Result<(), FilesError> {
        if self.manager_open_dir(path) {
            return Ok(());
        }
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(drop)
            .map_err(FilesError::io("open"))
    }

    fn reveal(&self, path: &Path) -> Result<(), FilesError> {
        if self.manager_reveal(path) {
            return Ok(());
        }
        let dir = path.parent().ok_or(FilesError::NotFound)?;
        self.open(dir)
    }

    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError> {
        let meta = std::fs::symlink_metadata(fs_path(path)).map_err(FilesError::io("stat"))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(FilesError::InvalidName)?;
        std::fs::create_dir_all(&self.trash_dir).map_err(FilesError::io("trash_dir"))?;
        let slot = crate::pathutil::unique_in(&self.trash_dir, name, meta.is_dir())?;
        move_path(path, &slot)?;
        let rec = Recycled {
            original: path.to_path_buf(),
            stored: Some(slot),
            deleted_at: unix_now(),
        };
        self.trashed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rec.clone());
        Ok(rec)
    }

    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError> {
        let stored = rec
            .stored
            .as_deref()
            .ok_or(FilesError::UndoImpossible("место в корзине неизвестно"))?;
        let meta = std::fs::symlink_metadata(fs_path(stored))
            .map_err(|_| FilesError::UndoImpossible("объекта уже нет в корзине"))?;
        let dir = rec.original.parent().ok_or(FilesError::NotFound)?;
        let name = rec
            .original
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(FilesError::InvalidName)?;
        std::fs::create_dir_all(fs_path(dir)).map_err(FilesError::io("restore_dir"))?;
        let target = crate::pathutil::unique_in(dir, name, meta.is_dir())?;
        move_path(stored, &target)?;
        self.trashed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|r| r.stored.as_deref() != Some(stored));
        Ok(target)
    }

    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        let mut items = self
            .trashed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        items.retain(|r| r.stored.as_deref().is_some_and(Path::exists));
        Ok(items)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::assert_is_empty)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Запоминает запуски; `fail` заставляет их проваливаться.
    #[derive(Default)]
    struct FakeSpawn {
        calls: Mutex<Vec<(PathBuf, PathBuf)>>,
        fail: bool,
    }

    impl Spawn for FakeSpawn {
        fn spawn(&self, exe: &Path, arg: &Path) -> std::io::Result<()> {
            self.calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((exe.to_path_buf(), arg.to_path_buf()));
            if self.fail {
                Err(std::io::Error::other("fake"))
            } else {
                Ok(())
            }
        }
    }

    fn shell(fake: &Arc<FakeSpawn>, manager: bool) -> SysShell {
        SysShell::new(std::env::temp_dir())
            .with_file_manager(manager.then(|| PathBuf::from("rustyfiles.exe")))
            .with_spawner(fake.clone())
    }

    fn calls(f: &FakeSpawn) -> Vec<(PathBuf, PathBuf)> {
        f.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[test]
    fn bin_entry_is_matched_by_path_and_deletion_time() {
        let item = |p: &str, t: Option<i64>| Recycled {
            original: PathBuf::from(p),
            stored: None,
            deleted_at: t,
        };
        let bin = [
            item("/h/Отчёт.txt", Some(100)),
            item("/h/other.txt", Some(5_000)),
            item("/h/отчёт.TXT", Some(5_010)),
        ];
        // Время известно: берётся ближайшая запись в допуске, регистр пути не важен.
        assert_eq!(pick_bin(&bin, &item("/h/Отчёт.txt", Some(5_000))), Some(2));
        assert_eq!(pick_bin(&bin, &item("/h/Отчёт.txt", Some(101))), Some(0));
        // Удалён давно и это не наша запись: чужую не возвращаем.
        assert_eq!(pick_bin(&bin, &item("/h/Отчёт.txt", Some(900_000))), None);
        // Времени нет: самая свежая.
        assert_eq!(pick_bin(&bin, &item("/h/Отчёт.txt", None)), Some(2));
        assert_eq!(pick_bin(&bin, &item("/h/нет.txt", None)), None);
    }

    #[test]
    fn dir_opens_in_manager() {
        let fake = Arc::new(FakeSpawn::default());
        let dir = std::env::temp_dir();
        assert!(shell(&fake, true).manager_open_dir(&dir));
        assert_eq!(calls(&fake), vec![(PathBuf::from("rustyfiles.exe"), dir)]);
    }

    #[test]
    fn reveal_opens_parent_dir() {
        let fake = Arc::new(FakeSpawn::default());
        let dir = std::env::temp_dir().join(format!("alfred-shell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        let ok = shell(&fake, true).manager_reveal(&file);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ok);
        assert_eq!(calls(&fake), vec![(PathBuf::from("rustyfiles.exe"), dir)]);
    }

    #[test]
    fn files_and_missing_manager_do_not_spawn() {
        let fake = Arc::new(FakeSpawn::default());
        let dir = std::env::temp_dir();
        assert!(!shell(&fake, false).manager_open_dir(&dir));
        assert!(!shell(&fake, true).manager_open_dir(&dir.join("нет-такого-файла.txt")));
        assert!(calls(&fake).is_empty());
    }

    #[test]
    fn spawn_failure_falls_back() {
        let fake = Arc::new(FakeSpawn {
            fail: true,
            ..FakeSpawn::default()
        });
        assert!(!shell(&fake, true).manager_open_dir(&std::env::temp_dir()));
    }

    #[cfg(unix)]
    #[test]
    fn a_move_between_disks_keeps_the_source_when_links_were_not_copied() {
        let dir = std::env::temp_dir().join(format!("alfred-mv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let from = dir.join("папка");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "x").unwrap();
        std::os::unix::fs::symlink("a.txt", from.join("ссылка")).unwrap();
        assert!(copy_then_remove(&from, &dir.join("копия")).is_err());
        assert!(from.join("a.txt").is_file() && from.join("ссылка").is_symlink());
        std::fs::remove_file(from.join("ссылка")).unwrap();
        copy_then_remove(&from, &dir.join("копия 2")).unwrap();
        assert!(!from.exists() && dir.join("копия 2/a.txt").is_file());
        // За время копирования один файл дописали, другой появился: оба остаются.
        std::fs::create_dir_all(from.join("вложенная")).unwrap();
        for name in ["старый", "дописан"] {
            std::fs::write(from.join(name), "x").unwrap();
        }
        let copied = crate::ops::copy_whole(&from, &dir.join("копия 3")).unwrap();
        std::fs::write(from.join("дописан"), "xy").unwrap();
        std::fs::write(from.join("вложенная/новый"), "z").unwrap();
        assert!(remove_copied(&copied).is_err());
        assert!(!from.join("старый").exists());
        assert!(from.join("дописан").is_file() && from.join("вложенная/новый").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_does_not_fit_the_bin_is_known_before_deleting() {
        let dir = std::env::temp_dir().join(format!("alfred-bin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("внутри")).unwrap();
        std::fs::write(dir.join("a"), [0; 60]).unwrap();
        std::fs::write(dir.join("внутри/b"), [0; 50]).unwrap();
        // Каждый файл мал, а папка целиком не влезает.
        assert!(fits(&dir.join("a"), 100).unwrap());
        assert!(!fits(&dir, 100).unwrap() && fits(&dir, 110).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(default_bin_cap(140 << 30), 9 << 30);
    }
}
