//! Вызовы Win32: перечисление окон, имя exe процесса, запуск программы.

use ::windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};

mod foreground;
mod input;
mod launch;
mod list;
mod process;
mod state;

pub(crate) use foreground::{
    bring_to_front, foreground_root, front_dialog, front_window, stands_alone,
};
pub(in crate::sys) use input::{hold_keys, send_keys};
pub(crate) use input::{send_chord, type_text};
pub(crate) use launch::{LaunchFail, launch, launch_with};
pub(crate) use list::{
    cloaked_windows, dialogs_of, frame_child_pid, is_shut, system_dialogs, top_level_windows,
    window_class, window_title, windows_over,
};
#[cfg(test)]
use process::ascii_name;
pub(crate) use process::{
    command_line, exe_app, exe_description, exe_file, exe_path, exe_version_hint, file_description,
    is_elevated, process_aumid, process_memory,
};
pub(crate) use state::{
    Show, is_fullscreen, is_iconic, is_private, is_visible, is_window, is_zoomed, post_close,
    private_at, private_in_front, show,
};

/// Длина стекового буфера под имя файла в ASCII.
const NAME_CAP: usize = 64;

/// Дескриптор Win32, который закрывается при выходе из области видимости.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от системы и принадлежит только этой обёртке;
        // закрывается ровно один раз. Ошибку закрытия сделать нечем, её игнорируем.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Дескриптор окна как число (`HWND` — указатель, переносим через `usize`).
pub(crate) fn hwnd_to_u64(h: HWND) -> u64 {
    h.0 as usize as u64
}

/// Число обратно в дескриптор окна.
pub(crate) fn u64_to_hwnd(h: u64) -> HWND {
    // Дескриптор пришёл из `hwnd_to_u64`; при невозможном значении берём null — `IsWindow` скажет «нет».
    HWND(usize::try_from(h).unwrap_or(0) as *mut core::ffi::c_void)
}

/// Окно скрыто DWM (`DWMWA_CLOAKED`): спящая UWP-рамка или окно другого рабочего стола.
pub(super) fn is_cloaked(hwnd: HWND) -> bool {
    use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut cloaked = 0u32;
    // SAFETY: буфер — живой `u32` ровно того размера, что передан; дескриптор любой.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            u32::try_from(size_of::<u32>()).unwrap_or(4),
        )
    };
    ok.is_ok() && cloaked != 0
}

#[cfg(test)]
mod tests;
