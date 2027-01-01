//! Отделка своего листа кодом: то, что отличает профессиональную таблицу, делается без мозга и
//! одинаково для любой просьбы. Свой новый лист и лист хозяина, пустой до задания: занятый лист
//! хозяина не трогается.
//! Отделка не обязательна: не вышедший шаг пропускается.

use super::excel::Sheet;
use super::excel_backup::Kept;
use super::{Com, Res, Session, Val, rgb};
use crate::ops::{Op, address};

/// Больше лист не читается: отделка нужна таблице, а не выгрузке.
const MAX_ROWS: usize = 2000;
const MAX_COLS: usize = 30;
/// Ширины столбцов в знаках.
const NARROW: f64 = 9.0;
const WIDE: f64 = 50.0;
/// Шире этого лист печатается боком (пункты).
const PORTRAIT: f64 = 520.0;
/// Вводимое хозяином — тёмно-синим: так его отличают от посчитанного.
const INPUT: &str = "#1F4E9E";

struct Cell {
    formula: bool,
    number: Option<f64>,
    text: String,
}

impl Cell {
    const fn filled(&self) -> bool {
        self.formula || self.number.is_some() || !self.text.is_empty()
    }
}

/// Где на листе таблица; номера строк и столбцов листа с единицы.
#[derive(Debug, PartialEq, Eq)]
struct Layout {
    head: u32,
    last: u32,
    left: u32,
    right: u32,
}

fn filled(row: &[Cell]) -> usize {
    row.iter().filter(|c| c.filled()).count()
}

/// Шапка — первая строка хотя бы с двумя подписями; таблица идёт до пустой строки.
fn layout(rows: &[Vec<Cell>], left: u32, top: u32) -> Option<(usize, usize, Layout)> {
    let head = rows.iter().position(|row| {
        row.iter()
            .filter(|c| !c.formula && c.number.is_none() && !c.text.is_empty())
            .count()
            >= 2
    })?;
    let end = head
        + 1
        + rows[head + 1..]
            .iter()
            .take_while(|r| filled(r) > 0)
            .count();
    let used: Vec<usize> = (0..rows[head].len())
        .filter(|c| rows[head..end].iter().any(|r| r[*c].filled()))
        .collect();
    let (first, last) = (*used.first()?, *used.last()?);
    let row = |n: usize| top + u32::try_from(n).unwrap_or(0);
    let column = |n: usize| left + u32::try_from(n).unwrap_or(0);
    Some((
        head,
        end,
        Layout {
            head: row(head),
            last: row(end - 1),
            left: column(first),
            right: column(last),
        },
    ))
}

fn is_total(row: &[Cell]) -> bool {
    row.iter().find(|c| c.filled()).is_some_and(|c| {
        let word = c.text.trim().to_lowercase();
        ["итого", "итог", "всего", "total"]
            .iter()
            .any(|t| word.starts_with(t))
    })
}

/// Формат чисел столбца по его шапке и значениям; `None` — оставить как есть.
fn number_format(head: &str, numbers: &[f64]) -> Option<&'static str> {
    if numbers.is_empty() {
        return None;
    }
    let head = head.to_lowercase();
    // Проценты и доли не угадываются: их вид задаёт мозг.
    if head.contains('%') || head.contains("доля") {
        return None;
    }
    if head.contains("дата") || head.contains("срок") {
        return numbers
            .iter()
            .all(|n| (30_000.0..80_000.0).contains(n))
            .then_some("dd.mm.yyyy");
    }
    // Годы и номера без разделителя тысяч.
    let plain = head.contains("год") || head.contains('№') || head.contains("номер");
    if plain || numbers.iter().all(|n| (1900.0..=2100.0).contains(n)) {
        return None;
    }
    if numbers.iter().any(|n| n.fract().abs() > 1e-9) {
        // Доли без формата не угадываются: это мог быть процент.
        return numbers.iter().any(|n| n.abs() >= 1.0).then_some("#,##0.00");
    }
    numbers.iter().any(|n| n.abs() >= 1000.0).then_some("#,##0")
}

fn read<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Res<Vec<Vec<Cell>>> {
    let formulas = s.grid(range, "Formula")?;
    let values = s.grid(range, "Value2")?;
    Ok(formulas
        .iter()
        .zip(&values)
        .take(MAX_ROWS)
        .map(|(f, v)| {
            f.iter()
                .zip(v)
                .take(MAX_COLS)
                .map(|(f, v)| Cell {
                    formula: matches!(f, Val::Str(t) if t.starts_with('=')),
                    number: match v {
                        Val::Num(n) => Some(*n),
                        Val::Int(i) => Some(f64::from(*i)),
                        _ => None,
                    },
                    text: match v {
                        Val::Str(t) => t.clone(),
                        _ => String::new(),
                    },
                })
                .collect()
        })
        .collect())
}

fn span(left: u32, top: u32, right: u32, bottom: u32) -> String {
    format!("{}:{}", address(left, top), address(right, bottom))
}

/// Число свойства, не заданное мозгом: чёрный текст, общий формат.
fn general<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> bool {
    s.text(range, "NumberFormat")
        .is_ok_and(|f| f == "General" || f == "Основной")
}

impl<O: Clone> Sheet<O> {
    /// Довести свой новый лист. `ops` — что просил мозг: заданное им не переделывается.
    pub(super) fn polish<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, ops: &[Op]) {
        let own = self.table.is_none() && self.backup.is_none();
        if self.locked.is_some() || !(own || self.blank) {
            return;
        }
        self.added.polished = self.blank;
        let _ = self.finish_table(s, ops);
    }

    fn finish_table<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, ops: &[Op]) -> Res<()> {
        let used = s.obj(&self.sheet, "UsedRange", &[])?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let corner = |name| s.number(&used, name).map(|n| n.max(1.0) as u32);
        let (left, top) = (corner("Column")?, corner("Row")?);
        let rows = read(s, &used)?;
        let Some((head, end, table)) = layout(&rows, left, top) else {
            return Ok(());
        };
        let whole = self.range(s, &span(table.left, table.head, table.right, table.last))?;
        let listed = s
            .obj(&self.sheet, "ListObjects", &[])
            .and_then(|l| s.number(&l, "Count"))
            .is_ok_and(|n| n > 0.0);
        if !listed {
            let line = self.range(s, &span(table.left, table.head, table.right, table.head))?;
            let _ = s.set(&line, &["Font"], "Bold", Val::Bool(true));
            let _ = s.set(&line, &["Interior"], "Color", Val::Int(rgb("#E2E8F0")));
        }
        // Название над таблицей; строки под ним — пояснения, их вид не меняется.
        if top < table.head {
            let title = self.range(s, &address(left, top))?;
            let _ = s.set(&title, &["Font"], "Bold", Val::Bool(true));
            let _ = s.set(&title, &["Font"], "Size", Val::Int(14));
        }
        self.columns(s, &rows[head..end], left, &table);
        for (r, row) in (table.head..).zip(&rows[head..end]) {
            if r > table.head && is_total(row) {
                let line = self.range(s, &span(table.left, r, table.right, r))?;
                let _ = s.set(&line, &["Font"], "Bold", Val::Bool(true));
                // xlEdgeTop = 8, xlContinuous = 1.
                if let Ok(edge) = s.obj(&line, "Borders", &[Val::Int(8)]) {
                    let _ = s.put(&edge, "LineStyle", Val::Int(1));
                }
            }
        }
        if !ops.iter().any(|o| matches!(o, Op::Freeze { .. })) {
            self.added.frozen = self.freeze_under(s, table.head).is_ok() && self.blank;
        }
        let _ = Self::widths(s, &whole);
        let _ = self.charts_aside(s);
        if !ops.iter().any(|o| matches!(o, Op::Page { .. })) {
            let _ = self.printing(s, table.head);
        }
        Ok(())
    }

    /// Форматы чисел и цвет вводимого по столбцам; `rows` — шапка и всё под ней.
    fn columns<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        rows: &[Vec<Cell>],
        left: u32,
        table: &Layout,
    ) {
        let data = &rows[1..];
        if data.is_empty() {
            return;
        }
        let computed = data.iter().flatten().any(|c| c.formula);
        for (i, header) in rows[0].iter().enumerate() {
            // Строки прочитаны от края занятой области, а не от первой подписи шапки.
            let column = left + u32::try_from(i).unwrap_or(0);
            if column < table.left || column > table.right {
                continue;
            }
            let plain: Vec<&Cell> = data
                .iter()
                .filter(|row| !is_total(row))
                .filter_map(|row| row.get(i))
                .collect();
            let numbers: Vec<f64> = data.iter().filter_map(|row| row.get(i)?.number).collect();
            let below = span(column, table.head + 1, column, table.last);
            let Ok(range) = self.range(s, &below) else {
                continue;
            };
            if let Some(format) = number_format(&header.text, &numbers)
                && general(s, &range)
            {
                let _ = s.put(&range, "NumberFormat", Val::Str(format.to_owned()));
            }
            // Целиком вводимый числовой столбец рядом с посчитанными.
            let typed = plain.iter().any(|c| c.number.is_some())
                && plain.iter().all(|c| !c.formula && c.text.is_empty());
            if computed && typed {
                let rows = data.iter().take_while(|row| !is_total(row)).count();
                let last = table.head + u32::try_from(rows).unwrap_or(0);
                if let Ok(input) = self.range(s, &span(column, table.head + 1, column, last))
                    && s.path(&input, &["Font"])
                        .and_then(|font| s.number(&font, "Color"))
                        .is_ok_and(|color| color < 0.5)
                {
                    let _ = s.set(&input, &["Font"], "Color", Val::Int(rgb(INPUT)));
                }
            }
        }
    }

    fn freeze_under<C: Com<Obj = O>>(&self, s: &Session<'_, C>, head: u32) -> Res<()> {
        let window = self.own_window(s)?;
        s.put(&window, "FreezePanes", Val::Bool(false))?;
        s.put(&window, "SplitColumn", Val::Int(0))?;
        s.put(
            &window,
            "SplitRow",
            Val::Int(i32::try_from(head).unwrap_or(1)),
        )?;
        s.put(&window, "FreezePanes", Val::Bool(true))
    }

    /// Ширины по самой таблице (длинное название над ней столбец не распирает), в пределах.
    fn widths<C: Com<Obj = O>>(s: &Session<'_, C>, table: &O) -> Res<()> {
        let columns = s.obj(table, "Columns", &[])?;
        s.call(&columns, "AutoFit", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&columns, "Count")? as i32;
        for i in 1..=count.min(30) {
            let column = s.obj(&columns, "Item", &[Val::Int(i)])?;
            let width = s.number(&column, "ColumnWidth")?;
            // Отбивка по краям: впритык к тексту читается плохо.
            let wanted = (width + 2.0).clamp(NARROW, WIDE);
            s.put(&column, "ColumnWidth", Val::Num(wanted))?;
            if width + 2.0 > WIDE {
                let _ = s.put(&column, "WrapText", Val::Bool(true));
            }
        }
        Ok(())
    }

    /// Диаграммы встают правее данных, одна под другой: после подгонки ширин они их не закрывают.
    fn charts_aside<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<()> {
        let charts = s.obj(&self.sheet, "ChartObjects", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&charts, "Count")? as i32;
        if count < 1 {
            return Ok(());
        }
        let used = s.obj(&self.sheet, "UsedRange", &[])?;
        let edge = s.number(&used, "Left")? + s.number(&used, "Width")?;
        let mut top = s.number(&used, "Top")?;
        for i in 1..=count.min(10) {
            let chart = s.obj(&self.sheet, "ChartObjects", &[Val::Int(i)])?;
            s.put(&chart, "Left", Val::Num(edge + 18.0))?;
            s.put(&chart, "Top", Val::Num(top))?;
            top += s.number(&chart, "Height")? + 12.0;
        }
        Ok(())
    }

    /// Печать: по ширине на одну страницу, шапка на каждой.
    fn printing<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, head: u32) -> Res<()> {
        let used = s.obj(&self.sheet, "UsedRange", &[])?;
        // Ширина не прочлась: лист остаётся стоя, остальное ставится всё равно.
        let wide = s.number(&used, "Width").is_ok_and(|w| w > PORTRAIT);
        // Без этого каждое свойство страницы отдельно ходит к принтеру.
        let quiet = s.put(&self.app, "PrintCommunication", Val::Bool(false));
        let done = s.obj(&self.sheet, "PageSetup", &[]).and_then(|setup| {
            // Пустой лист хозяина: прежние настройки печати для «верни».
            if self.blank {
                let mut names = vec!["Zoom", "FitToPagesWide", "FitToPagesTall", "PrintTitleRows"];
                if wide {
                    names.push("Orientation");
                }
                for name in names {
                    if let Some(was) = Kept::read(&s.call(&setup, name, &[])?)
                        && !self.added.page.iter().any(|(n, _)| *n == name)
                    {
                        self.added.page.push((name, was));
                    }
                }
            }
            if wide {
                // xlLandscape = 2.
                s.put(&setup, "Orientation", Val::Int(2))?;
            }
            s.put(&setup, "Zoom", Val::Bool(false))?;
            s.put(&setup, "FitToPagesWide", Val::Int(1))?;
            s.put(&setup, "FitToPagesTall", Val::Bool(false))?;
            s.put(
                &setup,
                "PrintTitleRows",
                Val::Str(format!("${head}:${head}")),
            )
        });
        if quiet.is_ok() {
            let _ = s.put(&self.app, "PrintCommunication", Val::Bool(true));
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, number_format};

    fn text(t: &str) -> Cell {
        Cell {
            formula: false,
            number: None,
            text: t.to_owned(),
        }
    }

    /// Таблица под названием находится, а годы, номера и доли не получают чужой формат.
    #[test]
    fn the_table_is_found_and_numbers_are_told_apart() {
        let empty = || text("");
        let rows = vec![
            vec![text("Бюджет на год"), empty()],
            vec![empty(), empty()],
            vec![text("Статья"), text("Сумма")],
            vec![text("Аренда"), text("")],
            vec![empty(), empty()],
        ];
        let (head, end, table) = super::layout(&rows, 1, 1).unwrap();
        assert_eq!((head, end, table.head, table.last), (2, 4, 3, 4));
        assert_eq!(number_format("Год", &[2024.0, 2025.0]), None);
        assert_eq!(number_format("№", &[1500.0]), None);
        assert_eq!(number_format("Доля", &[0.25]), None);
        assert_eq!(number_format("Дата", &[46_000.0]), Some("dd.mm.yyyy"));
        assert_eq!(number_format("Сумма", &[1200.0, 40.0]), Some("#,##0"));
    }
}
