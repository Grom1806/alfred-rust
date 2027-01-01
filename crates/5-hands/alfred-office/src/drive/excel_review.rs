//! Готовая таблица против просьбы: читается вся за два обращения и проверяется кодом.

use super::{Com, ComError, Res, Session, Val, excel_backup};
use crate::asked::missing_from;
use crate::ops::{address, cell_ref};

/// Столько расхождений хватает и мозгу, и хозяину.
const MAX_GAPS: usize = 6;

/// Прочитанная ячейка.
struct Cell {
    formula: String,
    number: Option<f64>,
    text: String,
    /// Значение пустое: для формулы это ошибка (`#ДЕЛ/0!` и прочие приходят пустотой).
    empty: bool,
}

fn cell<O>(formula: &Val<O>, value: &Val<O>) -> Cell {
    let text = |v: &Val<O>| match v {
        Val::Str(s) => s.clone(),
        _ => String::new(),
    };
    Cell {
        formula: text(formula),
        number: match value {
            Val::Num(n) => Some(*n),
            Val::Int(i) => Some(f64::from(*i)),
            _ => None,
        },
        text: text(value),
        empty: matches!(value, Val::Empty),
    }
}

fn is_total(first: &Cell) -> bool {
    let word = first.text.trim().to_lowercase();
    ["итого", "итог", "всего", "total"]
        .iter()
        .any(|t| word.starts_with(t))
}

/// Чего не хватает в таблице или презентации последнего дела по просьбе `request`. Пусто — всё на
/// месте.
///
/// # Errors
/// [`ComError`]: таблицы уже нет или её меняли.
pub fn review<C: Com>(com: &C, request: &str) -> Result<Vec<String>, ComError> {
    if let Some(texts) = excel_backup::deck_texts() {
        let mut gaps = super::said::missing(request, &texts);
        gaps.truncate(MAX_GAPS);
        return Ok(gaps);
    }
    let s = Session { com };
    let target = excel_backup::target(&s)?;
    let area = excel_backup::area(&s, &target.sheet)?;
    let span = format!(
        "{}:{}",
        address(area.left, area.top),
        address(area.left + area.cols - 1, area.top + area.rows - 1)
    );
    let range = s.obj(&target.sheet, "Range", &[Val::Str(span)])?;
    let rows = read(&s, &range)?;
    // В таблице хозяина числа, дыры и старые ошибки его; свои итоги и формат там сверяет дело.
    if target.owner {
        return Ok(Vec::new());
    }
    let mut gaps = broken(&rows, area.left, area.top);
    gaps.extend(missing(&rows, request));
    gaps.extend(holes(&rows, area.left, area.top));
    gaps.truncate(MAX_GAPS);
    Ok(gaps)
}

fn read<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Res<Vec<Vec<Cell>>> {
    let formulas = s.grid(range, "Formula")?;
    let values = s.grid(range, "Value2")?;
    Ok(formulas
        .iter()
        .zip(&values)
        .map(|(f, v)| f.iter().zip(v).map(|(f, v)| cell(f, v)).collect())
        .collect())
}

/// Ошибки формул и итоги, до конца не дошедшие.
fn broken(rows: &[Vec<Cell>], left: u32, top: u32) -> Vec<String> {
    let mut gaps = Vec::new();
    for (r, row) in (top..).zip(rows) {
        for (c, (column, here)) in (left..).zip(row).enumerate() {
            if !here.formula.starts_with('=') {
                // Итог, набранный числом, не пересчитается, когда хозяин поправит строки.
                if c > 0
                    && here.number.is_some()
                    && row.first().is_some_and(is_total)
                    && numbers_above(rows, top, r, c) >= 2
                {
                    gaps.push(format!(
                        "итог в {} набран числом, нужна формула",
                        address(column, r)
                    ));
                }
                continue;
            }
            let at = address(column, r);
            if here.empty {
                gaps.push(format!("ошибка формулы в {at}"));
            } else if row.first().is_some_and(is_total)
                && let Some(end) = summed_to(&here.formula, column, r)
            {
                // Только строки ниже конца диапазона: шапка с годами, промежуточные итоги и
                // соседний блок выше суммы не портят.
                let skipped = rows
                    .iter()
                    .zip(top..)
                    .filter(|(line, n)| *n > end && *n < r && !line.first().is_some_and(is_total))
                    .any(|(line, _)| line.get(c).is_some_and(|x| x.number.is_some()));
                if skipped {
                    gaps.push(format!("итог в {at} складывает не все строки"));
                }
            }
        }
    }
    gaps
}

/// Сколько чисел стоит в столбце подряд над строкой `row`.
fn numbers_above(rows: &[Vec<Cell>], top: u32, row: u32, c: usize) -> usize {
    rows.iter()
        .take(usize::try_from(row.saturating_sub(top)).unwrap_or(0))
        .rev()
        .take_while(|line| line.get(c).is_some_and(|x| x.number.is_some()))
        .count()
}

/// Последняя строка в `=SUM(B2:B4)` своего столбца; другие формулы не судятся.
fn summed_to(formula: &str, column: u32, row: u32) -> Option<u32> {
    let (from, to) = formula
        .strip_prefix("=SUM(")?
        .strip_suffix(')')?
        .split_once(':')?;
    let (first, _) = cell_ref(&from.replace('$', ""))?;
    let (last, end) = cell_ref(&to.replace('$', ""))?;
    (first == column && last == column && end < row).then_some(end)
}

/// Названные в просьбе числа и строки, которых на листе нет.
fn missing(rows: &[Vec<Cell>], request: &str) -> Vec<String> {
    let texts: Vec<String> = rows
        .iter()
        .flatten()
        .flat_map(|c| {
            let number = c.number.map(|n| n.to_string());
            [Some(c.text.clone()), Some(c.formula.clone()), number]
        })
        .flatten()
        .filter(|t| !t.is_empty())
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    missing_from(request, &texts)
}

/// Пустая ячейка в столбце, где остальные строки числа: в строках данных под шапкой.
fn holes(rows: &[Vec<Cell>], left: u32, top: u32) -> Vec<String> {
    let filled = |row: &Vec<Cell>| row.iter().filter(|c| !c.text.is_empty()).count();
    let Some(head) = rows.iter().position(|row| filled(row) >= 2) else {
        return Vec::new();
    };
    let data: Vec<(usize, &Vec<Cell>)> = rows
        .iter()
        .enumerate()
        .skip(head + 1)
        .take_while(|(_, row)| row.iter().any(|c| !c.empty))
        .filter(|(_, row)| !row.first().is_some_and(is_total))
        .collect();
    let mut gaps = Vec::new();
    for c in 1..rows[head].len() {
        let numbers = data
            .iter()
            .filter(|(_, row)| row[c].number.is_some())
            .count();
        // Почти весь столбец числовой: редкий пропуск это забытое значение.
        if numbers < 2 || numbers * 3 < data.len() * 2 {
            continue;
        }
        for (r, row) in &data {
            if row[c].empty && !row[c].formula.starts_with('=') {
                let at = address(
                    left + u32::try_from(c).unwrap_or(0),
                    top + u32::try_from(*r).unwrap_or(0),
                );
                gaps.push(format!("пустая ячейка {at}"));
            }
        }
    }
    gaps
}
