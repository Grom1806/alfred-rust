//! Оболочки: настоящая, у которой открытое выходит вперёд, и для проверок, где ничего не
//! запускается, а Корзина настоящая.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::{Mutex, PoisonError};

use alfred_files::{FilesError, Recycled, Shell, SysShell};
#[cfg(windows)]
use alfred_windows::{Coming, Opens, Question, Way, open_with, way_for};

/// Файл не открыт: выбрать программу может только хозяин, один раз на вид файлов.
#[cfg(windows)]
const WINDOWS_ASKS: &str =
    "файл не открылся: Windows спрашивает, чем его открыть, выберите программу в её окне";

/// Какие файлы Альфред открыл, свежий последним: дальше в деле их знают только по имени.
#[cfg(windows)]
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
#[cfg(windows)]
const OPENED_KEPT: usize = 32;

#[cfg(windows)]
fn note_opened(path: &Path) {
    let mut opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    if opened.len() == OPENED_KEPT {
        opened.remove(0);
    }
    opened.push(path.to_owned());
}

/// Где лежит последний открытый файл с этим именем.
#[cfg(windows)]
pub(crate) fn opened_at(name: &str) -> Option<PathBuf> {
    let opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    let mut newest = opened.iter().rev();
    newest
        .find(|path| path.file_name().is_some_and(|own| own == name))
        .cloned()
}

/// Настоящая оболочка. Окно файла и папки она показывает позади, вперёд его выводит [`Coming`].
#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct FrontShell {
    shell: SysShell,
    /// Чьё окно показывает папку.
    folders: String,
}

#[cfg(windows)]
impl FrontShell {
    /// `manager`: файловый менеджер хозяина вместо Проводника.
    pub(crate) fn new(manager: Option<PathBuf>) -> Self {
        let own = manager.as_ref().and_then(|exe| exe.file_name());
        Self {
            folders: own.map_or_else(
                || "explorer.exe".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            ),
            shell: SysShell::default().with_file_manager(manager),
        }
    }
}

#[cfg(windows)]
impl Shell for FrontShell {
    fn open(&self, path: &Path) -> Result<(), FilesError> {
        if path.is_dir() {
            let coming = Coming::before(Opens::Program(&self.folders));
            return self.shell.open(path).map(|()| coming.bring());
        }
        let coming = Coming::before(Opens::File(path));
        let way = way_for(path);
        let question = (way != Way::Shell).then(Question::before);
        match way {
            Way::Program(program) if open_with(&program, path) => {
                coming.bring();
                note_opened(path);
                return Ok(());
            }
            _ => self.shell.open(path)?,
        }
        coming.bring();
        // «Принято» от оболочки ещё не значит, что файл открывается.
        if question.is_some_and(|q| q.came()) {
            return Err(FilesError::Rule(WINDOWS_ASKS));
        }
        note_opened(path);
        Ok(())
    }
    fn reveal(&self, path: &Path) -> Result<(), FilesError> {
        let coming = Coming::before(Opens::Program(&self.folders));
        self.shell.reveal(path).map(|()| coming.bring())
    }
    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError> {
        self.shell.recycle(path)
    }
    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError> {
        self.shell.restore(rec)
    }
    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        self.shell.trash_items()
    }
}

/// Оболочка без запуска программ: «открыть» и «показать» только отмечаются, Корзина настоящая.
/// Нужна проверкам, чтобы открытие файла не запускало чужие программы.
#[derive(Debug)]
pub(crate) struct QuietShell(SysShell);

impl QuietShell {
    /// Корзина вне Windows лежит в `trash`.
    pub(crate) fn new(trash: PathBuf) -> Self {
        Self(SysShell::new(trash))
    }
}

impl Shell for QuietShell {
    fn open(&self, _path: &Path) -> Result<(), FilesError> {
        Ok(())
    }
    fn reveal(&self, _path: &Path) -> Result<(), FilesError> {
        Ok(())
    }
    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError> {
        self.0.recycle(path)
    }
    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError> {
        self.0.restore(rec)
    }
    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        self.0.trash_items()
    }
}
