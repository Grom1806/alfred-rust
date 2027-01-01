//! Тонкий слой над Win32 для файлов: известные папки, открытие, Корзина, часовой пояс.
//! Корзина: перебор записей и возврат через оболочку (`IFileOperation`).
//! Единственное место этого крейта с `unsafe`; у каждого блока `// SAFETY:`.
//! Файл проверен только типами (кросс-сборка из Linux), вживую на Windows не запускался.

#![allow(unsafe_code)]

use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use ::windows::Win32::Foundation::{FILETIME, PROPERTYKEY, RPC_E_CHANGED_MODE, SYSTEMTIME};
use ::windows::Win32::Storage::FileSystem::{CopyFileW, MOVE_FILE_FLAGS, MoveFileExW};
use ::windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IBindCtx,
};
use ::windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use ::windows::Win32::UI::Shell::{
    BHID_EnumItems, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_RENAMEONCOLLISION, FOF_SILENT,
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_RecycleBinFolder, FOLDERID_Videos, FileOperation, IEnumShellItems, IFileOperation,
    IFileOperationProgressSink, IShellItem, IShellItem2, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
    SIGDN_NORMALDISPLAY, ShellExecuteW,
};
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use ::windows::core::{GUID, Interface, PCWSTR, PWSTR};

mod bin;
mod watch;

pub(crate) use bin::{bin_cap, recycle};
pub(crate) use watch::{Bell, Eye, next};

use crate::error::FilesError;
use crate::known::KnownFolder;
use crate::shell::{Recycled, pick_bin};

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn win_err(op: &'static str) -> FilesError {
    FilesError::Io {
        op,
        kind: std::io::ErrorKind::Other,
    }
}

/// Инициализация COM на время вызова; закрывается при выходе из области.
struct ComScope(bool);

impl ComScope {
    fn enter() -> Result<Self, FilesError> {
        // SAFETY: инициализация COM для текущего потока; парный CoUninitialize стоит в Drop
        // только если инициализация удалась именно нами.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            // Поток уже в другой модели COM: пользуемся ею, закрывать не нам.
            Ok(Self(false))
        } else {
            Err(win_err("com_init"))
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: парный вызов к успешному CoInitializeEx из `enter` в этом же потоке.
            unsafe { CoUninitialize() };
        }
    }
}

fn folder_guid(f: KnownFolder) -> GUID {
    match f {
        KnownFolder::Desktop => FOLDERID_Desktop,
        KnownFolder::Documents => FOLDERID_Documents,
        KnownFolder::Downloads => FOLDERID_Downloads,
        KnownFolder::Pictures => FOLDERID_Pictures,
        KnownFolder::Music => FOLDERID_Music,
        KnownFolder::Videos => FOLDERID_Videos,
    }
}

/// Путь известной папки из оболочки (учитывает перенос папок хозяином на другой диск).
pub(crate) fn known_folder(f: KnownFolder) -> Option<PathBuf> {
    let guid = folder_guid(f);
    // SAFETY: `guid` живёт до конца вызова; токен не нужен (текущий пользователь).
    let pw = unsafe { SHGetKnownFolderPath(&raw const guid, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: оболочка вернула нуль-терминированную строку; читаем её до освобождения.
    let path = unsafe { pw.as_wide() };
    let out = PathBuf::from(std::ffi::OsString::from_wide(path));
    // SAFETY: память выделена оболочкой через CoTaskMemAlloc, освобождается ровно один раз,
    // `path` после этого не используется.
    unsafe { CoTaskMemFree(Some(pw.0.cast_const().cast())) };
    Some(out)
}

/// `ShellExecute "open"`: файл открывается программой по умолчанию.
pub(crate) fn open(path: &Path) -> Result<(), FilesError> {
    let w = wide(path);
    let verb = wide(Path::new("open"));
    // SAFETY: обе строки нуль-терминированы и живут до конца вызова; окно-владельца нет.
    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // По контракту ShellExecute значение больше 32 - успех.
    if (h.0 as usize) > 32 {
        Ok(())
    } else {
        Err(win_err("shell_execute"))
    }
}

/// Свойства записей Корзины (`System.Recycle.*`): откуда удалено и когда.
const RECYCLE_FMTID: GUID = GUID::from_u128(0x9B17_4B33_40FF_11D2_A27E_00C0_4FC3_0871);
const PKEY_DELETED_FROM: PROPERTYKEY = PROPERTYKEY {
    fmtid: RECYCLE_FMTID,
    pid: 2,
};
const PKEY_DATE_DELETED: PROPERTYKEY = PROPERTYKEY {
    fmtid: RECYCLE_FMTID,
    pid: 3,
};
/// Секунд между 1601-01-01 (начало FILETIME) и 1970-01-01.
const FILETIME_TO_UNIX: i64 = 11_644_473_600;
/// Записей Корзины, больше которых не перебираем (защита от бесконечного перечисления).
const MAX_BIN_ITEMS: usize = 100_000;

/// Строка оболочки в `String`; память освобождается здесь.
fn take_pwstr(pw: PWSTR) -> String {
    // SAFETY: оболочка вернула нуль-терминированную строку; читаем её до освобождения.
    let s = String::from_utf16_lossy(unsafe { pw.as_wide() });
    // SAFETY: память выделена оболочкой через CoTaskMemAlloc и освобождается ровно один раз.
    unsafe { CoTaskMemFree(Some(pw.0.cast_const().cast())) };
    s
}

/// Запись Корзины: объект оболочки и то, что о нём известно.
struct BinEntry {
    item: IShellItem,
    rec: Recycled,
}

/// Перебрать Корзину: прежний путь и время удаления каждой записи.
fn bin_entries() -> Result<Vec<BinEntry>, FilesError> {
    // SAFETY: COM инициализирован вызывающим; идентификатор папки живёт весь вызов.
    let bin: IShellItem =
        unsafe { SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) }
            .map_err(|_| win_err("bin_open"))?;
    // SAFETY: `bin` - живой объект оболочки; обработчик перечисления задан GUID.
    let en: IEnumShellItems = unsafe { bin.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }
        .map_err(|_| win_err("bin_enum"))?;
    let mut out = Vec::new();
    while out.len() < MAX_BIN_ITEMS {
        let mut slot: [Option<IShellItem>; 1] = [None];
        let mut got = 0_u32;
        // SAFETY: буфер на один элемент и счётчик живут весь вызов.
        let next = unsafe { en.Next(&mut slot, Some(&raw mut got)) };
        let (Ok(()), 1, Some(item)) = (next, got, slot[0].take()) else {
            break;
        };
        if let Some(rec) = describe(&item) {
            out.push(BinEntry { item, rec });
        }
    }
    Ok(out)
}

/// Прежний путь и время удаления записи Корзины; `None`, если оболочка их не отдала.
fn describe(item: &IShellItem) -> Option<Recycled> {
    let item2: IShellItem2 = item.cast().ok()?;
    // SAFETY: `item2` живой; ключи - константы; строки освобождает `take_pwstr`.
    let (from, shown, stored, date) = unsafe {
        (
            item2.GetString(&PKEY_DELETED_FROM).ok().map(take_pwstr)?,
            item2
                .GetDisplayName(SIGDN_NORMALDISPLAY)
                .ok()
                .map(take_pwstr)?,
            item2.GetDisplayName(SIGDN_FILESYSPATH).ok().map(take_pwstr),
            item2.GetFileTime(&PKEY_DATE_DELETED).ok(),
        )
    };
    // В Корзине имя показывается без расширения, если так включено у хозяина; расширение
    // настоящего файла видно в имени хранения (`$R1234.txt`).
    let ext = stored
        .as_deref()
        .and_then(|p| Path::new(p).extension())
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());
    let name = match ext {
        Some(e)
            if !shown
                .to_lowercase()
                .ends_with(&format!(".{}", e.to_lowercase())) =>
        {
            format!("{shown}.{e}")
        }
        _ => shown,
    };
    let deleted_at = date.map(|ft| {
        let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
        i64::try_from(ticks / 10_000_000).unwrap_or(0) - FILETIME_TO_UNIX
    });
    Some(Recycled {
        original: Path::new(&from).join(name),
        stored: None,
        deleted_at,
    })
}

/// Всё, что лежит в Корзине.
pub(crate) fn bin_items() -> Result<Vec<Recycled>, FilesError> {
    let _com = ComScope::enter()?;
    Ok(bin_entries()?.into_iter().map(|e| e.rec).collect())
}

/// Вернуть запись Корзины на прежний путь через `IFileOperation::MoveItem`. С флагом
/// `FOF_RENAMEONCOLLISION` занятое имя не затирается; прежнюю проверку «место свободно»
/// делает вызывающий.
pub(crate) fn restore(want: &Recycled) -> Result<PathBuf, FilesError> {
    let _com = ComScope::enter()?;
    let entries = bin_entries()?;
    let recs: Vec<Recycled> = entries.iter().map(|e| e.rec.clone()).collect();
    let idx =
        pick_bin(&recs, want).ok_or(FilesError::UndoImpossible("этого файла уже нет в Корзине"))?;
    let dir = want.original.parent().ok_or(FilesError::NotFound)?;
    let name = want.original.file_name().ok_or(FilesError::InvalidName)?;
    std::fs::create_dir_all(dir).map_err(|e| FilesError::Io {
        op: "restore_dir",
        kind: e.kind(),
    })?;
    let wdir = wide(dir);
    let wname = wide(Path::new(name));
    // SAFETY: COM инициализирован; строка нуль-терминирована и живёт весь вызов.
    let dest: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(wdir.as_ptr()), None) }
        .map_err(|_| FilesError::NotFound)?;
    // SAFETY: COM инициализирован; CLSID и интерфейс заданы типами.
    let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
        .map_err(|_| win_err("file_operation"))?;
    let flags = FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_RENAMEONCOLLISION;
    // SAFETY: `op`, `dest` и запись Корзины - живые COM-объекты этого потока; имя
    // нуль-терминировано и живёт весь вызов; приёмник событий не нужен.
    unsafe {
        op.SetOperationFlags(flags)
            .map_err(|_| win_err("restore_flags"))?;
        op.MoveItem(
            &entries[idx].item,
            &dest,
            PCWSTR(wname.as_ptr()),
            None::<&IFileOperationProgressSink>,
        )
        .map_err(|_| win_err("restore_queue"))?;
        op.PerformOperations()
            .map_err(|_| win_err("restore_perform"))?;
        let aborted = op
            .GetAnyOperationsAborted()
            .map_err(|_| win_err("restore_state"))?;
        if aborted.as_bool() {
            return Err(win_err("restore_aborted"));
        }
    }
    if std::fs::symlink_metadata(&want.original).is_err() {
        // Оболочка отчиталась, но файла на месте нет (его могли переименовать из-за коллизии).
        return Err(FilesError::UndoImpossible(
            "файл вернулся не на прежнее имя, проверьте папку",
        ));
    }
    Ok(want.original.clone())
}

/// Ошибка Windows под тем номером, который знает стандартная библиотека («другой диск», «занято»).
fn os_error(e: &::windows::core::Error) -> std::io::Error {
    std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

/// Перенести на свободное место того же диска. Готовый файл не заменяется, даже если появился
/// только что.
pub(crate) fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: обе строки с нулём в конце и живут весь вызов.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| os_error(&e))
}

/// Скопировать файл на свободное место; готовый не заменяется.
pub(crate) fn copy_new(from: &Path, to: &Path) -> Result<(), FilesError> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: обе строки с нулём в конце и живут весь вызов.
    unsafe { CopyFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), true) }
        .map_err(|e| FilesError::io("copy")(os_error(&e)))
}

/// Смещение местного времени от UTC в секундах на момент `at` (секунды Unix), с летним временем.
pub(crate) fn utc_offset_at(at: i64) -> Option<i64> {
    /// Секунд от 1601 года (начало `FILETIME`) до 1970-го.
    const TO_1970: i64 = 11_644_473_600;
    let ticks = u64::try_from(at.checked_add(TO_1970)?.checked_mul(10_000_000)?).ok()?;
    let utc = FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).ok()?,
        dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
    };
    let (mut then, mut local, mut back) = (
        SYSTEMTIME::default(),
        SYSTEMTIME::default(),
        FILETIME::default(),
    );
    // SAFETY: все указатели на локальные структуры, которые живут весь вызов; пояс `None` это
    // пояс системы.
    unsafe {
        FileTimeToSystemTime(&raw const utc, &raw mut then).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &raw const then, &raw mut local).ok()?;
        SystemTimeToFileTime(&raw const local, &raw mut back).ok()?;
    }
    let shown = u64::from(back.dwHighDateTime) << 32 | u64::from(back.dwLowDateTime);
    Some(i64::try_from(shown / 10_000_000).ok()? - TO_1970 - at)
}
