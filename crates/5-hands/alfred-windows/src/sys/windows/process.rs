//! Сведения о процессе: путь и имя exe, описание файла, память, повышенные права.

use ::windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use ::windows::Win32::Foundation::{HANDLE, UNICODE_STRING};
use ::windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use ::windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use ::windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use ::windows::core::PWSTR;

use super::{NAME_CAP, OwnedHandle};

/// Длина стекового буфера под путь процесса (с запасом над `MAX_PATH`).
const PATH_CAP: usize = 520;

/// Самый длинный AUMID с нулём на конце (`APPLICATION_USER_MODEL_ID_MAX_LENGTH` равен 130).
const AUMID_CAP: usize = 131;

/// То же числом для Win32 (520 помещается в `u32`).
const PATH_CAP_U32: u32 = 520;

/// Каноническое имя программы по процессу. `None` — нет в каталоге или нет доступа.
pub(crate) fn exe_app(pid: u32) -> Option<&'static str> {
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut buf = [0u16; PATH_CAP];
    let mut len = PATH_CAP_U32;
    // SAFETY: `buf` живёт на стеке, `len` — его ёмкость в символах; дескриптор жив до конца функции.
    unsafe {
        QueryFullProcessImageNameW(
            proc.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    let path = buf.get(..len as usize)?;
    let start = path
        .iter()
        .rposition(|&c| c == u16::from(b'\\'))
        .map_or(0, |i| i + 1);
    let name = ascii_name(path.get(start..)?)?;
    let name = std::str::from_utf8(&name.0[..name.1]).ok()?;
    crate::catalog::app_for_exe(name)
}

/// Имя файла процесса строчными (`chrome.exe`). `None` — нет доступа к процессу.
///
/// Для программ вне встроенного каталога: по этому имени узнают окна программ из индекса.
pub(crate) fn exe_file(pid: u32) -> Option<String> {
    let path = exe_path(pid)?;
    Some(path.rsplit('\\').next()?.to_lowercase())
}

/// AUMID приложения, которому принадлежит процесс (`Пакет_издатель!App`). `None`: обычная
/// программа не из пакета или нет доступа к процессу.
pub(crate) fn process_aumid(pid: u32) -> Option<String> {
    use ::windows::Win32::Foundation::ERROR_SUCCESS;
    use ::windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut buf = [0u16; AUMID_CAP];
    let mut len = u32::try_from(AUMID_CAP).ok()?;
    // SAFETY: `buf` живёт на стеке, `len` — его ёмкость в символах; дескриптор жив до конца функции.
    let got =
        unsafe { GetApplicationUserModelId(proc.0, &raw mut len, Some(PWSTR(buf.as_mut_ptr()))) };
    if got != ERROR_SUCCESS {
        return None;
    }
    // Длина считается вместе с нулём на конце.
    let id = buf.get(..usize::try_from(len).ok()?.checked_sub(1)?)?;
    Some(String::from_utf16_lossy(id))
}

/// Описание программы и название продукта из её файла (`Telegram Desktop`). `None` — его
/// нет или файл не прочитать. Файл читается один раз: описание у пути не меняется, пока он занят.
pub(crate) fn exe_description(pid: u32) -> Option<Vec<String>> {
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};
    static SEEN: Mutex<Option<HashMap<String, Option<Vec<String>>>>> = Mutex::new(None);
    let path = exe_path(pid)?;
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some(known) = seen.get(&path) {
        return known.clone();
    }
    let about = file_description(&path);
    seen.insert(path, about.clone());
    about
}

/// То же по пути: описание и продукт из файла программы.
pub(crate) fn file_description(path: &str) -> Option<Vec<String>> {
    use ::windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use ::windows::core::HSTRING;
    let path = HSTRING::from(path);
    // SAFETY: строка с нулём на конце живёт до конца функции.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    // `u32`, а не `u8`: в блоке лежат 16-битные строки, выравнивание должно подходить.
    let mut block = vec![0u32; usize::try_from(size).ok()?.div_ceil(4)];
    // SAFETY: в `block` не меньше `size` байт.
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.ok()?;
    let ask = |what: &str| -> Option<Vec<u16>> {
        let mut at: *mut core::ffi::c_void = core::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: `block` заполнен системой и живёт дольше; `at` указывает внутрь него.
        let ok = unsafe {
            VerQueryValueW(
                block.as_ptr().cast(),
                &HSTRING::from(what),
                &raw mut at,
                &raw mut len,
            )
        };
        let len = usize::try_from(len).ok()?;
        if !ok.as_bool() || at.is_null() || len == 0 {
            return None;
        }
        // Таблица языков меряется в байтах, строки — в знаках.
        let units = if what.starts_with("\\Var") {
            len / 2
        } else {
            len
        };
        // SAFETY: система вернула место и длину внутри `block`; данные 16-битные и выровнены.
        Some(unsafe { core::slice::from_raw_parts(at.cast::<u16>(), units) }.to_vec())
    };
    let langs = ask("\\VarFileInfo\\Translation")?;
    let [lang, page, ..] = langs.as_slice() else {
        return None;
    };
    let about: Vec<String> = ["FileDescription", "ProductName"]
        .iter()
        .filter_map(|key| ask(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{key}")))
        .map(|t| {
            let text = String::from_utf16_lossy(&t);
            text.trim_end_matches('\0').trim().to_owned()
        })
        .filter(|t| !t.is_empty())
        .collect();
    (!about.is_empty()).then_some(about)
}

/// Память, занятая самим процессом, байт (не рабочий набор: его Windows урезает у зависшего
/// окна). `None` — нет доступа к процессу.
pub(crate) fn process_memory(pid: u32) -> Option<u64> {
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    // Размер структуры (несколько десятков байт) заведомо помещается в `u32`.
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    counters.cb = size;
    // SAFETY: `counters` живёт на стеке и имеет заявленный размер `size`; дескриптор жив.
    unsafe { GetProcessMemoryInfo(proc.0, &raw mut counters, size) }.ok()?;
    Some(counters.PagefileUsage as u64)
}

/// Полный путь образа процесса. `None` — нет доступа к процессу.
pub(crate) fn exe_path(pid: u32) -> Option<String> {
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut buf = [0u16; PATH_CAP];
    let mut len = PATH_CAP_U32;
    // SAFETY: `buf` живёт на стеке, `len` — его ёмкость в символах; дескриптор жив до конца функции.
    unsafe {
        QueryFullProcessImageNameW(
            proc.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(buf.get(..len as usize)?))
}

/// Строка запуска процесса. `None`: нет доступа к процессу или строка длиннее разумной.
pub(crate) fn command_line(pid: u32) -> Option<String> {
    /// Места под строку: `u64` держит выравнивание, 64 КБ больше самой длинной строки запуска.
    const WORDS: usize = 8 * 1024 + 8;
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut buf = vec![0u64; WORDS];
    let size = u32::try_from(std::mem::size_of_val(buf.as_slice())).ok()?;
    let mut got = 0u32;
    // SAFETY: `buf` выровнен под `UNICODE_STRING` и имеет заявленный размер; дескриптор жив.
    unsafe {
        NtQueryInformationProcess(
            proc.0,
            ProcessCommandLineInformation,
            buf.as_mut_ptr().cast(),
            size,
            &raw mut got,
        )
    }
    .ok()
    .ok()?;
    // SAFETY: при успехе в начале `buf` лежит `UNICODE_STRING`, а буфер выровнен под неё.
    let text = unsafe { buf.as_ptr().cast::<UNICODE_STRING>().read() };
    let (from, len) = (text.Buffer.0 as usize, usize::from(text.Length));
    // Знаки лежат в этом же буфере, сразу за заголовком: чужому адресу не верим.
    let start = from.checked_sub(buf.as_ptr() as usize)?;
    if start.checked_add(len)? > size as usize || !start.is_multiple_of(2) {
        return None;
    }
    // SAFETY: `len` байт от `start` лежат внутри `buf`, выравнивание под `u16` проверено выше.
    let wide = unsafe { std::slice::from_raw_parts(text.Buffer.0.cast_const(), len / 2) };
    Some(String::from_utf16_lossy(wide))
}

/// ASCII-копия короткого имени на стеке: (байты, длина). `None` — не ASCII или слишком длинное.
pub(super) fn ascii_name(wide: &[u16]) -> Option<([u8; NAME_CAP], usize)> {
    let mut out = [0u8; NAME_CAP];
    for (slot, &c) in out.iter_mut().zip(wide) {
        *slot = u8::try_from(c).ok().filter(u8::is_ascii)?;
    }
    (wide.len() <= NAME_CAP).then_some((out, wide.len()))
}

/// Подсказка версии программы по процессу: размер и время изменения её exe-файла.
/// Другая сборка программы — другая подсказка, и карта строится заново.
pub(crate) fn exe_version_hint(pid: u32) -> Option<String> {
    // SAFETY: запрашиваем минимальное право на чужой процесс; результат оборачиваем в RAII.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let proc = OwnedHandle(handle);
    let mut buf = [0u16; PATH_CAP];
    let mut len = PATH_CAP_U32;
    // SAFETY: `buf` живёт на стеке, `len` — его ёмкость в символах; дескриптор жив до конца функции.
    unsafe {
        QueryFullProcessImageNameW(
            proc.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(buf.get(..len as usize)?);
    let meta = std::fs::metadata(path).ok()?;
    let stamp = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{}-{stamp}", meta.len()))
}

/// Запущен ли процесс с повышенными правами. Не удалось узнать (нет доступа к токену, чаще всего
/// именно из-за повышения) — считаем, что да: такие окна не изучаем.
pub(crate) fn is_elevated(pid: u32) -> bool {
    // SAFETY: минимальное право на чужой процесс; дескрипторы оборачиваются в RAII.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return true;
    };
    let proc = OwnedHandle(handle);
    let mut token = HANDLE::default();
    // SAFETY: `proc` жив, `token` — выходной параметр на стеке.
    if unsafe { OpenProcessToken(proc.0, TOKEN_QUERY, &raw mut token) }.is_err() {
        return true;
    }
    let token = OwnedHandle(token);
    let mut info = TOKEN_ELEVATION::default();
    let mut got = 0_u32;
    let Ok(size) = u32::try_from(size_of::<TOKEN_ELEVATION>()) else {
        return true;
    };
    // SAFETY: буфер — структура на стеке указанного размера, `got` получает занятый размер.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut info).cast()),
            size,
            &raw mut got,
        )
    };
    ok.is_err() || info.TokenIsElevated != 0
}
