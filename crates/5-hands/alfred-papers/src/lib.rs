//! Текст документов с диска: Word, Excel, `PowerPoint` и обычные текстовые файлы.
//!
//! Здесь только байты на входе: файл открывает тот, кто позвал. Документ бывает битым или нарочно
//! испорченным, поэтому читается он в отдельном процессе вместе с PDF: упадёт или повиснет тот, а
//! не Альфред, и память вернётся сразу.
//!
//! Ещё здесь дата съёмки снимка ([`taken`]), значение рядом с подписью ([`pull`]) и новая книга из
//! готовых строк ([`table`]): писать её на диск тоже дело того, кто позвал.
//!
//! Текст документа чужой: в ошибках и журнале его нет.

mod office;
mod plain;
mod pull;
mod sheet;
mod table;
mod taken;
mod xml;

pub use plain::{head, plain_text, replaced, tail};
pub use pull::{Pulled, pull};
use serde::{Deserialize, Serialize};
pub use table::table;
pub use taken::{Taken, taken};

/// Больше этого текста из одного документа не берётся.
const MAX_CHARS: usize = 3_000_000;
/// Столько слайдов или листов читается.
const MAX_PARTS: usize = 1000;
/// Одна часть документа не больше этого после распаковки.
const MAX_PART: u64 = 64 * 1024 * 1024;

/// Архив: так устроены документы Office с 2007 года.
const ZIP: &[u8] = b"PK\x03\x04";
/// Обёртка прежних документов Office и тех, что закрыты паролем.
const OLE: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

/// Документы Office, которые мы читаем.
const OFFICE: &[&str] = &[
    "docx", "docm", "dotx", "xlsx", "xlsm", "xltx", "xlsb", "xls", "ods", "pptx", "pptm", "ppsx",
];
/// Файлы, которые и так состоят из текста.
const TEXT: &[&str] = &[
    "txt", "md", "csv", "tsv", "log", "json", "xml", "yaml", "yml", "toml", "ini", "cfg", "srt",
    "vtt", "tex", "sql", "rs", "py", "js", "ts", "c", "cpp", "h", "java", "go", "cs", "css", "sh",
    "ps1",
];

/// На что делится документ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Unit {
    /// Ни на что: весь текст одним куском.
    #[default]
    Whole,
    /// На страницы.
    Page,
    /// На листы книги.
    Sheet,
    /// На слайды.
    Slide,
}

/// Текст документа.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Paper {
    /// На что он делится.
    pub unit: Unit,
    /// Текст каждой части по порядку; у страницы-картинки он пустой.
    pub parts: Vec<String>,
    /// Имена листов книги; у остальных пусто.
    pub names: Vec<String>,
    /// Прочитано не всё: документ длиннее предела.
    pub cut: bool,
}

/// Почему не вышло. Имён и текста документа здесь нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PaperError {
    /// Такие файлы мы не читаем.
    #[error("не документ")]
    Unknown,
    /// Word или `PowerPoint` до 2007 года.
    #[error("старый формат")]
    Old,
    /// Нужен пароль.
    #[error("защищён паролем")]
    Locked,
    /// Файл повреждён или устроен непонятно.
    #[error("файл повреждён")]
    Broken,
    /// Больше предела.
    #[error("слишком большой")]
    TooBig,
}

/// Читаем ли мы файлы с таким расширением; регистр не важен.
#[must_use]
pub fn readable(ext: &str) -> bool {
    let own = |list: &[&str]| list.iter().any(|e| ext.eq_ignore_ascii_case(e));
    own(OFFICE) || own(TEXT)
}

/// Прочитать текст. Что это за документ, говорят первые байты: имя бывает и чужое.
pub fn read(bytes: &[u8], ext: &str) -> Result<Paper, PaperError> {
    let mut paper = if bytes.starts_with(ZIP) {
        office::read(bytes)?
    } else if bytes.starts_with(OLE) {
        wrapped(bytes)?
    } else if TEXT.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        plain::read(bytes)?
    } else {
        return Err(PaperError::Unknown);
    };
    paper.fit(MAX_CHARS);
    Ok(paper)
}

/// То же, если это простой текст: разбирать в нём нечего. `None`: под таким именем что-то другое.
#[must_use]
pub fn simple(bytes: &[u8], ext: &str) -> Option<Paper> {
    let known = [ZIP, OLE, b"%PDF-"]
        .iter()
        .any(|start| bytes.starts_with(start));
    let text = !known && TEXT.iter().any(|e| ext.eq_ignore_ascii_case(e));
    text.then(|| read(bytes, ext).ok()).flatten()
}

/// Прежний формат: книги Excel читаются, документ под паролем называет себя сам.
fn wrapped(bytes: &[u8]) -> Result<Paper, PaperError> {
    // Имена внутри обёртки записаны по два байта на букву.
    let holds = |name: &str| {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.windows(name.len()).any(|w| w == name)
    };
    if holds("EncryptedPackage") {
        return Err(PaperError::Locked);
    }
    if holds("Workbook") || holds("Book") {
        return sheet::read(bytes);
    }
    Err(PaperError::Old)
}

impl Paper {
    fn whole(text: String) -> Self {
        Self {
            parts: vec![text],
            ..Self::default()
        }
    }

    /// Оставить не больше `left` знаков.
    fn fit(&mut self, mut left: usize) {
        for at in 0..self.parts.len() {
            let len = self.parts[at].chars().count();
            if len > left {
                self.parts[at] = self.parts[at].chars().take(left).collect();
                self.parts.truncate(at + 1);
                self.cut = true;
                return;
            }
            left -= len;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
