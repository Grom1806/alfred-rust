//! Отпечаток листа: по нему видно, меняли ли его после Альфреда.

use super::super::{Com, ComError, Res, Session, Val};
use super::{Area, MAX_PRINTED};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(in crate::drive) fn area<C: Com>(s: &Session<'_, C>, sheet: &C::Obj) -> Res<Area> {
    let used = s.obj(sheet, "UsedRange", &[])?;
    let whole = |v: f64| -> u32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = v.clamp(0.0, 2_000_000.0) as u32;
        n
    };
    let area = Area {
        top: whole(s.number(&used, "Row")?),
        left: whole(s.number(&used, "Column")?),
        rows: whole(s.number(&s.obj(&used, "Rows", &[])?, "Count")?),
        cols: whole(s.number(&s.obj(&used, "Columns", &[])?, "Count")?),
    };
    if area.top == 0 || area.left == 0 || area.rows == 0 || area.cols == 0 {
        return Err(ComError::Failed("нет таблицы".to_owned()));
    }
    Ok(area)
}

pub(super) fn cell<C: Com>(s: &Session<'_, C>, sheet: &C::Obj, at: &str) -> Res<C::Obj> {
    s.obj(sheet, "Range", &[Val::Str(at.to_owned())])
}

pub(in crate::drive) fn mix<O>(hash: &mut DefaultHasher, value: &Val<O>) {
    match value {
        Val::Str(text) => text.hash(hash),
        Val::Num(n) => n.to_bits().hash(hash),
        Val::Int(i) => i.hash(hash),
        Val::Bool(b) => b.hash(hash),
        _ => 0u8.hash(hash),
    }
}

/// Формулы и значения области одним обращением; другой размер ответа — отказ.
pub(super) fn formulas<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    area: Area,
    property: &str,
) -> Res<Vec<Vec<Val<C::Obj>>>> {
    // Один массив на всю область: слишком большую не берём.
    if area.rows.saturating_mul(area.cols) > MAX_PRINTED {
        return Err(ComError::Failed("лист слишком вырос".to_owned()));
    }
    let rows = s.grid(&cell(s, sheet, &area.span())?, property)?;
    let fits =
        rows.len() == area.rows as usize && rows.iter().all(|r| r.len() == area.cols as usize);
    if !fits {
        return Err(ComError::Failed(
            "таблица прочиталась не целиком".to_owned(),
        ));
    }
    Ok(rows)
}

/// Форматы столбца: однородный кусок читается одним вызовом, разнобой делится пополам.
fn mix_formats<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    block: Area,
    hash: &mut DefaultHasher,
) -> Res<()> {
    let format = s.call(&cell(s, sheet, &block.span())?, "NumberFormat", &[])?;
    if matches!(format, Val::Str(_)) || block.rows == 1 {
        (block.top, block.rows, block.left).hash(hash);
        mix(hash, &format);
        return Ok(());
    }
    let half = block.rows / 2;
    mix_formats(
        s,
        sheet,
        Area {
            rows: half,
            ..block
        },
        hash,
    )?;
    let rest = Area {
        top: block.top + half,
        rows: block.rows - half,
        ..block
    };
    mix_formats(s, sheet, rest, hash)
}

/// Форматы чисел области однородными кусками по столбцам.
pub(super) fn number_formats<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    area: Area,
) -> Res<Vec<(Area, String)>> {
    let mut found = Vec::new();
    if area.rows.saturating_mul(area.cols) > MAX_PRINTED {
        return Ok(found);
    }
    let mut blocks: Vec<Area> = (area.left..area.left + area.cols)
        .map(|left| Area {
            left,
            cols: 1,
            ..area
        })
        .collect();
    while let Some(block) = blocks.pop() {
        match s.call(&cell(s, sheet, &block.span())?, "NumberFormat", &[])? {
            Val::Str(format) => found.push((block, format)),
            _ if block.rows > 1 => {
                let half = block.rows / 2;
                blocks.push(Area {
                    rows: half,
                    ..block
                });
                blocks.push(Area {
                    top: block.top + half,
                    rows: block.rows - half,
                    ..block
                });
            }
            _ => {}
        }
    }
    Ok(found)
}

/// Отпечаток листа: где занято, что в ячейках (формулы) и в каком формате.
pub(in crate::drive) fn print<C: Com>(s: &Session<'_, C>, sheet: &C::Obj) -> Res<u64> {
    let area = area(s, sheet)?;
    let mut hash = DefaultHasher::new();
    area.hash(&mut hash);
    for value in formulas(s, sheet, area, "Formula")?.iter().flatten() {
        mix(&mut hash, value);
    }
    for left in area.left..area.left + area.cols {
        let column = Area {
            left,
            cols: 1,
            ..area
        };
        mix_formats(s, sheet, column, &mut hash)?;
    }
    Ok(hash.finish())
}

/// Метка копии листа: ячейки, формат и число фигур и примечаний.
pub(in crate::drive) fn mark<C: Com>(s: &Session<'_, C>, sheet: &C::Obj) -> Res<u64> {
    let mut hash = DefaultHasher::new();
    print(s, sheet)?.hash(&mut hash);
    for collection in ["Shapes", "Comments", "CommentsThreaded"] {
        // Старый Excel не знает веток примечаний: тогда ноль оба раза.
        s.obj(sheet, collection, &[])
            .and_then(|all| s.number(&all, "Count"))
            .map_or(0, f64::to_bits)
            .hash(&mut hash);
    }
    Ok(hash.finish())
}

/// Берут ли формулы других листов данные с листа `name`.
pub(super) fn referenced<C: Com>(s: &Session<'_, C>, book: &C::Obj, name: &str) -> Res<bool> {
    let quoted = name.replace('\'', "''");
    let marks = [format!("{name}!"), format!("{quoted}'!")];
    let sheets = s.obj(book, "Worksheets", &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(&sheets, "Count")? as i32;
    for i in 1..=count {
        let other = s.obj(&sheets, "Item", &[Val::Int(i)])?;
        if s.text(&other, "Name")? == name {
            continue;
        }
        let used = s.obj(&other, "UsedRange", &[])?;
        let found = s.grid(&used, "Formula")?.iter().flatten().any(|v| {
            matches!(v, Val::Str(f) if f.starts_with('=') && marks.iter().any(|m| f.contains(m)))
        });
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}
