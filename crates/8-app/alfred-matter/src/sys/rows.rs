//! Оформленные строки листа: подзаголовки, списки, шаги, таблицы и формулы.

use super::Result;
use super::equation::lay_formula;
use super::letters::{DEEP, Scribe, Style, Trace};
use crate::form::Rect;
use crate::scene::{Row, RowKind, paired};
use crate::script::{formula, in_line};

const INK: u32 = 0x0024_473D;
const QUIET: u32 = 0x004C_7064;
const ACCENT: u32 = 0x00C9_3A15;
const LINE: u32 = 0x00C9_DFD5;

const TEXT: f32 = 16.5;
/// Отступ пункта списка: здесь его точка или номер.
const INDENT: f32 = 28.0;
/// Больше столбцов на листе не прочесть.
const COLUMNS: usize = 5;

/// Разложенная строка листа.
struct Laid {
    /// Следы от её левого верхнего угла.
    traces: Vec<Trace>,
    /// Просвет над ней и её высота.
    gap: f32,
    high: f32,
    /// Шапка её таблицы.
    head: Option<usize>,
}

/// Разложить строки в ширину `room`. Ответ: следы и высота. Что не помещается в `most`, уходит:
/// раньше всего старое, а шапка таблицы остаётся. `is_first`: над строками ничего нет.
pub(super) fn lay_rows(
    scribe: &Scribe,
    rows: &[Row],
    room: f32,
    most: f32,
    is_first: bool,
    grows: bool,
) -> Result<(Vec<Trace>, f32)> {
    let mut laid = Vec::with_capacity(rows.len());
    let mut step = 0;
    let mut from = 0;
    for group in rows.chunk_by(|a, b| a.kind == b.kind) {
        let (first, mut keys) = (laid.len(), Vec::new());
        if grows && matches!(group[0].kind, RowKind::Text | RowKind::Item | RowKind::Step) {
            keys = paired(group.iter().map(|row| &*row.text));
        }
        match group[0].kind {
            RowKind::Cells => lay_table(scribe, group, room, &mut laid)?,
            RowKind::Item | RowKind::Step => {
                // Номера идут дальше и после пояснения, а под новым подзаголовком сначала.
                if rows[..from]
                    .last()
                    .is_none_or(|row| row.kind == RowKind::Head)
                {
                    step = 0;
                }
                lay_list(scribe, group, (room, grows), &mut step, &mut laid)?;
            }
            _ => {
                for row in group {
                    laid.push(lay_plain(scribe, row, room)?);
                }
            }
        }
        rule_pairs(scribe, &mut laid[first..], &keys, room)?;
        from += group.len();
    }
    Ok(stack(laid, most, is_first))
}

/// Обычный текст ответа построчно: высота та же, что у сплошного, а в трёх и больше строках
/// «название: значение» подряд названия темнее и между строками черта.
pub(super) fn lay_pairs(
    scribe: &Scribe,
    text: &str,
    style: Style,
    room: f32,
) -> Result<(Vec<Trace>, f32)> {
    let keys = paired(text.lines());
    if keys.iter().all(Option::is_none) {
        let words = scribe.words(text, style, room)?;
        let high = words.size[1];
        return Ok((vec![words.at([0.0, 0.0])], high));
    }
    let (mut traces, mut y) = (Vec::new(), 0.0);
    for (at, (line, key)) in text.lines().zip(&keys).enumerate() {
        // У пустой строки своей высоты нет, а пробел занимает ровно одну.
        let line = if line.is_empty() { " " } else { line };
        let words = scribe.words(line, style, room)?;
        let high = words.size[1];
        traces.push(words.at([0.0, y]));
        if let Some(key) = key {
            let name = scribe.words(key, Style { ink: DEEP, ..style }, room)?;
            traces.push(name.at([0.0, y]));
            if at > 0 && keys[at - 1].is_some() {
                traces.push(rule(0.0, y, room));
            }
        }
        y += high;
    }
    Ok((traces, y))
}

/// Тонкая черта между рядами.
fn rule(x: f32, y: f32, room: f32) -> Trace {
    Trace::Block {
        place: Rect {
            x,
            y,
            w: room - x,
            h: 1.0,
        },
        round: 0.0,
        ink: LINE,
    }
}

/// Оформить ряды «название: значение» среди уже разложенных строк. Всё только добавляется поверх:
/// две первые строки такого списка не сдвинутся, когда придёт третья.
fn rule_pairs(scribe: &Scribe, laid: &mut [Laid], keys: &[Option<&str>], room: f32) -> Result<()> {
    for (at, (row, key)) in laid.iter_mut().zip(keys).enumerate() {
        let Some(key) = key else {
            continue;
        };
        // Название ложится ровно на свои же буквы: первым следом строки всегда идёт её текст.
        let Some(&Trace::Words { at: place, .. }) = row.traces.first() else {
            continue;
        };
        let style = Style::text(TEXT, false, DEEP);
        let name = scribe.words(key, style, room - place[0])?;
        row.traces.push(name.at(place));
        if at > 0 && keys[at - 1].is_some() {
            row.traces.push(rule(place[0], 0.0, room));
        }
    }
    Ok(())
}

/// Поставить строки друг под другом.
fn stack(laid: Vec<Laid>, most: f32, is_first: bool) -> (Vec<Trace>, f32) {
    // Какие строки видны, если начать с этой: шапка её таблицы и всё, что ниже.
    let shown = |from: usize| {
        let head = laid[from].head.filter(|head| *head < from);
        head.into_iter().chain(from..laid.len())
    };
    let high = |from: usize| {
        let whole: f32 = shown(from).map(|at| laid[at].gap + laid[at].high).sum();
        whole - if is_first { laid[from].gap } else { 0.0 }
    };
    let last = laid.len().saturating_sub(1);
    let from = (0..last).find(|from| high(*from) <= most).unwrap_or(last);
    let shown: Vec<usize> = shown(from).collect();
    let (mut traces, mut y) = (Vec::new(), 0.0);
    for (at, row) in laid.into_iter().enumerate() {
        if !shown.contains(&at) {
            continue;
        }
        if y > 0.0 || !is_first {
            y += row.gap;
        }
        let own = row.traces.into_iter();
        traces.extend(own.map(|trace| trace.moved([0.0, y])));
        y += row.high;
    }
    (traces, y)
}

/// Подзаголовок, текст или формула.
fn lay_plain(scribe: &Scribe, row: &Row, room: f32) -> Result<Laid> {
    const FORMULA: f32 = 23.0;
    let (style, gap) = match row.kind {
        RowKind::Head => (Style::text(16.5, true, DEEP), 15.0),
        RowKind::Math => (Style::text(TEXT, false, DEEP), 12.0),
        _ => (Style::text(TEXT, false, INK), 9.0),
    };
    let node = (row.kind == RowKind::Math).then(|| formula(&row.text));
    if let Some(node) = node.flatten()
        && let Some((traces, high)) = lay_formula(scribe, &node, FORMULA, room)?
    {
        return Ok(Laid {
            traces,
            gap: gap + 3.0,
            high: high + 3.0,
            head: None,
        });
    }
    // Что формулой не разобралось или не поместилось, остаётся обычным текстом.
    let words = match row.kind {
        RowKind::Math => scribe.words(&in_line(&row.text), style, room)?,
        _ => scribe.words(&row.text, style, room)?,
    };
    Ok(Laid {
        high: words.size[1],
        traces: vec![words.at([0.0, 0.0])],
        gap,
        head: None,
    })
}

/// Список, шаги с номерами или расписание: время в своём столбце.
fn lay_list(
    scribe: &Scribe,
    group: &[Row],
    (room, grows): (f32, bool),
    step: &mut usize,
    laid: &mut Vec<Laid>,
) -> Result<()> {
    const BULLET: f32 = 8.0;
    const FIRST: f32 = 10.0;
    let clocks: Vec<_> = group.iter().map(Row::clock).collect();
    // Растущему ответу столбец времени не годится: строка без времени сдвинула бы все прежние.
    let on_time = !grows && clocks.iter().all(Option::is_some);
    let mut indent = INDENT;
    if on_time {
        indent = 46.0;
        for (time, _) in clocks.iter().flatten() {
            let time = scribe.words(time, Style::text(TEXT, true, DEEP), room)?;
            indent = indent.max(time.size[0]);
        }
        indent = (indent + 16.0).min(room * 0.5);
    }
    for (at, (row, clock)) in group.iter().zip(&clocks).enumerate() {
        let over = if on_time { 7.0 } else { 5.0 };
        let text = clock
            .filter(|_| on_time)
            .map_or(&*row.text, |(_, rest)| rest);
        let words = scribe.words(text, Style::text(TEXT, false, INK), room - indent)?;
        let high = words.size[1] + 2.0 * over;
        let mut traces = vec![words.at([indent, over])];
        if let Some((time, _)) = clock.filter(|_| on_time) {
            let time = scribe.words(time, Style::text(TEXT, true, DEEP), indent)?;
            traces.push(time.at([0.0, over]));
        } else if row.kind == RowKind::Step {
            *step += 1;
            let style = Style::text(TEXT, true, ACCENT);
            let number = scribe.words(&step.to_string(), style, INDENT)?;
            traces.push(number.at([0.0, over]));
        } else {
            // Середина строчных букв первой строки.
            let middle = over + Style::text(TEXT, false, INK).base() - TEXT * 0.26;
            traces.push(Trace::Block {
                place: Rect {
                    x: 3.0,
                    y: middle - BULLET / 2.0,
                    w: BULLET,
                    h: BULLET,
                },
                round: BULLET / 2.0,
                ink: ACCENT,
            });
        }
        laid.push(Laid {
            traces,
            gap: if at == 0 { FIRST } else { 0.0 },
            high,
            head: None,
        });
    }
    Ok(())
}

/// Таблица: первый ряд это шапка, над каждым следующим тонкая черта.
fn lay_table(scribe: &Scribe, group: &[Row], room: f32, laid: &mut Vec<Laid>) -> Result<()> {
    const GAP: f32 = 14.0;
    const FIRST: f32 = 12.0;
    let style = |row: usize, column: usize| match (row, column) {
        (0, _) => Style::text(14.0, false, QUIET),
        (_, 0) => Style::text(16.0, true, DEEP),
        _ => Style::text(16.0, false, INK),
    };
    let cells: Vec<Vec<&str>> = group
        .iter()
        .map(|row| row.text.split('|').map(str::trim).take(COLUMNS).collect())
        .collect();
    let count = cells.iter().map(Vec::len).max().unwrap_or(1);
    let mut wide = vec![0.0_f32; count];
    for (i, row) in cells.iter().enumerate() {
        for (j, cell) in row.iter().enumerate() {
            let words = scribe.words(cell, style(i, j), f32::INFINITY)?;
            wide[j] = wide[j].max(words.size[0].ceil() + 1.0);
        }
    }
    let wide = share(&wide, room - GAP * (count - 1) as f32);

    let head = laid.len();
    for (i, row) in cells.iter().enumerate() {
        let over = if i == 0 { 0.0 } else { 9.0 };
        let (mut traces, mut high, mut x) = (Vec::new(), 0.0_f32, 0.0);
        if i > 0 {
            traces.push(Trace::Block {
                place: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: room,
                    h: 1.0,
                },
                round: 0.0,
                ink: LINE,
            });
        }
        for (j, cell) in row.iter().enumerate() {
            let words = scribe.words(cell, style(i, j), wide[j])?;
            high = high.max(words.size[1]);
            traces.push(words.at([x, over]));
            x += wide[j] + GAP;
        }
        laid.push(Laid {
            traces,
            gap: if i == 0 { FIRST } else { 0.0 },
            high: high + over + if i == 0 { 6.0 } else { 8.0 },
            head: Some(head),
        });
    }
    Ok(())
}

/// Поделить ширину между столбцами: каждому по его тексту. Если всем не хватает, первый, где
/// названия, сжимается последним.
fn share(wants: &[f32], room: f32) -> Vec<f32> {
    let whole: f32 = wants.iter().sum();
    if whole <= room {
        let more = room / whole.max(1.0);
        return wants.iter().map(|wide| wide * more).collect();
    }
    let first = wants[0].min(room * 0.45);
    let rest = (whole - wants[0]).max(1.0);
    let less = ((room - first) / rest).min(1.0);
    let tail = wants[1..].iter().map(|wide| wide * less);
    std::iter::once(first).chain(tail).collect()
}
