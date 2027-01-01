//! Обычный текст: в какой кодировке он записан, видно по нему самому.

use encoding_rs::{Encoding, WINDOWS_1251, WINDOWS_1252};

use crate::{Paper, PaperError};

/// Текст файла; переводы строк приведены к одному виду.
pub(crate) fn read(bytes: &[u8]) -> Result<Paper, PaperError> {
    let text = if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        encoding.decode(bytes).0
    } else if bytes.contains(&0) {
        // Программа или картинка под чужим именем.
        return Err(PaperError::Unknown);
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        text.into()
    } else {
        one_byte(bytes).decode(bytes).0
    };
    Ok(Paper::whole(text.replace("\r\n", "\n").replace('\r', "\n")))
}

/// Байты, которые допишут `text` в конец файла `bytes` так, как он записан: та же кодировка, те же
/// концы строк. `None`: это не текст или таких букв в его кодировке нет.
#[must_use]
pub fn tail(bytes: &[u8], text: &str) -> Option<Vec<u8>> {
    let was = read(bytes).ok()?.parts.concat();
    let end = line_end(bytes, &was);
    let text = text.trim_end_matches('\n').replace('\n', end);
    let whole = if was.is_empty() || was.ends_with('\n') {
        text + end
    } else {
        format!("{end}{text}")
    };
    encoded(bytes, &whole)
}

/// То же для начала файла: сколько байт метки кодировки остаётся впереди и что вставить за ними.
#[must_use]
pub fn head(bytes: &[u8], text: &str) -> Option<(usize, Vec<u8>)> {
    let was = read(bytes).ok()?.parts.concat();
    let end = line_end(bytes, &was);
    let text = text.trim_end_matches('\n').replace('\n', end) + end;
    let at = Encoding::for_bom(bytes).map_or(0, |(_, len)| len);
    Some((at, encoded(bytes, &text)?))
}

/// Файл `bytes`, в котором вместо прежнего текста `text`: метка, кодировка, концы строк и конец файла
/// прежние. `None`: это не текст или таких букв в его кодировке нет.
#[must_use]
pub fn replaced(bytes: &[u8], text: &str) -> Option<Vec<u8>> {
    let was = plain_text(bytes)?;
    let end = line_end(bytes, &was);
    let last = if was.ends_with('\n') { end } else { "" };
    let at = Encoding::for_bom(bytes).map_or(0, |(_, len)| len);
    let text = text.replace("\r\n", "\n");
    let text = text.trim_end_matches('\n').replace('\n', end) + last;
    Some([&bytes[..at], &encoded(bytes, &text)?].concat())
}

/// Текст файла целиком, как его прочитали бы для мозга.
#[must_use]
pub fn plain_text(bytes: &[u8]) -> Option<String> {
    Some(read(bytes).ok()?.parts.concat())
}

/// Чем в файле `bytes` с текстом `was` кончаются строки.
fn line_end(bytes: &[u8], was: &str) -> &'static str {
    let has = |end: &str| encoded(bytes, end).is_some_and(|e| holds(bytes, &e));
    if !was.contains('\n') || has("\r\n") {
        "\r\n"
    } else if has("\n") {
        "\n"
    } else {
        "\r"
    }
}

/// Есть ли в файле такой конец строки; в двух байтах на букву он стоит на чётном месте.
fn holds(bytes: &[u8], end: &[u8]) -> bool {
    let wide = matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]);
    (bytes.windows(end.len()).step_by(if wide { 2 } else { 1 })).any(|w| w == end)
}

/// `text` в кодировке файла `bytes`.
fn encoded(bytes: &[u8], text: &str) -> Option<Vec<u8>> {
    let wide = |order: fn(u16) -> [u8; 2]| {
        let whole = bytes.len().is_multiple_of(2);
        whole.then(|| text.encode_utf16().flat_map(order).collect())
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::to_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::to_be_bytes),
        _ if std::str::from_utf8(bytes).is_ok() => Some(text.as_bytes().to_vec()),
        _ => {
            let (out, _, lost) = one_byte(bytes).encode(text);
            (!lost).then(|| out.into_owned())
        }
    }
}

/// Прежние кодировки Windows: в русском тексте почти все буквы вне ASCII, в немецком только редкие.
fn one_byte(bytes: &[u8]) -> &'static Encoding {
    let high = bytes.iter().filter(|b| **b >= 0xC0).count();
    let latin = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    if high > latin / 2 {
        WINDOWS_1251
    } else {
        WINDOWS_1252
    }
}
