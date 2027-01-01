//! Windows: окна, видеокарта, буквы, звук. Единственное место крейта с `unsafe`.
//!
//! Наружу отсюда выходят только безопасные типы: каждый ресурс закрывается сам, когда его
//! отпускают, а ошибка называет, на чём споткнулись.

#![allow(unsafe_code)]

mod answer;
mod badge;
mod bell;
mod clip;
mod files;
mod gpu;
mod grains;
mod letters;
mod moment;
mod session;
mod sheet;
mod shift;
mod sound;
mod veil;
mod window;

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::w;

pub(crate) use answer::{Event, Shape, events};
pub(crate) use bell::{Bell, Turn, pump, wait};
pub(crate) use clip::{read as read_clip, write as write_clip};
pub(crate) use files::pick;
pub(crate) use gpu::Gpu;
pub(crate) use letters::Scribe;
pub(crate) use moment::offset;
pub(crate) use session::Session;
pub(crate) use sheet::Sheet;
pub(crate) use sound::{Meter, Sound};
pub(crate) use veil::{Trim, Veil};
pub(crate) use window::{Window, cursor, is_calm, is_full_in_front};

/// Что не получилось.
#[derive(Debug, thiserror::Error)]
#[error("{what}: {source}")]
pub(crate) struct SysError {
    /// На чём споткнулись.
    what: &'static str,
    source: windows::core::Error,
}

pub(crate) type Result<T, E = SysError> = std::result::Result<T, E>;

/// Разрешение звать части Windows в этом потоке; кончается вместе с ним.
pub(crate) struct Com(bool);

impl Com {
    /// Для потока, который считает.
    fn open() -> Self {
        // SAFETY: пара к этому вызову в `Drop` и только при успехе.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }

    /// Для потока с окнами.
    fn window() -> Self {
        let how = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        // SAFETY: то же самое.
        Self(unsafe { CoInitializeEx(None, how) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: пара к удачному `CoInitializeEx` этого же потока.
            unsafe { CoUninitialize() };
        }
    }
}

/// Подготовить программу к окнам: буквы чёткие на любом масштабе, а на панели задач и у регулятора
/// громкости она называется Альфредом. Отказ не мешает работать дальше.
pub(crate) fn prepare() -> Com {
    // SAFETY: оба вызова меняют только свою программу и делаются до первого окна.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Alfred.Panes"));
    }
    Com::window()
}

/// Назвать шаг, на котором случилась ошибка.
trait What<T> {
    fn what(self, what: &'static str) -> Result<T>;
}

impl<T> What<T> for windows::core::Result<T> {
    fn what(self, what: &'static str) -> Result<T> {
        self.map_err(|source| SysError { what, source })
    }
}

impl<T> What<T> for Option<T> {
    /// Windows сказала «готово», но ничего не дала. Такого быть не должно, но это не повод падать.
    fn what(self, what: &'static str) -> Result<T> {
        self.ok_or_else(|| SysError {
            what,
            source: windows::core::Error::from(windows::Win32::Foundation::E_POINTER),
        })
    }
}
