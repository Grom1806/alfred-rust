//! Сводка на новом листе: строка на каждое значение столбца, суммы по числовым столбцам. Всё
//! формулами на лист хозяина: поменяет данные, поменяется и сводка.

use super::super::excel::{Sheet, fill_chart, place_chart};
use super::super::excel_data::{Table, missing};
use super::super::excel_edit::{Shown, letters, refuse};
use super::super::excel_shape::shown_value;
use super::super::{Com, ComError, Res, Session, Val, rgb};
use super::period::Key;
use super::{Group, MAX_GROUPS, NO_VALUE, exact, groups, summable, without_value};
use crate::ops::{Chart, ChartKind, Func, Period, address};

/// Чего хотят от сводки.
pub(in crate::drive) struct Wish<'a> {
    pub(in crate::drive) by: &'a str,
    pub(in crate::drive) period: Option<Period>,
    pub(in crate::drive) across: Option<&'a str>,
    pub(in crate::drive) columns: &'a [String],
    pub(in crate::drive) func: Func,
    pub(in crate::drive) name: Option<&'a str>,
    /// Столбец порядка и большие ли сверху.
    pub(in crate::drive) sort: Option<(&'a str, bool)>,
    pub(in crate::drive) times: Option<&'a str>,
    pub(in crate::drive) chart: Option<ChartKind>,
    pub(in crate::drive) chart_columns: &'a [String],
}

/// Столбец чисел: где лежит, как назван в сводке и его формат.
pub(super) struct Measure {
    pub(super) area: String,
    pub(super) title: String,
    pub(super) format: String,
}

/// Из чего сводка: все адреса уже с именем листа хозяина.
pub(super) struct Parts<O> {
    pub(super) key: Key,
    pub(super) header: String,
    pub(super) format: String,
    pub(super) found: Vec<Group<O>>,
    /// Строк без значения.
    pub(super) rest: usize,
    pub(super) measures: Vec<Measure>,
    pub(super) func: Func,
    /// Множитель к каждому столбцу чисел.
    pub(super) times: Option<String>,
}

/// Буква столбца чисел сводки: первые два заняты значением и количеством.
fn measure_letter(i: usize) -> String {
    letters(3 + u32::try_from(i).unwrap_or(0))
}

fn column_of(table: &Table, name: &str) -> Res<u32> {
    table
        .column(name)
        .ok_or_else(|| ComError::Failed(missing(name)))
}

impl<O: Clone> Sheet<O> {
    pub(in crate::drive) fn summary<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        wish: &Wish<'_>,
    ) -> Res<()> {
        let (table, at, values) = self.grouped(s, wish.by)?;
        if wish.period.is_some() {
            self.usual_days(s)?;
        }
        let values = super::period::starts(values, wish.period)?;
        let mut found = groups(&values);
        if found.is_empty() {
            return Err(refuse("в этом столбце нет значений"));
        }
        if found.len() > MAX_GROUPS {
            return Err(refuse("слишком много разных значений для сводки"));
        }
        if wish.period.is_some() {
            super::period::in_time(&mut found);
        }
        let across = match wish.across {
            Some(name) => Some(self.across(s, &table, name, found.len())?),
            None => None,
        };
        let skip = across.as_ref().map(|across| across.column);
        let wanted = self.measured(s, &table, wish, (at, skip))?;
        if across.is_some() && wanted.len() > 1 {
            let names: Vec<&str> = wanted.iter().map(|c| table.header(*c)).collect();
            return Err(ComError::Failed(format!(
                "назовите в columns один столбец для сводки: {}",
                names.join(", ")
            )));
        }
        let source = s.text(&self.sheet, "Name")?.replace('\'', "''");
        let area = |column: u32| {
            let l = letters(column);
            format!("'{source}'!${l}${}:${l}${}", table.top + 1, table.last)
        };
        let times = match wish.times {
            Some(name) => {
                let column = self.multiplier(s, &table, name)?;
                Some((area(column), table.header(column).to_owned()))
            }
            None => None,
        };
        let mut measures = Vec::with_capacity(wanted.len());
        for column in &wanted {
            let title = table.header(*column);
            measures.push(Measure {
                area: area(*column),
                title: times
                    .as_ref()
                    .map_or_else(|| title.to_owned(), |(_, by)| format!("{title} × {by}")),
                format: self.format_of(s, &table, *column)?,
            });
        }
        let parts = Parts {
            key: Key {
                area: area(at),
                period: wish.period,
            },
            header: super::period::title(wish.period, table.header(at)),
            format: match wish.period {
                Some(period) => super::period::format(period).to_owned(),
                None => self.format_of(s, &table, at)?,
            },
            rest: without_value(&found, values.len()).len(),
            found,
            measures,
            func: wish.func,
            times: times.map(|(area, _)| area),
        };
        let order = match wish.sort {
            None => None,
            Some((name, desc)) => match table.column(name) {
                Some(column) if column == at => Some((None, desc)),
                Some(column) => match wanted.iter().position(|c| *c == column) {
                    Some(i) => Some((Some(measure_letter(i)), desc)),
                    None => return Err(refuse("столбца для порядка нет в сводке")),
                },
                // Столбец с количеством строк есть только в самой сводке.
                None if name.to_lowercase().starts_with("колич") => {
                    Some((Some("B".to_owned()), desc))
                }
                None => return Err(ComError::Failed(missing(name))),
            },
        };
        let across = across.map(|across| across.placed(area));
        let sheet = self.fresh_sheet(s, self.sheet.clone(), wish.name.unwrap_or("Сводка"))?;
        let filled = match &across {
            Some(across) => super::cross::fill(s, &sheet, &parts, across),
            None => fill_summary(s, &sheet, &parts)
                .and_then(|()| arrange(s, &sheet, &parts, order.as_ref())),
        };
        // Без диаграммы верная сводка остаётся, а об этом говорится.
        let drawn = match wish.chart {
            Some(kind) if filled.is_ok() => {
                let mut places = Vec::new();
                for name in wish.chart_columns {
                    let column = column_of(&table, name)?;
                    places.extend(wanted.iter().position(|c| *c == column));
                }
                chart_beside(s, &sheet, kind, &places, &parts).map_err(|e| match e {
                    ComError::Failed(why) if why == SPOILED => refuse(SPOILED),
                    _ => refuse("сводка готова, диаграмма не вышла"),
                })
            }
            _ => Ok(()),
        };
        // Неверная сводка хуже никакой: свой только что созданный лист убирается.
        let noted = if filled.is_err() && s.delete_own_sheet(&self.app, &sheet).is_ok() {
            self.added.copies.pop();
            Ok(())
        } else {
            self.remember_sheet(s, &sheet)
        };
        let back = s.call(&self.sheet, "Activate", &[]).map(|_| ());
        filled.and(noted).and(drawn).and(back)
    }

    /// Столбцы чисел: названные или все, которые есть смысл складывать.
    fn measured<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        table: &Table,
        wish: &Wish<'_>,
        (at, skip): (u32, Option<u32>),
    ) -> Res<Vec<u32>> {
        // Количество строк есть в сводке всегда: складывать тогда нечего.
        if wish.func == Func::Count {
            return Ok(Vec::new());
        }
        if !wish.columns.is_empty() {
            let mut wanted = Vec::with_capacity(wish.columns.len());
            for name in wish.columns {
                let column = column_of(table, name)?;
                // Число, набранное текстом, сумма молча сочла бы нулём.
                let digits = |v: &Val<O>| matches!(v, Val::Str(t) if t.contains(|c: char| c.is_ascii_digit()));
                let cells = s.grid(&self.data(s, table, column)?, "Value2")?;
                if cells.iter().flatten().any(digits) {
                    return Err(ComError::Failed(format!(
                        "в столбце «{name}» есть числа текстом: сначала clean этого столбца as number"
                    )));
                }
                wanted.push(column);
            }
            return Ok(wanted);
        }
        let mut wanted = Vec::new();
        for column in table.left..=table.right() {
            if column == at || Some(column) == skip || table.header(column).is_empty() {
                continue;
            }
            let data = self.data(s, table, column)?;
            let format = self.format_of(s, table, column)?;
            if Shown::of(&format) == Shown::Plain && summable(&s.grid(&data, "Value2")?) {
                wanted.push(column);
            }
        }
        Ok(wanted)
    }

    /// Столбец множителя: пустой или текстовый молча убавил бы сумму.
    fn multiplier<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        table: &Table,
        name: &str,
    ) -> Res<u32> {
        let column = column_of(table, name)?;
        let cells = s.grid(&self.data(s, table, column)?, "Value2")?;
        let number = |v: &Val<O>| matches!(v, Val::Num(_) | Val::Int(_));
        if cells.iter().all(|line| line.first().is_some_and(number)) {
            Ok(column)
        } else {
            Err(refuse("в столбце с количеством не везде числа"))
        }
    }
}

/// Шапка, строка на значение, итог и вид. Форматы чисел те же, что в таблице хозяина.
/// Строки сравниваются через «=»: у СЧЁТЕСЛИ «*» в значении была бы маской, а «007» — семёркой.
fn fill_summary<C: Com>(s: &Session<'_, C>, sheet: &C::Obj, parts: &Parts<C::Obj>) -> Res<()> {
    let cell = |at: String| s.obj(sheet, "Range", &[Val::Str(at)]);
    let formula = |at: String, f: String| s.put(&cell(at)?, "Formula", Val::Str(f));
    let words = |at: String, t: &str| s.put(&cell(at)?, "Value2", exact(t));
    let (found, rest) = (&parts.found, parts.rest);
    let last = 1 + u32::try_from(found.len()).unwrap_or(0);
    let total = last + 1 + u32::from(rest > 0);
    let keys = &parts.key.area;
    let is = parts.key.is("$A2");
    words("A1".to_owned(), &parts.header)?;
    words("B1".to_owned(), "Количество")?;
    for (row, group) in (2..).zip(found) {
        s.put(&cell(address(1, row))?, "Value2", group.written())?;
    }
    let format = Val::Str(parts.format.clone());
    s.put(&cell(format!("A2:A{last}"))?, "NumberFormat", format)?;
    formula(format!("B2:B{last}"), format!("=SUMPRODUCT({is})"))?;
    // Excel насчитал не столько строк, сколько видно в таблице (число и текст «7» вперемешку).
    let counted = s.grid(&cell(format!("B2:B{last}"))?, "Value2")?;
    let agrees = counted.len() == found.len()
        && counted.iter().zip(found).all(|(line, group)| {
            line.first().map(shown_value) == Some(group.rows.len().to_string())
        });
    if !agrees {
        return Err(refuse("счёт строк в сводке не сошёлся с таблицей"));
    }
    if rest > 0 {
        words(format!("A{}", last + 1), NO_VALUE)?;
        let left = format!("=ROWS({keys})-SUM(B2:B{last})");
        formula(format!("B{}", last + 1), left)?;
    }
    words(format!("A{total}"), "Итого")?;
    formula(format!("B{total}"), format!("=ROWS({keys})"))?;
    let average = parts.func == Func::Average;
    for (at, measure) in (3..).zip(&parts.measures) {
        let l = letters(at);
        let data = &measure.area;
        // Текст в числах `SUMPRODUCT` через запятую считает нулём, как и `SUM`.
        let product = parts
            .times
            .as_ref()
            .map_or_else(|| data.clone(), |t| format!("{data},{t}"));
        let sum = format!("SUMPRODUCT({is},{product})");
        let whole = format!("SUMPRODUCT({product})");
        if average {
            words(format!("{l}1"), &format!("{}, в среднем", measure.title))?;
            let each = format!("{sum}/SUMPRODUCT({is},--ISNUMBER({data}))");
            formula(format!("{l}2:{l}{last}"), format!("=IFERROR({each},\"\")"))?;
            formula(format!("{l}{total}"), format!("=AVERAGE({data})"))?;
        } else {
            words(format!("{l}1"), &measure.title)?;
            formula(format!("{l}2:{l}{last}"), format!("={sum}"))?;
            formula(format!("{l}{total}"), format!("={whole}"))?;
        }
        if rest > 0 {
            let at = format!("{l}{}", last + 1);
            if average {
                words(at, "—")?;
            } else {
                formula(at, format!("=ROUND({whole}-SUM({l}2:{l}{last}),6)"))?;
            }
        }
        let format = match measure.format.as_str() {
            "General" if average => "#,##0.00",
            same => same,
        };
        let body = cell(format!("{l}2:{l}{total}"))?;
        s.put(&body, "NumberFormat", Val::Str(format.to_owned()))?;
    }
    let right = letters(2 + u32::try_from(parts.measures.len()).unwrap_or(0));
    dress(s, sheet, &right, total)
}

/// Шапка и строка итога в цвете, ширины по содержимому.
pub(super) fn dress<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    right: &str,
    total: u32,
) -> Res<()> {
    for (row, fill, ink) in [(1, "#1E3A8A", "#FFFFFF"), (total, "#E2E8F0", "#111827")] {
        let line = s.obj(sheet, "Range", &[Val::Str(format!("A{row}:{right}{row}"))])?;
        s.set(&line, &["Font"], "Bold", Val::Bool(true))?;
        s.set(&line, &["Font"], "Color", Val::Int(rgb(ink)))?;
        s.set(&line, &["Interior"], "Color", Val::Int(rgb(fill)))?;
    }
    let used = s.obj(sheet, "UsedRange", &[])?;
    let all = s.obj(&used, "Columns", &[])?;
    s.call(&all, "AutoFit", &[]).map(|_| ())
}

/// Переставить строки сводки: `order` это столбец чисел (или само значение) и большие ли сверху.
/// Меняются одни названия строк, суммы Excel пересчитывает к ним сам.
fn arrange<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    parts: &Parts<C::Obj>,
    order: Option<&(Option<String>, bool)>,
) -> Res<()> {
    let Some((column, desc)) = order else {
        return Ok(());
    };
    let last = 1 + parts.found.len();
    let mut rows: Vec<(f64, String, &Group<C::Obj>)> = if let Some(l) = column {
        let range = s.obj(sheet, "Range", &[Val::Str(format!("{l}2:{l}{last}"))])?;
        let values = s.grid(&range, "Value2")?;
        parts
            .found
            .iter()
            .zip(&values)
            .map(|(group, line)| {
                let value = match line.first() {
                    Some(Val::Num(n)) => *n,
                    Some(Val::Int(n)) => f64::from(*n),
                    _ => 0.0,
                };
                (value, String::new(), group)
            })
            .collect()
    } else {
        parts
            .found
            .iter()
            .map(|group| {
                let number = group.number().unwrap_or(f64::MAX);
                (number, group.text.to_lowercase(), group)
            })
            .collect()
    };
    rows.sort_by(|a, b| {
        let up = a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1));
        if *desc { up.reverse() } else { up }
    });
    for (row, (_, _, group)) in (2..).zip(rows) {
        let cell = s.obj(sheet, "Range", &[Val::Str(address(1, row))])?;
        s.put(&cell, "Value2", group.written())?;
    }
    Ok(())
}

/// Неудачную диаграмму не удалось и убрать.
const SPOILED: &str = "диаграмма осталась испорченной";

/// Цвета рядов: читаются рядом и на белом.
const SERIES: [&str; 5] = ["#1E3A8A", "#F59E0B", "#0F766E", "#B91C1C", "#6D28D9"];

/// Диаграмма справа от сводки: группы и столбцы чисел `places` (без них первый, а если чисел нет,
/// количество).
fn chart_beside<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    kind: ChartKind,
    places: &[usize],
    parts: &Parts<C::Obj>,
) -> Res<()> {
    let cell = |at: &str| s.obj(sheet, "Range", &[Val::Str(at.to_owned())]);
    // Прочерк среднего у строк без значения на диаграмме был бы нулём.
    let rows = parts.found.len() + usize::from(parts.rest > 0 && parts.func != Func::Average);
    let last = rows + 1;
    let columns: Vec<String> = match places {
        [] if parts.measures.is_empty() => vec!["B".to_owned()],
        [] => vec![measure_letter(0)],
        some => some.iter().map(|i| measure_letter(*i)).collect(),
    };
    let mut names = Vec::new();
    for l in &columns {
        names.push(s.text(&cell(&format!("{l}1"))?, "Value2")?);
    }
    let right = letters(4 + u32::try_from(parts.measures.len()).unwrap_or(0));
    let round = matches!(kind, ChartKind::Pie | ChartKind::Doughnut);
    let spec = Chart {
        id: None,
        x: Some(s.number(&cell(&format!("{right}1"))?, "Left")?),
        y: None,
        w: None,
        h: None,
        kind,
        categories: Vec::new(),
        series: Vec::new(),
        range: None,
        title: Some(format!(
            "{}: {}",
            names.join(" и "),
            parts.header.to_lowercase()
        )),
        colors: if round {
            Vec::new()
        } else {
            let some = SERIES.iter().take(columns.len());
            some.map(|c| (*c).to_owned()).collect()
        },
        labels: columns.len() == 1,
    };
    let mut areas = Vec::new();
    for l in &columns {
        areas.push(Val::Obj(cell(&format!("{l}1:{l}{last}"))?));
    }
    let source = if areas.len() == 1 {
        cell(&format!("{0}1:{0}{last}", columns[0]))?
    } else {
        let program = s.obj(sheet, "Application", &[])?;
        s.obj(&program, "Union", &areas)?
    };
    let shape = place_chart(s, sheet, &spec)?;
    let filled = fill_chart(s, &shape, source, &spec).and_then(|()| {
        // Подписи задаются прямо: годы и номера в первом столбце Excel принял бы за ещё один ряд.
        let chart = s.path(&shape, &["Chart"])?;
        (1..).zip(&columns).try_for_each(|(i, _)| {
            let series = s.obj(&chart, "SeriesCollection", &[Val::Int(i)])?;
            s.put(&series, "XValues", Val::Obj(cell(&format!("A2:A{last}"))?))
        })
    });
    if filled.is_err() {
        // Диаграмма без подписей обманывала бы.
        s.delete_own_shape(&shape).map_err(|_| refuse(SPOILED))?;
    }
    filled
}
