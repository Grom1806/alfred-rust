//! Текст с картинки окна встроенным OCR Windows: строки и слова с рамками.
//! Всё локально, без модели и без сети.

#[cfg(any(windows, test))]
mod fit;
mod merge;
mod types;
#[cfg(windows)]
mod winocr;

pub use merge::merge;
pub use types::{OcrError, OcrLine, OcrResult, OcrWord, Rect};
#[cfg(windows)]
pub use winocr::{available_languages, recognize, recognize_bgra};
