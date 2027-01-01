//! Сводка по двум признакам: строки по одному столбцу, столбцы по другому, итоги там и там.

use super::super::excel::Sheet;
use super::super::excel_data::{Table, missing};
use super::super::excel_edit::{letters, refuse};
use super::super::excel_shape::shown_value;
use super::super::{Com, ComError, Res, Session, Val};
use super::summary::{Parts, dress};
use super::{Group, NO_VALUE, exact, groups, without_value};
use crate::ops::{Func, address};

/// Больше столбцов в сводке не делаем.
const MAX_ACROSS: usize = 30;
/// Столько строк таблицы суммарно просматривают формулы сводки: больше тормозило бы каждую
/// правку хозяина.
const MAX_SCANNED: usize = 5_000_000;

/// Второй признак: столбец, его формат, значения и сколько строк без значения.
pub(super) struct Across<O> {
    pub(super) column: u32,
    area: String,
    header: String,
    format: String,
    found: Vec<Group<O>>,
    rest: usize,
}

impl<O> Across<O> {
    /// Тот же признак с адресом его столбца на листе хозяина.
    pub(super) fn placed(mut self, area: impl Fn(u32) -> String) -> Self {
        self.area = area(self.column);
        self
    }
}

impl<O: Clone> Sheet<O> {
    /// Второй столбец берётся из той же таблицы; порядок значений как в ней.
    pub(super) fn across<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        table: &Table,
        name: &str,
        rows: usize,
    ) -> Res<Across<O>> {
        let column = table
            .column(name)
            .ok_or_else(|| ComError::Failed(missing(name)))?;
        let values = s.grid(&self.data(s, table, column)?, "Value2")?;
        let found = groups(&values);
        if found.is_empty() {
            return Err(refuse("в этом столбце нет значений"));
        }
        if found.len() > MAX_ACROSS || found.len() * rows * values.len() > MAX_SCANNED {
            return Err(refuse("слишком много разных значений для столбцов"));
        }
        Ok(Across {
            column,
            area: String::new(),
            header: table.header(column).to_owned(),
            format: self.format_of(s, table, column)?,
            rest: without_value(&found, values.len()).len(),
            found,
        })
    }
}

/// Пустое пересечение остаётся пустым, что посчитано, сказано в углу. Всё формулами на лист хозяина.
pub(super) fn fill<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    parts: &Parts<C::Obj>,
    across: &Across<C::Obj>,
) -> Res<()> {
    let cell = |at: String| s.obj(sheet, "Range", &[Val::Str(at)]);
    let formula = |at: String, f: String| s.put(&cell(at)?, "Formula", Val::Str(f));
    let words = |at: String, t: &str| s.put(&cell(at)?, "Value2", exact(t));
    let look = |at: String, f: &str| s.put(&cell(at)?, "NumberFormat", Val::Str(f.to_owned()));
    let count = |n: usize| u32::try_from(n).unwrap_or(0);
    let measure = parts.measures.first();
    let last = 1 + count(parts.found.len());
    let bottom = last + 1 + u32::from(parts.rest > 0);
    let right = 1 + count(across.found.len());
    let total = letters(right + 1 + u32::from(across.rest > 0));
    let end = letters(right);
    let what = measure.map_or("количество", |m| m.title.as_str());
    let corner = format!("{} / {}: {what}", parts.header, across.header);
    words("A1".to_owned(), &corner)?;
    look(format!("B1:{end}1"), &across.format)?;
    for (column, group) in (2..).zip(&across.found) {
        s.put(&cell(address(column, 1))?, "Value2", group.written())?;
    }
    for (row, group) in (2..).zip(&parts.found) {
        s.put(&cell(address(1, row))?, "Value2", group.written())?;
    }
    look(format!("A2:A{last}"), &parts.format)?;
    let row_is = parts.key.is("$A2");
    let column_is = |cell: &str| format!("--({}={cell})", across.area);
    // Счёт должен сойтись с таблицей по обеим сторонам: «7» числом и текстом Excel считает врозь.
    let agrees = |at: String, group: &Group<C::Obj>| -> Res<bool> {
        let got = s.call(&cell(at)?, "Value2", &[])?;
        Ok(shown_value(&got) == group.rows.len().to_string())
    };
    let mut same = true;
    formula(
        format!("{total}2:{total}{last}"),
        format!("=SUMPRODUCT({row_is})"),
    )?;
    for (row, group) in (2..).zip(&parts.found) {
        same &= agrees(format!("{total}{row}"), group)?;
    }
    for (column, group) in (2..).zip(&across.found) {
        let l = letters(column);
        let f = format!("=SUMPRODUCT({})", column_is(&format!("{l}$1")));
        formula(format!("{l}{bottom}"), f)?;
        same &= agrees(format!("{l}{bottom}"), group)?;
    }
    if !same {
        return Err(refuse("счёт строк в сводке не сошёлся с таблицей"));
    }
    let value = |conditions: &str| value(parts, conditions);
    let inside = format!("{row_is},{}", column_is("B$1"));
    formula(format!("B2:{end}{last}"), value(&inside))?;
    formula(format!("{total}2:{total}{last}"), value(&row_is))?;
    formula(format!("B{bottom}:{end}{bottom}"), value(&column_is("B$1")))?;
    formula(format!("{total}{bottom}"), value(""))?;
    // Строки без значения: остаток от итога, чтобы суммы сходились; у среднего остатка нет.
    let average = parts.func == Func::Average && measure.is_some();
    let left = |all: String, part: String| format!("=ROUND({all}-SUM({part}),6)");
    if across.rest > 0 {
        let l = letters(right + 1);
        words(format!("{l}1"), NO_VALUE)?;
        if average {
            words(format!("{l}2"), "—")?;
        } else {
            let f = left(format!("{total}2"), format!("B2:{end}2"));
            formula(format!("{l}2:{l}{bottom}"), f)?;
        }
    }
    words(format!("{total}1"), "Итого")?;
    if parts.rest > 0 {
        let row = last + 1;
        words(format!("A{row}"), NO_VALUE)?;
        if average {
            words(format!("B{row}"), "—")?;
        } else {
            let f = left(format!("B{bottom}"), format!("B2:B{last}"));
            formula(format!("B{row}:{total}{row}"), f)?;
        }
    }
    words(format!("A{bottom}"), "Итого")?;
    if let Some(measure) = measure {
        let format = match measure.format.as_str() {
            "General" if average => "#,##0.00",
            same => same,
        };
        look(format!("B2:{total}{bottom}"), format)?;
    }
    dress(s, sheet, &total, bottom)
}

/// Значение при условиях (без них по всей таблице); нет ни одной строки, значит, пусто.
fn value<O>(parts: &Parts<O>, conditions: &str) -> String {
    let rows = if conditions.is_empty() {
        format!("ROWS({})", parts.key.area)
    } else {
        format!("SUMPRODUCT({conditions})")
    };
    let Some(measure) = parts.measures.first() else {
        return format!("=IF({rows}=0,\"\",{rows})");
    };
    let comma = if conditions.is_empty() { "" } else { "," };
    let data = &measure.area;
    let product = parts
        .times
        .as_ref()
        .map_or_else(|| data.clone(), |t| format!("{data},{t}"));
    let sum = format!("SUMPRODUCT({conditions}{comma}{product})");
    if parts.func == Func::Average {
        let numbers = format!("SUMPRODUCT({conditions}{comma}--ISNUMBER({data}))");
        format!("=IFERROR({sum}/{numbers},\"\")")
    } else {
        format!("=IF({rows}=0,\"\",{sum})")
    }
}
