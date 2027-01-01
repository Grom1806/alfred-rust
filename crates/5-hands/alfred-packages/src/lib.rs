//! Программы по имени через `winget`, каталог Microsoft: поставить новую, удалить стоящую.
//!
//! [`find`] только ищет. [`install`] ставит ровно тот пакет, о котором спросили хозяина: по номеру
//! и источнику, а не по имени. Слова хозяина и номер идут отдельными аргументами, оболочки между
//! нами и `winget` нет. Итог установки берётся из кода выхода, а не из текста: текст переведён.

mod choose;
mod remove;
mod table;
mod winget;

pub use choose::{Choice, already};
pub use remove::{pick, remove};
pub use table::is_id;
pub use winget::{Ended, find, install};

/// Почему не вышло.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PackError {
    /// `winget` на этом компьютере нет.
    #[error("winget не установлен")]
    Absent,
    /// Не ответил в срок.
    #[error("каталог программ не ответил вовремя")]
    Slow,
    /// Хозяин остановил.
    #[error("остановлено")]
    Cancelled,
    /// До каталога не достучались или он отказал.
    #[error("каталог программ не открылся, проверьте интернет")]
    Closed,
}
