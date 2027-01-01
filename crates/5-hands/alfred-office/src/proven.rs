//! Простой столбец-произведение, итог которого код доказывает сам: второй раз мозг спрашивать
//! незачем. Всё, что хоть чем-то сложнее, сверяет мозг.

use crate::ops::{App, Cell, Op, cell_ref, parse_reply};

/// Слова, которыми просят о таком столбце. Любое другое слово это, может быть, второе дело.
const DEED: [&str; 11] = [
    "добавь",
    "добавить",
    "сделай",
    "сделать",
    "создай",
    "умножь",
    "умножить",
    "посчитай",
    "рассчитай",
    "пожалуйста",
    "новый",
];
const PLACE: [&str; 6] = [
    "столбец",
    "столбик",
    "колонку",
    "колонка",
    "новую",
    "формулой",
];
const LINK: [&str; 7] = ["на", "с", "со", "по", "где", "это", "как"];

/// Таблица из карты листа: столбцы, строка шапки, первая и последняя строки данных.
struct Table {
    left: u32,
    right: u32,
    head: u32,
    first: u32,
    last: u32,
    headers: Vec<String>,
}

/// Таблица, если на листе она одна.
fn only_table(map: &str) -> Option<Table> {
    let mut lines = map.lines().skip_while(|l| !l.starts_with("TABLE "));
    let line = lines.next()?.strip_prefix("TABLE ")?.strip_suffix('.')?;
    let (corners, rest) = line.split_once(", header in row ")?;
    let (head, rows) = rest.split_once(", data rows ")?;
    let (from, to) = corners.split_once(':')?;
    let (first, last) = rows.split_once('-')?;
    let mut headers = Vec::new();
    for line in lines {
        if line.starts_with("TABLE ") {
            return None;
        }
        if let Some((column, rest)) = line.split_once(" \"")
            && !column.is_empty()
            && column.bytes().all(|b| b.is_ascii_uppercase())
        {
            headers.push(rest.split_once('"')?.0.to_lowercase());
        }
    }
    let table = Table {
        left: cell_ref(from)?.0,
        right: cell_ref(to)?.0,
        head: head.parse().ok()?,
        first: first.parse().ok()?,
        last: last.parse().ok()?,
        headers,
    };
    let width = usize::try_from(table.right.checked_sub(table.left)? + 1).ok()?;
    (width == table.headers.len()).then_some(table)
}

/// Слово просьбы это название столбца в другом падеже: «цену», «цены» и «Цена».
fn names(word: &str, header: &str) -> bool {
    let len = header.chars().count();
    let same = word
        .chars()
        .zip(header.chars())
        .take_while(|(a, b)| a == b)
        .count();
    len >= 3 && same >= 3.max(len.saturating_sub(2)) && word.chars().count() <= len + 2
}

/// Столбцы, которые перемножает формула первой строки данных: `=B2*C2`.
fn product(formula: &str, first: u32) -> Option<Vec<u32>> {
    let columns: Vec<u32> = formula
        .strip_prefix('=')?
        .split('*')
        .map(|part| cell_ref(part.trim()).filter(|c| c.1 == first).map(|c| c.0))
        .collect::<Option<_>>()?;
    (columns.len() >= 2).then_some(columns)
}

/// Просили ровно столбец-произведение названных столбцов, и мозг сделал ровно его: новый
/// столбец сразу за таблицей, формула во всех строках данных. Что операции легли и ошибок в
/// ячейках нет, проверяет само исполнение. `before` — карта листа до дела.
#[must_use]
pub fn proven_column(request: &str, before: &str, reply: &str) -> bool {
    let check = || -> Option<bool> {
        let table = only_table(before)?;
        let (mut title, mut fill) = (None, None);
        for op in parse_reply(App::Excel, reply).ok()?.ops {
            match op {
                Op::OnSheet {}
                | Op::CellStyle { .. }
                | Op::NumberFormat { .. }
                | Op::Autofit { .. } => {}
                Op::Range {
                    at,
                    values,
                    replace: false,
                    ..
                } if title.is_none() => match values.as_slice() {
                    [row] => match row.as_slice() {
                        [Cell::Text(text)] if !text.starts_with('=') => {
                            title = Some((cell_ref(&at)?, text.to_lowercase()));
                        }
                        _ => return None,
                    },
                    _ => return None,
                },
                Op::Fill {
                    range,
                    formula,
                    replace: false,
                } if fill.is_none() => {
                    let (from, to) = range.split_once(':')?;
                    fill = Some((cell_ref(from)?, cell_ref(to)?, formula));
                }
                _ => return None,
            }
        }
        let (at, title) = title?;
        let (from, to, formula) = fill?;
        let next = table.right + 1;
        let used = product(&formula, table.first)?;
        let placed = at == (next, table.head)
            && from == (next, table.first)
            && to == (next, table.last)
            && used.iter().all(|c| (table.left..=table.right).contains(c));
        let mut named = Vec::new();
        for word in request
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            let word = word.to_lowercase();
            let mut columns = (table.left..)
                .zip(&table.headers)
                .filter(|(_, h)| names(&word, h));
            if let Some((column, _)) = columns.next() {
                if columns.next().is_some() {
                    return None;
                }
                named.push(column);
            } else if !(DEED.contains(&word.as_str())
                || PLACE.contains(&word.as_str())
                || LINK.contains(&word.as_str())
                || title.split_whitespace().any(|t| t == word))
            {
                return None;
            }
        }
        named.sort_unstable();
        let mut used = used;
        used.sort_unstable();
        Some(placed && named == used)
    };
    check().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::proven_column;

    const MAP: &str = "Sheet:\nTABLE A1:C10, header in row 1, data rows 2-10.\nColumns:\nA \"Товар\" \
                       text; filled 9/9\nB \"Цена\" number; filled 9/9\nC \"Количество\" number\nRows:\n2: Ручка | 45 | 10";

    fn reply(range: &str, formula: &str, more: &str) -> String {
        format!(
            r#"{{"name":"Сумма","ops":[{{"op":"on_sheet"}},{{"op":"range","at":"D1","values":[["Сумма"]],"bold":true}},{{"op":"fill","range":"{range}","formula":"{formula}"}}{more}]}}"#
        )
    }

    #[test]
    fn only_a_plain_product_of_the_named_columns_is_proven_by_code() {
        let plain = "Добавь столбец сумма: цена на количество";
        let good = reply("D2:D10", "=B2*C2", "");
        assert!(proven_column(plain, MAP, &good));
        // Просили больше или другое: сверяет мозг.
        for phrase in [
            "Добавь столбец сумма: цена на количество и построй диаграмму",
            "Добавь столбец сумма: цена на количество со скидкой 10%",
            "Добавь столбец сумма: цена плюс количество",
            "Добавь столбец сумма: цена",
            "Добавь столбец сумма",
            "Посчитай цену на количество внизу",
        ] {
            assert!(!proven_column(phrase, MAP, &good), "{phrase}");
        }
        // Сделано не всё или не там.
        for wrong in [
            reply("D2:D9", "=B2*C2", ""),
            reply("D2:D10", "=B3*C3", ""),
            reply("D2:D10", "=B2+C2", ""),
            reply("D2:D10", "=B2*B2", ""),
            reply("E2:E10", "=B2*C2", ""),
            reply(
                "D2:D10",
                "=B2*C2",
                r#",{"op":"fill","range":"E2:E10","formula":"=B2"}"#,
            ),
        ] {
            assert!(!proven_column(plain, MAP, &wrong), "{wrong}");
        }
        let two = format!("{MAP}\nTABLE F1:G3, header in row 1, data rows 2-3.\nColumns:");
        assert!(!proven_column(plain, &two, &good));
    }
}
