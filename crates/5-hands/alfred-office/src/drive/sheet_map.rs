//! Карта открытого листа для мозга: где таблица, шапка, виды и форматы столбцов, первые и
//! последняя строки, итоги, выделение, диаграммы. Только читает.

use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};

use super::excel_backup::Area;
use super::excel_shape::{Block, Cell, blocks, oddities, summary, total_row};
use super::{Com, Res, Session, Val, excel_backup};
use crate::ops::{App, address};

/// Столько ячеек читается одним массивом; у большего листа — только верх и низ.
const WHOLE: u32 = 5000;
/// Шире и больше таблиц карта не нужна.
const MAX_WIDTH: u32 = 30;
const MAX_TABLES: usize = 4;
/// У большого листа читаются столько строк сверху и куски такой высоты снизу.
const TOP: u32 = 20;
const CHUNK: u32 = 200;
/// Столько кусков снизу ищется последняя заполненная строка (ниже данных бывает пустое оформление).
const CHUNKS: u32 = 10;
/// Длиннее значение обрезается.
const MAX_CHARS: usize = 40;
/// То же в небольшой таблице, которая видна целиком.
const LONG_CHARS: usize = 160;
/// Столько знаков строк помещается в карту целиком.
const SMALL: usize = 2_500;

/// Карта активного листа открытого Excel и метка этого листа (см. [`place`]). `brief`
/// (бесплатное облако): только шапка и виды столбцов, без значений. `None` — Excel не открыт или
/// листа нет; программа не запускается.
pub fn sheet_map<C: Com>(com: &C, brief: bool) -> Option<(String, Option<u64>)> {
    let s = Session { com };
    let app = com.attach(App::Excel.prog_id()).ok()?;
    let sheet = s.obj(&app, "ActiveSheet", &[]).ok()?;
    let at = s
        .obj(&app, "ActiveWorkbook", &[])
        .and_then(|book| place(&s, &book, &sheet))
        .ok();
    Some((build(&s, &app, &sheet, brief).ok()?, at))
}

/// Метка листа по именам книги и листа: дело идёт туда, чью карту видел мозг.
pub(crate) fn place<C: Com>(s: &Session<'_, C>, book: &C::Obj, sheet: &C::Obj) -> Res<u64> {
    let mut hash = std::hash::DefaultHasher::new();
    s.text(book, "Name")?.hash(&mut hash);
    s.text(sheet, "Name")?.hash(&mut hash);
    Ok(hash.finish())
}

/// Карта листа последнего дела, а не того, что сейчас впереди; окно не переключается. `None` —
/// листа нет или его меняли после Альфреда.
pub fn job_map<C: Com>(com: &C, brief: bool) -> Option<String> {
    let s = Session { com };
    let target = excel_backup::locate(&s).ok()?;
    let mut map = build(&s, &target.app, &target.sheet, brief).ok()?;
    // Листы, сделанные этим же делом: без них проверка сочла бы их забытыми.
    let made = excel_backup::made_sheets();
    if brief {
        // Имена и шапки таких листов бывают значениями таблицы хозяина.
        if !made.is_empty() {
            let _ = write!(map, "\n\nNEW SHEETS MADE BY YOU: {}", made.len());
        }
        return Some(map);
    }
    for (name, _) in made.into_iter().take(MAX_TABLES) {
        let made = excel_backup::named_sheet(&s, &target.book, &name)
            .and_then(|sheet| build(&s, &target.app, &sheet, brief));
        if let Ok(made) = made {
            map.push_str("\n\nNEW SHEET MADE BY YOU, ");
            map.push_str(made.trim_start_matches("OPEN "));
        }
    }
    Some(map)
}

fn clip(text: &str) -> String {
    clip_to(text, MAX_CHARS)
}

fn clip_to(text: &str, chars: usize) -> String {
    let one = text.replace(['\n', '\r', '|'], " ");
    match one.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &one[..at]),
        None => one,
    }
}

fn letters(column: u32) -> String {
    address(column, 1).trim_end_matches('1').to_owned()
}

/// Последние три строки большого листа до последней заполненной и номер первой из них.
fn tail<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    area: Area,
    used_end: u32,
) -> Res<Option<(u32, Vec<Vec<Cell>>)>> {
    let floor = area.top + area.rows;
    let mut end = used_end;
    for _ in 0..CHUNKS {
        if end <= floor {
            break;
        }
        let top = end.saturating_sub(CHUNK).max(floor);
        let chunk = read_cells(
            s,
            sheet,
            Area {
                top,
                rows: end - top,
                ..area
            },
        )?;
        if let Some(last) = chunk.iter().rposition(|r| r.iter().any(Cell::filled)) {
            let first = last.saturating_sub(2);
            let number = top + u32::try_from(first).unwrap_or(0);
            return Ok(Some((number, chunk[first..=last].to_vec())));
        }
        end = top;
    }
    Ok(None)
}

/// Ячейки области двумя обращениями: значения и формулы.
pub(super) fn read_cells<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    area: Area,
) -> Res<Vec<Vec<Cell>>> {
    let span = format!(
        "{}:{}",
        address(area.left, area.top),
        address(area.left + area.cols - 1, area.top + area.rows - 1)
    );
    let range = s.obj(sheet, "Range", &[Val::Str(span)])?;
    let values = s.grid(&range, "Value2")?;
    let formulas = s.grid(&range, "Formula")?;
    Ok(values
        .iter()
        .zip(&formulas)
        .map(|(v, f)| v.iter().zip(f).map(|(v, f)| Cell::new(v, f)).collect())
        .collect())
}

fn build<C: Com>(s: &Session<'_, C>, app: &C::Obj, sheet: &C::Obj, brief: bool) -> Res<String> {
    let used = excel_backup::area(s, sheet)?;
    let name = s.text(sheet, "Name").unwrap_or_default();
    // Большой лист читается только сверху: сводок по столбцам тогда нет.
    let whole = used.rows.saturating_mul(used.cols) <= WHOLE;
    let area = Area {
        cols: used.cols.min(MAX_WIDTH),
        rows: if whole { used.rows } else { used.rows.min(TOP) },
        ..used
    };
    let mut rows = read_cells(s, sheet, area)?;
    let mut numbers: Vec<u32> = (area.top..area.top + area.rows).collect();
    if !rows.iter().flatten().any(|c| !c.text.is_empty()) {
        return Ok(format!("OPEN SHEET \"{}\" is EMPTY.", clip(&name)));
    }
    let mut map = format!(
        "OPEN SHEET \"{}\", used {}:{}.",
        clip(&name),
        address(used.left, used.top),
        address(used.left + used.cols - 1, used.top + used.rows - 1),
    );
    let mut found = blocks(&rows);
    if !whole {
        map.push_str(" Large sheet: only its top and bottom rows are shown.");
        let top = rows.len();
        match tail(s, sheet, area, used.top + used.rows)? {
            Some((first, more)) => {
                numbers.extend((first..).take(more.len()));
                rows.extend(more);
                // Таблица, дошедшая до конца верхнего куска, идёт до последней своей строки.
                for block in found.iter_mut().filter(|b| b.end + 1 == top) {
                    if let Some(end) = (top..rows.len())
                        .rev()
                        .find(|&r| rows[r][block.left..=block.right].iter().any(Cell::filled))
                    {
                        block.end = end;
                    }
                }
            }
            None if used.rows > area.rows => {
                map.push_str(" The last data row is unknown: do not fill whole columns.");
            }
            None => {}
        }
    }
    for block in found.into_iter().take(MAX_TABLES) {
        let lines = Lines {
            cells: &rows,
            numbers: &numbers,
            read: area.rows,
        };
        table(s, sheet, &mut map, area.left, &lines, block, whole, brief);
    }
    if brief {
        return Ok(map);
    }
    let selection = s
        .obj(app, "Selection", &[])
        .and_then(|sel| s.text(&sel, "Address"));
    if let Ok(selection) = selection {
        let _ = write!(map, "\nSelected: {}", selection.replace('$', ""));
    }
    let charts = s
        .obj(sheet, "ChartObjects", &[])
        .and_then(|c| s.number(&c, "Count"));
    if let Ok(charts) = charts
        && charts >= 1.0
    {
        let _ = write!(map, "\nCharts on the sheet: {charts}");
    }
    Ok(map)
}

/// Прочитанные строки, их номера на листе и сколько из них прочитано сверху.
struct Lines<'a> {
    cells: &'a [Vec<Cell>],
    numbers: &'a [u32],
    read: u32,
}

/// Одна таблица: где она, столбцы и несколько строк.
#[allow(clippy::too_many_arguments)]
fn table<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    map: &mut String,
    left: u32,
    lines: &Lines<'_>,
    block: Block,
    whole: bool,
    brief: bool,
) {
    let number = |n: usize| u32::try_from(n).unwrap_or(0);
    let rows = lines.cells;
    let row = |r: usize| lines.numbers.get(r).copied().unwrap_or(0);
    let column = |c: usize| left + number(c);
    let total = |r: usize| total_row(&rows[r][block.left..=block.right]);
    let data: Vec<usize> = (block.head + 1..=block.end)
        .filter(|&r| !total(r))
        .collect();
    let _ = write!(
        map,
        "\nTABLE {}:{}, header in row {}, data rows {}-{}.\nColumns:",
        address(column(block.left), row(block.head)),
        address(column(block.right), row(block.end)),
        row(block.head),
        data.first().map_or(0, |&r| row(r)),
        data.last().map_or(0, |&r| row(r)),
    );
    // Бесплатному облаку слова шапки уходят, только если это точно шапка: над числами стоят
    // одни слова. Иначе первой строкой ушли бы сами данные.
    let named = !brief
        || (rows[block.head][block.left..=block.right]
            .iter()
            .all(|c| c.number.is_none())
            && data.iter().any(|&r| {
                rows[r][block.left..=block.right]
                    .iter()
                    .any(|c| c.number.is_some())
            }));
    for c in block.left..=block.right {
        let cells: Vec<&Cell> = data.iter().map(|&r| &rows[r][c]).collect();
        let numbers = cells.iter().filter(|x| x.number.is_some()).count();
        let texts = cells
            .iter()
            .filter(|x| x.number.is_none() && !x.text.is_empty())
            .count();
        let kind = match (numbers, texts) {
            (0, 0) => "empty",
            (n, t) if n >= t => "number",
            _ => "text",
        };
        let _ = write!(
            map,
            "\n{} \"{}\" {kind}",
            letters(column(c)),
            if named {
                clip(&rows[block.head][c].text)
            } else {
                String::new()
            }
        );
        if let (Some(&first), Some(&last)) = (data.first(), data.last()) {
            let span = format!(
                "{}:{}",
                address(column(c), row(first)),
                address(column(c), row(last))
            );
            let format = s
                .obj(sheet, "Range", &[Val::Str(span)])
                .and_then(|r| s.text(&r, "NumberFormat"));
            if let Ok(format) = format
                && format != "General"
            {
                let _ = write!(map, " format \"{}\"", clip(&format));
            }
            // Сводка по всему столбцу: дыра в середине видна и без самих значений.
            if whole {
                let _ = write!(map, "; {}", summary(&cells, column(c), row(first)));
                if !brief {
                    map.push_str(&oddities(&cells, column(c), row(first)));
                }
            }
        }
        if !brief
            && let Some((r, cell)) = data
                .iter()
                .map(|&r| (r, &rows[r][c]))
                .find(|(_, x)| !x.formula.is_empty())
        {
            let at = address(column(c), row(r));
            let _ = write!(map, "; {at}: {}", clip(&cell.formula));
        }
    }
    if brief {
        return;
    }
    let mut seen = std::collections::HashSet::new();
    let twice = data.iter().filter(|&&r| {
        let line = rows[r][block.left..=block.right].iter();
        !seen.insert(
            line.map(|c| c.text.trim().to_lowercase())
                .collect::<Vec<_>>(),
        )
    });
    let twice = twice.count();
    if twice > 0 {
        let _ = write!(map, "\nRows repeating an earlier row: {twice}");
    }
    // Небольшая таблица показывается целиком: по трём строкам мозг не проверит свою работу.
    let long = |c: &Cell| c.text.chars().count().min(LONG_CHARS) + 3;
    let shown = rows[block.head + 1..=block.end].iter();
    let shown = shown.flat_map(|line| &line[block.left..=block.right]);
    let small = whole && shown.map(long).sum::<usize>() <= SMALL;
    let chars = if small { LONG_CHARS } else { MAX_CHARS };
    map.push_str("\nRows:");
    for (r, line) in (block.head + 1..).zip(&rows[block.head + 1..=block.end]) {
        // Первые три, итоговые и самая последняя; у большого листа — ещё нижний кусок.
        if small || r <= block.head + 3 || r == block.end || number(r) >= lines.read || total(r) {
            let cells: Vec<String> = line[block.left..=block.right]
                .iter()
                .map(|c| clip_to(&c.text, chars))
                .collect();
            let _ = write!(map, "\n{}: {}", row(r), cells.join(" | "));
        }
    }
}
