//! Двоичный перевод Qt (`.qm`): только переведённые строки. Формат по `qtranslator.cpp`: 16 байт
//! подписи, затем блоки «метка, длина u32 BE, тело»; в блоке сообщений записи из полей, текст
//! перевода в UTF-16 BE. Файл чужой: любая нестыковка обрывает разбор, уже прочитанное остаётся.
//! Блок зависимостей не читается нарочно: он называет другие файлы, а путей из файла мы не берём.

const MAGIC: [u8; 16] = [
    0x3c, 0xb8, 0x64, 0x18, 0xca, 0xef, 0x9c, 0x95, 0xcd, 0x21, 0x1c, 0xbf, 0x60, 0xa1, 0xbd, 0xdd,
];
const MESSAGES: u8 = 0x69;
const END: u8 = 1;
const TRANSLATION: u8 = 3;
const OBSOLETE: u8 = 5;
const SOURCE: u8 = 6;
const CONTEXT: u8 = 7;
const COMMENT: u8 = 8;
/// Так `QDataStream` пишет пустую (null) строку.
const NULL: u32 = u32::MAX;
/// Перевод длиннее этого (в байтах) заведомо не подпись: не раскодируем и не выделяем память.
const MAX_TEXT: usize = 512;

/// Отрезать `n` байт от начала; `None` — файл обрезан или длина врёт.
fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, tail) = rest.split_at_checked(n)?;
    *rest = tail;
    Some(head)
}

fn byte(rest: &mut &[u8]) -> Option<u8> {
    take(rest, 1).map(|b| b[0])
}

fn word(rest: &mut &[u8]) -> Option<u32> {
    take(rest, 4)?.try_into().ok().map(u32::from_be_bytes)
}

/// Поле с длиной впереди.
fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    match word(rest)? {
        NULL => Some(&[]),
        n => take(rest, usize::try_from(n).ok()?),
    }
}

/// Отдать в `each` все переводы из файла. Не `.qm` — ничего.
pub(crate) fn translations(bytes: &[u8], each: &mut impl FnMut(&str)) {
    let Some(mut rest) = bytes.strip_prefix(&MAGIC) else {
        return;
    };
    while let (Some(tag), Some(body)) = (byte(&mut rest), field(&mut rest)) {
        if tag == MESSAGES && messages(body, each).is_none() {
            return;
        }
    }
}

/// Поля всех записей подряд; `None` — незнакомая метка или обрыв.
fn messages(mut rest: &[u8], each: &mut impl FnMut(&str)) -> Option<()> {
    while !rest.is_empty() {
        match byte(&mut rest)? {
            END => {}
            TRANSLATION => {
                let raw = field(&mut rest)?;
                if raw.len() <= MAX_TEXT && raw.len().is_multiple_of(2) {
                    let pairs = raw.as_chunks::<2>().0;
                    let units = pairs.iter().map(|p| u16::from_be_bytes(*p));
                    if let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>() {
                        each(&text);
                    }
                }
            }
            SOURCE | CONTEXT | COMMENT => {
                field(&mut rest)?;
            }
            OBSOLETE => {
                take(&mut rest, 4)?;
            }
            _ => return None,
        }
    }
    Some(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Маленький `.qm`: по записи «исходная строка + перевод» на каждый текст.
    pub(crate) fn file(texts: &[&str]) -> Vec<u8> {
        let mut body = Vec::new();
        for text in texts {
            let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            for (tag, value) in [(TRANSLATION, utf16.as_slice()), (SOURCE, b"src")] {
                body.push(tag);
                body.extend(u32::try_from(value.len()).unwrap_or(0).to_be_bytes());
                body.extend(value);
            }
            body.push(END);
        }
        let mut out = MAGIC.to_vec();
        out.push(MESSAGES);
        out.extend(u32::try_from(body.len()).unwrap_or(0).to_be_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn truncated_or_lying_files_do_not_panic() {
        let good = file(&["Открыть", "Save"]);
        for len in 0..good.len() {
            translations(&good[..len], &mut |_| {});
        }
        let mut lying = good.clone();
        lying[17..21].copy_from_slice(&(u32::MAX - 1).to_be_bytes());
        let mut seen = 0;
        translations(&lying, &mut |_| seen += 1);
        assert_eq!(seen, 0);
        translations(&good, &mut |_| seen += 1);
        assert_eq!(seen, 2);
    }
}
