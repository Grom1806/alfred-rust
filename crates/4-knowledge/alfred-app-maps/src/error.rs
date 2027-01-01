use alfred_desktop::DesktopError;
use thiserror::Error;

/// Ошибки карт. Без текстов программ и путей: они идут в журнал.
#[derive(Debug, Error)]
pub enum MapError {
    /// Снимок окна не получился.
    #[error("снимок окна: {0}")]
    Snapshot(#[from] DesktopError),
    /// Диск отказал.
    #[error("диск: {0:?}")]
    Io(std::io::ErrorKind),
    /// Файл карты испорчен.
    #[error("файл карты испорчен")]
    Corrupt,
    /// Другое изучение ещё идёт: меню раскрывает кто-то один.
    #[error("изучение уже идёт")]
    Busy,
    /// Карта не помещается в предел размера даже после усечения.
    #[error("карта слишком велика")]
    TooLarge,
}
