//! Windows: окно поверх экрана, видеокарта, буквы. Единственное место крейта с `unsafe`.
//!
//! Наружу отсюда выходят только безопасные типы: каждый ресурс закрывается сам, когда его
//! отпускают, а ошибка называет, на чём споткнулись.

#![allow(unsafe_code)]

mod desk;
mod equation;
mod gpu;
mod icon;
mod letters;
mod measure;
mod notes;
mod painter;
mod pen;
mod rows;
mod sheets;
mod shot;
mod stopwatch;
mod surface;
mod window;

pub(crate) use desk::{
    Guest, Screen, is_owner_busy, screen_in_use, screen_under, screens, see_real_dots, window_at,
};
pub(crate) use gpu::Gpu;
pub(crate) use icon::icon;
pub(crate) use letters::{Letters, Paper, Scribe};
pub(crate) use measure::{Load, load};
pub(crate) use painter::Painter;
pub(crate) use shot::save;
pub(crate) use stopwatch::Stopwatch;
pub(crate) use surface::Surface;
pub(crate) use window::{Bell, Event, Overlay, Touch, cursor, events, wait};

/// Что не получилось.
#[derive(Debug, thiserror::Error)]
#[error("{what}: {source}")]
pub struct SysError {
    /// На чём споткнулись.
    what: &'static str,
    source: windows::core::Error,
}

type Result<T, E = SysError> = std::result::Result<T, E>;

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
