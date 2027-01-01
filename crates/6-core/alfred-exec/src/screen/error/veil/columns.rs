//! Пароли в таблице документа: ячейки под подписью «Пароль» и рядом с ней. Подпись остаётся.

use super::{HIDDEN, SECRETS};

/// Чем разделены ячейки: первым так пишутся листы и таблицы документов, остальное это csv.
const SPLIT: &[&str] = &[" | ", "\t", ";", ","];
/// Подписи, которые секретом считаются только целиком.
const WHOLE: &[&str] = &["pass", "pin", "пин", "пин-код", "cvv", "cvc"];
/// Длиннее подписи столбца не бывает: это уже фраза о пароле.
const LABEL: usize = 24;

/// Таблица, в которой есть столбец с паролями.
struct Table {
    split: &'static str,
    /// Номера этих столбцов и их подписи.
    at: Vec<(usize, String)>,
    /// Сколько всего столбцов.
    width: usize,
}

impl Table {
    /// «Пароль | qwerty»: подпись слева, сам пароль справа от неё.
    fn pair(&self) -> bool {
        matches!(&*self.at, [(0, _)]) && self.width == 2
    }

    /// Пароль ли в ячейке. Слово «пароль» бывает и в нём самом («Password1»), поэтому подписью
    /// остаётся только та же подпись, а в списке пар любая без цифр.
    fn holds(&self, i: usize, cell: &str) -> bool {
        let name = self
            .at
            .iter()
            .find(|(at, _)| *at == i)
            .map(|(_, name)| name);
        let digit = numbered(cell).1.contains(|c: char| c.is_ascii_digit());
        name.is_some_and(|name| clean(cell) != *name && !(self.pair() && label(cell) && !digit))
    }
}

/// Текст с закрытыми ячейками.
pub(super) fn hide(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut table: Option<Table> = None;
    // После пустой строки таблица продолжается, только если столбцов столько же.
    let mut gap = false;
    for line in text.split_inclusive('\n') {
        let row = line.trim_end_matches('\n');
        let same = |t: &Table| row.contains(t.split);
        let wide = |t: &Table| row.split(t.split).count() == t.width;
        table = table.filter(|t| !gap || wide(t));
        if let Some(mut new) = labels(row) {
            let old = table.take().filter(|t| t.split == new.split);
            let pair = new.pair();
            let secret = |i: usize, cell: &str| {
                pair && i == 1 || old.as_ref().is_some_and(|t| t.holds(i, cell))
            };
            out.push_str(&closed(row, new.split, secret));
            if let Some(old) = old {
                new.at.retain(|(i, _)| old.at.iter().all(|(at, _)| at != i));
                new.at.extend(old.at);
                new.width = old.width.max(new.width);
            }
            table = Some(new);
        } else if let Some(t) = table.as_ref().filter(|t| same(t)) {
            // Запятая внутри ячейки сдвигает остальные: тогда закрыто всё от первого пароля.
            let moved = t.split != SPLIT[0] && !wide(t);
            let first = t.at.iter().map(|(i, _)| *i).min().unwrap_or(0);
            let secret = |i: usize, cell: &str| t.holds(i, cell) || moved && i >= first;
            out.push_str(&closed(row, t.split, secret));
        } else {
            // Строка листа с одной ячейкой и пустая строка в csv таблицу не кончают.
            let short = |t: &Table| {
                if t.split == SPLIT[0] {
                    !numbered(row).0.is_empty()
                } else {
                    row.is_empty()
                }
            };
            table = table.filter(short);
            gap = table.is_some() && row.is_empty();
            out.push_str(row);
            out.push_str(&line[row.len()..]);
            continue;
        }
        gap = false;
        out.push_str(&line[row.len()..]);
    }
    out
}

/// Есть ли в строке подпись столбца с паролями.
fn labels(row: &str) -> Option<Table> {
    SPLIT.iter().find_map(|split| {
        let cells: Vec<&str> = row.split(split).collect();
        let named = cells.iter().enumerate().filter(|(_, cell)| label(cell));
        let at: Vec<(usize, String)> = named.map(|(i, cell)| (i, clean(cell))).collect();
        (cells.len() > 1 && !at.is_empty()).then_some(Table {
            split,
            at,
            width: cells.len(),
        })
    })
}

/// Ячейка без номера строки, кавычек и больших букв.
fn clean(cell: &str) -> String {
    let cell = numbered(cell).1;
    cell.trim_matches(['"', ' ']).to_lowercase()
}

fn label(cell: &str) -> bool {
    let low = clean(cell);
    low.chars().count() <= LABEL
        && !low.contains([':', '='])
        && (WHOLE.contains(&&*low) || SECRETS.iter().any(|s| low.contains(s)))
}

/// Номер строки листа отдельно от первой ячейки: «3. qwerty».
fn numbered(cell: &str) -> (&str, &str) {
    let digits = cell.chars().take_while(char::is_ascii_digit).count();
    let rest = cell[digits..].strip_prefix(". ").filter(|_| digits > 0);
    rest.map_or(("", cell), |rest| cell.split_at(cell.len() - rest.len()))
}

fn closed(row: &str, split: &str, secret: impl Fn(usize, &str) -> bool) -> String {
    let cells = row.split(split).enumerate().map(|(i, cell)| {
        let (number, value) = numbered(cell);
        if secret(i, cell) && !value.trim().is_empty() {
            format!("{number}{HIDDEN}")
        } else {
            cell.to_owned()
        }
    });
    cells.collect::<Vec<_>>().join(split)
}
