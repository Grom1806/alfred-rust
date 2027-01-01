//! Файлы копий: папка, замок живого процесса, уборка старого.

use super::super::{Com, ComError, Res, Session};
use super::state;
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Копия, забытая после сбоя, живёт не дольше.
const STALE: Duration = Duration::from_hours(24);

/// Копия закрытого при «верни как было»: там могла быть работа хозяина.
const KEEPSAKE: &str = "zakryto-";

const KEPT: Duration = Duration::from_hours(24 * 30);

pub(in crate::drive) fn folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, |p| PathBuf::from(p).join("alfred"))
        .join("alfred-excel-undo")
}

/// Замок живого процесса: пока он занят, его копию не убирают. Система снимает замок сама,
/// в том числе после падения, и повторно выданный номер процесса тут не обманет.
pub(in crate::drive) fn lock_path(pid: &str) -> PathBuf {
    folder().join(format!("live-{pid}.lock"))
}

pub(super) fn hold_lock() {
    static LIVE: OnceLock<Option<File>> = OnceLock::new();
    LIVE.get_or_init(|| {
        let file = File::create(lock_path(&std::process::id().to_string())).ok()?;
        file.try_lock().ok()?;
        Some(file)
    });
}

fn alive(pid: &str) -> bool {
    File::options()
        .write(true)
        .open(lock_path(pid))
        .is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Убрать копии и замки старше суток, чьих запусков уже нет (при старте).
pub fn sweep() {
    let Ok(files) = std::fs::read_dir(folder()) else {
        return;
    };
    for file in files.flatten() {
        let old = file
            .metadata()
            .and_then(|m| m.modified())
            .and_then(|t| t.elapsed().map_err(std::io::Error::other));
        let name = file.file_name().to_string_lossy().into_owned();
        let limit = if name.starts_with(KEEPSAKE) {
            KEPT
        } else {
            STALE
        };
        let old = old.is_ok_and(|age| age > limit);
        let pid = name
            .strip_prefix("alfred-undo-")
            .or_else(|| name.strip_prefix("live-"))
            .and_then(|rest| rest.split_once('.'))
            .map(|(pid, _)| pid);
        if old && !pid.is_some_and(alive) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Убрать отложенные копии этого запуска: только для проверки на выдуманных данных.
pub fn forget_keepsakes() {
    let Ok(files) = std::fs::read_dir(folder()) else {
        return;
    };
    let own = format!("-{}.", std::process::id());
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with(KEEPSAKE) && name.contains(&own) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Свои отложенные копии с этим расширением: для проверки, в каком они формате.
pub(crate) fn own_keepsakes(extension: &str) -> Vec<PathBuf> {
    let Ok(files) = std::fs::read_dir(folder()) else {
        return Vec::new();
    };
    let own = format!("-{}.{extension}", std::process::id());
    files
        .flatten()
        .filter(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            name.starts_with(KEEPSAKE) && name.ends_with(&own)
        })
        .map(|file| file.path())
        .collect()
}

/// Куда положить копию перед тем, как что-то закрыть или убрать. Ни `forget`, ни выход из
/// программы её не трогают.
pub(in crate::drive) fn keepsake(extension: &str) -> Res<String> {
    let folder = folder();
    std::fs::create_dir_all(&folder).map_err(|_| ComError::Failed("нет папки копии".to_owned()))?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let name = format!("{KEEPSAKE}{time}-{}.{extension}", std::process::id());
    Ok(folder.join(name).to_string_lossy().into_owned())
}

/// Начало имени своей копии: номер процесса отличает её от копий других запусков.
pub(super) fn own_prefix() -> String {
    format!("alfred-undo-{}.", std::process::id())
}

/// Удалить свою копию (выход из программы или новое дело). Папка общая: чужие не трогаются,
/// иначе второй запуск Альфреда лишил бы работающего «верни как было».
pub fn forget() {
    state().1 = None;
    let Ok(files) = std::fs::read_dir(folder()) else {
        return;
    };
    let own = own_prefix();
    for file in files.flatten() {
        if file.file_name().to_string_lossy().starts_with(&own) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Расширение копии. `SaveCopyAs` пишет книгу в её собственном формате, что бы ни стояло в имени,
/// а файл с чужим расширением Excel потом не открывает. У ни разу не сохранённой книги формат
/// тот, что выбран в программе по умолчанию: бывает и `OpenDocument`.
pub(crate) fn copy_extension<C: Com>(s: &Session<'_, C>, book: &C::Obj) -> String {
    let full = s.text(book, "FullName").unwrap_or_default();
    let saved = full.contains(['\\', '/']);
    if let Some(own) = std::path::Path::new(&full).extension().filter(|_| saved) {
        return own.to_string_lossy().into_owned();
    }
    // XlFileFormat.
    #[allow(clippy::cast_possible_truncation)]
    let extension = match s.number(book, "FileFormat").map(|n| n as i32) {
        Ok(50) => "xlsb",
        Ok(52) => "xlsm",
        Ok(56 | 43 | 39 | -4143) => "xls",
        Ok(60) => "ods",
        _ => "xlsx",
    };
    extension.to_owned()
}

/// Копия всей книги, которая остаётся хозяину после возврата.
pub(super) fn put_aside<C: Com>(s: &Session<'_, C>, book: &C::Obj) -> Res<()> {
    let path = keepsake(&copy_extension(s, book))?;
    s.save_copy(book, &path)
}
