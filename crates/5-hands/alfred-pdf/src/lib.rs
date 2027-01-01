//! PDF: прочитать текст по страницам, собрать файлы и фотографии в один, отобрать страницы.
//!
//! Здесь только байты на входе и на выходе: исходный файл открывается на чтение, а новый пишет
//! тот, кто позвал. PDF бывает битым или нарочно испорченным, поэтому работа идёт в отдельном
//! процессе ([`worker`]): упадёт или повиснет он, а не Альфред, и память вернётся сразу. Там же
//! читаются Word, Excel, `PowerPoint` и обычный текст ([`alfred_papers`]).
//!
//! Текст документа чужой: в ошибках и журнале его нет.

mod book;
mod photo;
mod spec;
mod text;
pub mod worker;

pub use alfred_papers::{
    Paper, Pulled, Taken, Unit, head, plain_text, pull, replaced, table, tail,
};
pub use spec::PageSpec;
pub use worker::{Answer, Job};

use alfred_papers::PaperError;
use serde::{Deserialize, Serialize};

/// Больше этого файлы не берутся: столько же памяти нужно, чтобы их держать.
pub const MAX_BYTES: u64 = 300 * 1024 * 1024;
/// Столько страниц бывает в новом файле.
pub const MAX_PAGES: usize = 5000;
/// Один сжатый кусок файла не больше этого после распаковки.
const MAX_STREAM: usize = 64 * 1024 * 1024;

/// Почему с PDF не вышло. Имён и текста документа здесь нет.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum PdfError {
    /// Файл не PDF и не картинка, которую мы умеем.
    #[error("не PDF, не JPG и не PNG")]
    Unknown,
    /// Файл повреждён или устроен непонятно.
    #[error("файл повреждён")]
    Broken,
    /// Нужен пароль.
    #[error("защищён паролем")]
    Locked,
    /// Word или `PowerPoint` до 2007 года.
    #[error("старый формат")]
    Old,
    /// Читать можно, а собирать из него новое владелец файла запретил.
    #[error("защищён от изменений")]
    Guarded,
    /// Файл или число страниц больше предела.
    #[error("слишком большой")]
    TooBig,
    /// Таких страниц в файле нет; число - сколько их всего.
    #[error("таких страниц нет, всего {0}")]
    NoSuchPages(usize),
    /// Файл не открылся на чтение.
    #[error("не открылся")]
    Unreadable,
    /// Отдельный процесс не ответил вовремя или упал.
    #[error("чтение не закончилось")]
    Failed,
}

impl From<PaperError> for PdfError {
    fn from(e: PaperError) -> Self {
        match e {
            PaperError::Unknown => Self::Unknown,
            PaperError::Old => Self::Old,
            PaperError::Locked => Self::Locked,
            PaperError::Broken => Self::Broken,
            PaperError::TooBig => Self::TooBig,
        }
    }
}

/// Читаем ли мы текст файлов с таким расширением; регистр не важен.
#[must_use]
pub fn readable(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("pdf") || alfred_papers::readable(ext)
}

pub use book::{join, pick};
pub use text::read;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
