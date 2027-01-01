//! Запуск программы через оболочку.

use ::windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use ::windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use ::windows::core::PCWSTR;

use super::{NAME_CAP, OwnedHandle};

/// Почему запуск не удался.
pub(crate) enum LaunchFail {
    /// Файл не найден (`ERROR_FILE_NOT_FOUND`).
    NotFound,
    /// Другая причина, коротко и без личных данных.
    Other(&'static str),
}

/// Запустить `command` через оболочку (`open`, `SW_SHOWNORMAL`); вернуть номер процесса.
pub(crate) fn launch(command: &str) -> Result<u32, LaunchFail> {
    launch_with(command, None)
}

/// То же с файлом, который программа должна открыть. Путь передаётся в кавычках одним
/// параметром; кавычка внутри него невозможна в имени файла Windows и означает отказ.
pub(crate) fn launch_with(
    command: &str,
    document: Option<&std::path::Path>,
) -> Result<u32, LaunchFail> {
    use std::os::windows::ffi::OsStrExt as _;
    let mut params = Vec::new();
    if let Some(path) = document {
        params.push(u16::from(b'"'));
        params.extend(path.as_os_str().encode_wide());
        if params[1..].iter().any(|&u| u == u16::from(b'"') || u == 0) {
            return Err(LaunchFail::Other("недопустимое имя файла"));
        }
        params.extend([u16::from(b'"'), 0]);
    }
    let mut file = [0u16; NAME_CAP];
    let mut n = 0;
    for (slot, unit) in file.iter_mut().zip(command.encode_utf16()) {
        *slot = unit;
        n += 1;
    }
    // Нужен хотя бы один завершающий ноль, а команда не должна обрезаться.
    if n == 0 || n >= NAME_CAP || command.encode_utf16().count() != n {
        return Err(LaunchFail::Other("недопустимая команда запуска"));
    }
    let verb = [b'o', b'p', b'e', b'n', 0].map(u16::from);
    let mut info = SHELLEXECUTEINFOW {
        // Размер структуры — десятки байт, в `u32` помещается.
        #[allow(clippy::cast_possible_truncation)]
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if params.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params.as_ptr())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` заполнен по контракту, строки нуль-терминированы и живут до конца вызова.
    if let Err(e) = unsafe { ShellExecuteExW(&raw mut info) } {
        return Err(if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
            LaunchFail::NotFound
        } else {
            LaunchFail::Other("система отказала в запуске")
        });
    }
    if info.hProcess.is_invalid() {
        // Оболочка передала запрос уже работающему процессу (например, explorer.exe).
        return Err(LaunchFail::Other("оболочка не вернула процесс"));
    }
    let proc = OwnedHandle(info.hProcess);
    // SAFETY: дескриптор процесса валиден и принадлежит `proc`.
    let pid = unsafe { ::windows::Win32::System::Threading::GetProcessId(proc.0) };
    if pid == 0 {
        return Err(LaunchFail::Other("не удалось узнать номер процесса"));
    }
    Ok(pid)
}
