//! Системные настройки Windows без интерфейса: тема, курсор, шрифт, мышь, обои, громкость.
//!
//! Правила: пишем только в HKCU (без администратора) и только по белому списку `allow`;
//! перед записью запоминаем прежнее значение, после записи читаем обратно и сверяем;
//! каждое применение возвращает запись отката (`Undo`), её можно сохранить как JSON.
//! Не Windows — везде `SystemError::Unavailable`. В ход подключено через типаж `SystemSettings` исполнителя (`alfred-exec`).
//! Подробности и ссылки на документацию: `docs/SYSTEM-SETTINGS.md`.

pub mod allow;
mod error;
mod setting;
#[cfg(any(windows, test))]
mod sound;

#[cfg(any(windows, test))]
mod ops;
#[cfg(windows)]
mod sys;

pub use error::{SHORTER, SystemError};
pub use setting::{Applied, CursorKind, Kind, Setting, SettingValue, Undo};

/// Читает текущее значение настройки.
pub fn read(kind: Kind) -> Result<SettingValue, SystemError> {
    #[cfg(windows)]
    {
        ops::read(&sys::WinOs, kind)
    }
    #[cfg(not(windows))]
    {
        let _ = kind;
        Err(SystemError::Unavailable)
    }
}

/// Применяет настройку, проверяет чтением, возвращает прежнее значение и запись отката.
pub fn apply(setting: &Setting) -> Result<Applied, SystemError> {
    setting.validate()?;
    #[cfg(windows)]
    {
        ops::apply(&sys::WinOs, setting)
    }
    #[cfg(not(windows))]
    {
        Err(SystemError::Unavailable)
    }
}

/// «Верни как было»: возвращает значение из записи отката.
pub fn undo(record: &Undo) -> Result<Applied, SystemError> {
    #[cfg(windows)]
    {
        ops::undo(&sys::WinOs, record)
    }
    #[cfg(not(windows))]
    {
        let _ = record;
        Err(SystemError::Unavailable)
    }
}

#[cfg(test)]
mod tests;
