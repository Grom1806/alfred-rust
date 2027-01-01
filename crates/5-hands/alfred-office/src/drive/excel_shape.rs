//! Что лежит на листе: где таблицы, где их шапки и итоги, и сводка по целому столбцу. Только
//! счёт по уже прочитанным значениям и формулам.

use std::fmt::Write as _;

use super::Val;
use crate::ops::{address, cell_ref};

/// Прочитанная ячейка: как показывается значением и формулой.
#[derive(Debug, Clone, Default)]
pub(super) struct Cell {
    pub(super) text: String,
    pub(super) number: Option<f64>,
    pub(super) formula: String,
    /// Ошибка формулы: `#Н/Д` приходит пустотой, а нарочно пустой ответ `""` строкой.
    pub(super) broken: bool,
}

impl Cell {
    pub(super) fn new<O>(value: &Val<O>, formula: &Val<O>) -> Self {
        let formula = match formula {
            Val::Str(f) if f.starts_with('=') => f.clone(),
            _ => String::new(),
        };
        Self {
            text: shown_value(value),
            number: match value {
                Val::Num(n) => Some(*n),
                Val::Int(i) => Some(f64::from(*i)),
                _ => None,
            },
            broken: !formula.is_empty() && matches!(value, Val::Empty),
            formula,
        }
    }

    pub(super) fn filled(&self) -> bool {
        !self.text.is_empty() || !self.formula.is_empty()
    }

    /// Формула нарочно отвечает пустой строкой.
    fn blank(&self) -> bool {
        !self.formula.is_empty() && self.text.is_empty() && !self.broken
    }
}

pub(super) fn shown_value<O>(value: &Val<O>) -> String {
    match value {
        Val::Str(t) => t.clone(),
        Val::Num(n) => n.to_string(),
        Val::Int(i) => i.to_string(),
        Val::Bool(yes) => if *yes { "TRUE" } else { "FALSE" }.to_owned(),
        _ => String::new(),
    }
}

/// Только само слово: «Итоговый отчёт» или «Total Care» — это данные.
pub(super) fn is_total(first: &str) -> bool {
    let first = first.trim().to_lowercase();
    let word = first.trim_end_matches(':');
    matches!(word, "итого" | "итог" | "всего" | "total" | "totals") || word.starts_with("итого ")
}

/// Строка итогов: подписана словом, а без подписи (итог в самом левом столбце) в ней только
/// сумма или среднее по своему же столбцу.
pub(super) fn total_row(row: &[Cell]) -> bool {
    if row.first().is_some_and(|c| is_total(&c.text)) {
        return true;
    }
    let mut filled = row.iter().filter(|c| c.filled()).peekable();
    filled.peek().is_some() && filled.all(|c| downward(&c.formula))
}

/// `=SUM(C2:C9)`: по своему столбцу, а не вбок.
fn downward(formula: &str) -> bool {
    let Some(inside) = ["=SUM(", "=AVERAGE(", "=SUBTOTAL("]
        .iter()
        .find_map(|f| formula.strip_prefix(f))
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    let range = inside.rsplit(',').next().unwrap_or(inside).replace('$', "");
    let letters = |cell: &str| {
        cell.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned()
    };
    range.split_once(':').is_some_and(|(from, to)| {
        let column = letters(from);
        !column.is_empty() && column != from && column == letters(to)
    })
}

/// Одна таблица внутри прочитанной области: номера строк и столбцов от её начала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Block {
    /// Строка шапки.
    pub(super) head: usize,
    /// Последняя строка, включая итоги.
    pub(super) end: usize,
    pub(super) left: usize,
    pub(super) right: usize,
}

/// Шапка куска: первая строка, где заполнены хотя бы две ячейки (над ней может стоять название).
/// Ниже она только у двухэтажной шапки: все строки над ней с пропусками, сама она из слов,
/// заполняет все пропуски строки над ней, а под ней числа. Иначе за шапку принялась бы строка данных.
fn header(rows: &[Vec<Cell>], from: usize, to: usize, left: usize, right: usize) -> usize {
    let width = right - left + 1;
    let filled = |r: usize| rows[r][left..=right].iter().filter(|c| c.filled()).count();
    let words = |r: usize| filled(r) >= width.min(2);
    let numeric = |r: usize| rows[r][left..=right].iter().any(|c| c.number.is_some());
    let Some(first) = (from..=to).find(|&r| words(r)) else {
        return from;
    };
    (first + 1..to)
        .take_while(|&r| filled(r - 1) < width)
        .find(|&r| {
            let covers = (left..=right).all(|c| rows[r - 1][c].filled() || rows[r][c].filled());
            covers && words(r) && !numeric(r) && numeric(r + 1)
        })
        .unwrap_or(first)
}

/// Таблицы на листе, сверху вниз и слева направо. Разделяет их пустая строка, за которой идёт
/// новая шапка, или пустой столбец; пустая строка внутри одних данных таблицу не рвёт.
pub(super) fn blocks(rows: &[Vec<Cell>]) -> Vec<Block> {
    let empty = |r: usize| !rows[r].iter().any(Cell::filled);
    // Куски строк между пустыми; кусок без своей шапки продолжает прежний.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut r = 0;
    while r < rows.len() {
        if empty(r) {
            r += 1;
            continue;
        }
        let start = r;
        while r < rows.len() && !empty(r) {
            r += 1;
        }
        let text_row = rows[start].iter().all(|c| c.number.is_none());
        let heads = text_row
            && !is_total(
                &rows[start]
                    .iter()
                    .find(|c| c.filled())
                    .map_or_else(String::new, |c| c.text.clone()),
            );
        match runs.last_mut() {
            Some(last) if !heads => last.1 = r - 1,
            _ => runs.push((start, r - 1)),
        }
    }
    let mut found = Vec::new();
    for (from, to) in runs {
        let width = rows[from].len();
        let used = |c: usize| (from..=to).any(|r| rows[r][c].filled());
        let mut c = 0;
        while c < width {
            if !used(c) {
                c += 1;
                continue;
            }
            let left = c;
            while c < width && used(c) {
                c += 1;
            }
            let right = c - 1;
            let head = header(rows, from, to, left, right);
            let mut end = to;
            while end > head && !rows[end][left..=right].iter().any(Cell::filled) {
                end -= 1;
            }
            // Одно название над таблицей — не таблица.
            if end > head {
                found.push(Block {
                    head,
                    end,
                    left,
                    right,
                });
            }
        }
    }
    found
}

/// Формула с относительными строками: одинаковая по всему столбцу даёт одну и ту же строку.
fn shape(formula: &str, row: u32) -> String {
    let mut out = String::new();
    let chars: Vec<char> = formula.chars().collect();
    let mut i = 0;
    let mut quoted = false;
    while i < chars.len() {
        let c = chars[i];
        quoted ^= c == '"';
        if !quoted && c.is_ascii_uppercase() {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_uppercase() {
                j += 1;
            }
            let mut k = j;
            while k < chars.len() && chars[k].is_ascii_digit() {
                k += 1;
            }
            let name: String = chars[i..k].iter().collect();
            if k > j
                && let Some((_, at)) = cell_ref(&name)
            {
                out.extend(&chars[i..j]);
                out.push_str(&(i64::from(at) - i64::from(row)).to_string());
                i = k;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Сводка по всему столбцу: сколько заполнено, где дыра, ошибки, одна ли формула, порядок.
/// `cells` — строки данных без итогов, `top` — номер первой на листе.
pub(super) fn summary(cells: &[&Cell], column: u32, top: u32) -> String {
    let at = |i: usize| address(column, top + u32::try_from(i).unwrap_or(0));
    let filled = cells.iter().filter(|c| c.filled()).count();
    let mut out = format!("filled {filled}/{}", cells.len());
    if filled > 0
        && let Some(gap) = cells.iter().position(|c| !c.filled())
    {
        let _ = write!(out, ", first gap {}", at(gap));
    }
    let errors: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].broken).collect();
    if let Some(&first) = errors.first() {
        let _ = write!(out, ", {} formula errors from {}", errors.len(), at(first));
    }
    let blank = cells.iter().filter(|c| c.blank()).count();
    if blank > 0 {
        let _ = write!(out, ", {blank} formulas give \"\" (blank, not an error)");
    }
    let formulas = cells.iter().filter(|c| !c.formula.is_empty()).count();
    if formulas > 0 {
        let shapes = |i: usize| shape(&cells[i].formula, top + u32::try_from(i).unwrap_or(0));
        let first = (0..cells.len())
            .find(|&i| !cells[i].formula.is_empty())
            .unwrap_or(0);
        let other = (0..cells.len()).find(|&i| cells[i].filled() && shapes(i) != shapes(first));
        match other {
            None => {
                let _ = write!(out, ", one formula in {formulas} cells");
            }
            Some(i) => {
                let _ = write!(out, ", formula breaks at {}", at(i));
            }
        }
    }
    let numbers: Vec<f64> = cells.iter().filter_map(|c| c.number).collect();
    if numbers.len() > 2 {
        let up = numbers.windows(2).all(|w| w[0] <= w[1]);
        let down = numbers.windows(2).all(|w| w[0] >= w[1]);
        out.push_str(match (up, down) {
            (true, _) => ", ascending",
            (_, true) => ", descending",
            _ => ", unsorted",
        });
    }
    out
}

/// Столько особых ячеек и разных слов столбца называется прямо.
const LISTED: usize = 12;

/// Что в столбце выбивается из общего вида, по адресам и дословно: другая формула, число вместо
/// формулы, текст среди чисел. У столбца слов с повторами все его разные значения.
pub(super) fn oddities(cells: &[&Cell], column: u32, top: u32) -> String {
    let row = |i: usize| top + u32::try_from(i).unwrap_or(0);
    let one = |text: &str| {
        text.chars()
            .take(40)
            .collect::<String>()
            .replace(['\n', '|'], " ")
    };
    let listed = |out: &mut String, title: &str, odd: &[usize]| {
        for (n, &i) in odd.iter().take(LISTED).enumerate() {
            let text = if cells[i].formula.is_empty() {
                format!("\"{}\"", one(&cells[i].text))
            } else {
                one(&cells[i].formula)
            };
            let lead = if n == 0 { title } else { ", " };
            let _ = write!(out, "{lead}{} {text}", address(column, row(i)));
        }
        if odd.len() > LISTED {
            let _ = write!(out, " and {} more", odd.len() - LISTED);
        }
    };
    let filled: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].filled()).collect();
    let mut out = String::new();
    // Обычная формула столбца та, что стоит чаще всех.
    let mut shapes: Vec<(String, usize)> = Vec::new();
    for &i in filled.iter().filter(|&&i| !cells[i].formula.is_empty()) {
        let shape = shape(&cells[i].formula, row(i));
        match shapes.iter_mut().find(|(s, _)| *s == shape) {
            Some((_, n)) => *n += 1,
            None => shapes.push((shape, 1)),
        }
    }
    if let Some((usual, n)) = shapes.into_iter().max_by_key(|(_, n)| *n)
        && n * 2 > filled.len()
    {
        let odd: Vec<usize> = filled
            .into_iter()
            .filter(|&i| cells[i].formula.is_empty() || shape(&cells[i].formula, row(i)) != usual)
            .collect();
        listed(&mut out, "; NOT like the rest: ", &odd);
        return out;
    }
    let texts: Vec<usize> = filled
        .iter()
        .copied()
        .filter(|&i| cells[i].number.is_none() && cells[i].formula.is_empty())
        .collect();
    if texts.len() * 2 < filled.len() {
        listed(&mut out, "; text instead of a number: ", &texts);
        return out;
    }
    let mut words: Vec<(&str, usize)> = Vec::new();
    for &i in &texts {
        match words.iter_mut().find(|(w, _)| *w == cells[i].text) {
            Some((_, n)) => *n += 1,
            None => words.push((&cells[i].text, 1)),
        }
        // Имена и названия без повторов в карту не идут.
        if words.len() > LISTED {
            return out;
        }
    }
    if words.len() < texts.len() {
        for (n, (word, count)) in words.iter().enumerate() {
            let lead = if n == 0 { "; values: " } else { ", " };
            let _ = write!(out, "{lead}\"{}\" {count}", one(word));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Мозг видит каждую испорченную ячейку, а не только первую.
    #[test]
    fn every_cell_unlike_its_column_is_named() {
        let cell = |text: &str, formula: &str| Cell {
            text: text.to_owned(),
            number: text.parse().ok(),
            formula: formula.to_owned(),
            broken: false,
        };
        let column = [
            cell("2", "=B2*C2"),
            cell("", "=B3*#REF!"),
            cell("4", "=B4*C4"),
            cell("1", ""),
            cell("6", "=B6*C6"),
            cell("7", "=B7*C7"),
        ];
        let cells: Vec<&Cell> = column.iter().collect();
        assert_eq!(
            oddities(&cells, 4, 2),
            "; NOT like the rest: D3 =B3*#REF!, D5 \"1\""
        );
        let words = [cell("Орлов", ""), cell("орлов ", ""), cell("Орлов", "")];
        let cells: Vec<&Cell> = words.iter().collect();
        assert_eq!(
            oddities(&cells, 1, 2),
            "; values: \"Орлов\" 2, \"орлов \" 1"
        );
    }

    /// Нарочно пустой ответ формулы не ошибка: из-за этого мозг чинил верные таблицы.
    #[test]
    fn a_blank_answer_is_not_an_error() {
        let formula = |f: &str| Val::<()>::Str(f.to_owned());
        let cells = [
            Cell::new(&Val::Num(1.0), &formula("=IF(A2=1,1,\"\")")),
            Cell::new(&formula(""), &formula("=IF(A3=1,1,\"\")")),
            Cell::new(&Val::Empty, &formula("=IF(A4=1,1,\"\")")),
        ];
        let said = summary(&cells.iter().collect::<Vec<_>>(), 2, 2);
        assert!(said.contains("1 formula errors from B4"), "{said}");
        assert!(said.contains("1 formulas give \"\""), "{said}");
    }

    #[test]
    fn a_total_without_its_word_is_still_not_data() {
        let cell = |text: &str, formula: &str| Cell {
            text: text.to_owned(),
            number: None,
            formula: formula.to_owned(),
            broken: false,
        };
        // Итог в самом левом столбце подписать нечем.
        assert!(total_row(&[cell("45", "=SUM(A2:A9)"), cell("", "")]));
        assert!(total_row(&[cell("Итого", ""), cell("45", "")]));
        assert!(!total_row(&[cell("Стол", ""), cell("45", "=SUM(B2:B9)")]));
        assert!(!total_row(&[cell("45", "=SUM(B9:D9)")]));
    }
}
