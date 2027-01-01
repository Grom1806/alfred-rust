//! Формула и адрес, разобранные на куски: ссылки, числа, строки в кавычках и всё остальное.

use crate::table::number;

/// Ссылка на ячейку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellRef {
    pub(crate) col: u32,
    pub(crate) row: u32,
    pub(crate) fixed_col: bool,
    pub(crate) fixed_row: bool,
}

/// Кусок формулы.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Bit<'a> {
    /// Знаки и имена функций как есть.
    Raw(&'a str),
    /// Одна ячейка.
    Cell(CellRef),
    /// Диапазон.
    Span(CellRef, CellRef),
    /// Число.
    Number(&'a str),
    /// Текст в кавычках, без них.
    Quoted(&'a str),
}

/// Ссылка в начале строки и её длина.
fn cell(text: &str) -> Option<(CellRef, usize)> {
    let b = text.as_bytes();
    let mut at = 0;
    let fixed_col = b.first() == Some(&b'$');
    at += usize::from(fixed_col);
    let start = at;
    while b.get(at).is_some_and(u8::is_ascii_uppercase) {
        at += 1;
    }
    let col = number(&text[start..at])?;
    let fixed_row = b.get(at) == Some(&b'$');
    at += usize::from(fixed_row);
    let start = at;
    while b.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    let row = text[start..at].parse().ok().filter(|r| *r > 0)?;
    // `LOG10(` и имена вроде `Q1_итог` не ссылки.
    let goes_on = text[at..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '(' | '.' | '!'));
    (!goes_on).then_some((
        CellRef {
            col,
            row,
            fixed_col,
            fixed_row,
        },
        at,
    ))
}

/// Адрес целиком: ячейка или диапазон.
pub(crate) fn address(text: &str) -> Option<(CellRef, Option<CellRef>)> {
    let (from, n) = cell(text)?;
    match text[n..].strip_prefix(':') {
        None => text[n..].is_empty().then_some((from, None)),
        Some(rest) => {
            let (to, n) = cell(rest)?;
            rest[n..].is_empty().then_some((from, Some(to)))
        }
    }
}

/// Куски формулы. `None`: другой лист, целый столбец, фигурные скобки или незакрытая кавычка.
pub(crate) fn bits(text: &str) -> Option<Vec<Bit<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if c == '"' {
            let end = rest[1..].find('"')?;
            out.push(Bit::Quoted(&rest[1..=end]));
            at += end + 2;
            // Удвоенная кавычка внутри текста: таких слов из просьбы не бывает.
            if text[at..].starts_with('"') {
                return None;
            }
        } else if matches!(c, '!' | '{' | '}' | '[' | ']' | '\'' | '#' | '@') {
            return None;
        } else if c == '$' || c.is_ascii_uppercase() {
            if let Some((from, n)) = cell(rest) {
                if let Some(more) = rest[n..].strip_prefix(':') {
                    let (to, m) = cell(more)?;
                    out.push(Bit::Span(from, to));
                    at += n + 1 + m;
                } else {
                    out.push(Bit::Cell(from));
                    at += n;
                }
            } else {
                let n = rest
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.')))
                    .unwrap_or(rest.len());
                // Имя идёт только со скобкой, кроме логических: именованный диапазон чужой.
                let name = rest.get(..n).filter(|w| !w.is_empty())?;
                if !(rest[n..].starts_with('(') || matches!(name, "TRUE" | "FALSE")) {
                    return None;
                }
                out.push(Bit::Raw(name));
                at += n;
            }
        } else if c.is_ascii_digit() {
            let n = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            out.push(Bit::Number(&rest[..n]));
            at += n;
        } else if c.is_alphabetic() {
            return None;
        } else {
            out.push(Bit::Raw(&rest[..c.len_utf8()]));
            at += c.len_utf8();
        }
    }
    Some(out)
}
