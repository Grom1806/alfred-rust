//! Таблица хозяина и сверка по книге.
//!
//! Сортировка, итоги, новый столбец и оформление меняют сам лист, о котором просил хозяин; перед
//! первой правкой снимается копия для «верни как было» ([`super::excel_backup`]). Столбцы ищутся
//! по шапке, содержимое таблицы мозгу не уходит. После работы ячейки читаются обратно: значения
//! на месте, формулы без ошибок, порядок и итог сходятся.

use super::excel::{Sheet, on_new_sheets, table_style};
use super::excel_backup;
use super::excel_shape::{blocks, total_row};
use super::sheet_map::place;
use super::sheet_map::read_cells;
use super::{Com, ComError, Document, Report, Res, Session, Val};
use crate::ops::{Cell, Func, Op, address, cell_ref};

/// Больше столбцов шапки не читаем.
const MAX_WIDTH: u32 = 50;
/// Больше ячеек таблица хозяина не обрабатывается: копию и отпечаток читают по ячейке.
const MAX_AREA: u32 = 5000;
/// Больше ячеек одного блока не сверяем.
const MAX_CHECKED: usize = 2000;

/// Где на листе лежит таблица.
#[derive(Debug, Clone)]
pub(super) struct Table {
    pub(super) top: u32,
    pub(super) left: u32,
    /// Последняя строка данных (строка «Итого» не в счёт).
    pub(super) last: u32,
    headers: Vec<String>,
    /// Строка итогов: была у хозяина или поставлена нами.
    pub(super) total: Option<u32>,
}

impl Table {
    /// Сколько столбцов у шапки.
    pub(super) fn width(&self) -> u32 {
        u32::try_from(self.headers.len()).unwrap_or(1).max(1)
    }

    /// Столбец по названию из просьбы: точно или по началу слова («по сумме» — «Сумма»).
    pub(super) fn column(&self, name: &str) -> Option<u32> {
        let fold = |s: &str| s.trim().to_lowercase().replace('ё', "е");
        let stem = |s: &str| -> String {
            let n = s.chars().count();
            s.chars().take(n.saturating_sub(2).max(3)).collect()
        };
        let want = fold(name);
        let headers: Vec<String> = self.headers.iter().map(|h| fold(h)).collect();
        let exact = headers.iter().position(|h| *h == want);
        let found = exact.or_else(|| {
            let near: Vec<usize> = (0..headers.len())
                .filter(|&i| !headers[i].is_empty() && stem(&headers[i]) == stem(&want))
                .collect();
            // Два похожих столбца: лучше отказ, чем не тот.
            (near.len() == 1).then(|| near[0])
        })?;
        u32::try_from(found).ok().map(|i| self.left + i)
    }

    /// Название столбца по его номеру на листе.
    pub(super) fn header(&self, column: u32) -> &str {
        column
            .checked_sub(self.left)
            .and_then(|i| self.headers.get(i as usize))
            .map_or("", |h| h.trim())
    }

    pub(super) fn right(&self) -> u32 {
        self.left
            + u32::try_from(self.headers.len())
                .unwrap_or(1)
                .saturating_sub(1)
    }
}

pub(super) fn missing(column: &str) -> String {
    format!("нет столбца «{column}»")
}

/// Названия столбцов, которые задание должно найти в шапке.
fn wanted(ops: &[Op]) -> impl Iterator<Item = &str> + Clone {
    let added = move |name: &str| {
        let name = name.trim().to_lowercase();
        ops.iter()
            .any(|o| matches!(o, Op::AddColumn { header } if header.trim().to_lowercase() == name))
    };
    ops.iter().filter_map(move |o| {
        match o {
            Op::Sort { by, .. } | Op::SplitSheets { by } | Op::Summary { by, .. } => {
                Some(by.as_str())
            }
            Op::Total { column, .. }
            | Op::Clean { column, .. }
            | Op::FormatColumn { column, .. }
            | Op::MoveColumn { column, .. }
            | Op::DeleteColumns { column }
            | Op::HideColumn { column, .. } => Some(column.as_str()),
            Op::Filter { column, .. } => column.as_deref(),
            _ => None,
        }
        .filter(|name| !added(name))
    })
}

fn formula(func: Func) -> &'static str {
    match func {
        Func::Sum => "SUM",
        Func::Average => "AVERAGE",
        Func::Min => "MIN",
        Func::Max => "MAX",
        Func::Count => "COUNT",
    }
}

fn computed(func: Func, values: &[f64]) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    let count = values.len() as f64;
    let sum: f64 = values.iter().sum();
    match func {
        Func::Sum => Some(sum),
        Func::Count => Some(count),
        Func::Average if count > 0.0 => Some(sum / count),
        Func::Average => None,
        Func::Min => values.iter().copied().reduce(f64::min),
        Func::Max => values.iter().copied().reduce(f64::max),
    }
}

fn number<O>(value: &Val<O>) -> Option<f64> {
    match value {
        Val::Num(n) => Some(*n),
        Val::Int(i) => Some(f64::from(*i)),
        _ => None,
    }
}

/// `#ДЕЛ/0!`, `#REF!`… Одни решётки — это узкий столбец, а не ошибка.
fn is_error(text: &str) -> bool {
    text.starts_with('#') && text.chars().any(|c| c != '#')
}

/// Ни значений, ни формул, ни диаграмм и фигур.
fn is_blank<C: Com>(s: &Session<'_, C>, sheet: &C::Obj) -> bool {
    let empty = excel_backup::area(s, sheet)
        .ok()
        .filter(|a| a.rows == 1 && a.cols == 1)
        .and_then(|a| s.obj(sheet, "Range", &[Val::Str(a.span())]).ok())
        .and_then(|cell| s.grid(&cell, "Formula").ok())
        .is_some_and(|grid| {
            grid.iter().flatten().all(|v| match v {
                Val::Empty => true,
                Val::Str(t) => t.is_empty(),
                _ => false,
            })
        });
    empty
        && s.obj(sheet, "Shapes", &[])
            .and_then(|shapes| s.number(&shapes, "Count"))
            .is_ok_and(|n| n < 1.0)
}

impl<O: Clone> Sheet<O> {
    /// Открытый лист хозяина и копия книги. Нет листа или копии — лист не трогается. Нет
    /// таблицы или столбца для правок по шапке — те операции отвечают причиной, а если кроме них
    /// ничего нет, лист не трогается вовсе.
    pub(super) fn on_table<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        doc: &Document<O>,
        ops: &[Op],
        seen: Option<u64>,
    ) -> Res<Self> {
        let active = s.obj(&doc.document, "ActiveSheet", &[])?;
        let mut sheet = Self {
            app: doc.app.clone(),
            sheet: active.clone(),
            table: None,
            backup: None,
            added: excel_backup::Added::default(),
            locked: None,
            blank: false,
            own: Vec::new(),
            onto: None,
            lost: false,
            landed: None,
        };
        if doc.created {
            sheet.locked = Some("нет открытой таблицы".to_owned());
            sheet.table = Some(Err("нет открытой таблицы".to_owned()));
            return Ok(sheet);
        }
        // Правки лягут, но под своим именем хозяин их не сохранит: сказать об этом.
        sheet.added.read_only =
            matches!(s.call(&doc.document, "ReadOnly", &[]), Ok(Val::Bool(true)));
        // Хозяин успел перейти на другой лист: мозг писал не про него.
        if seen.is_some_and(|seen| place(s, &doc.document, &active).ok() != Some(seen)) {
            let why = "открыт другой лист".to_owned();
            sheet.locked = Some(why.clone());
            sheet.table = Some(Err(why));
            return Ok(sheet);
        }
        let table = sheet.read_table(s, wanted(ops)).map_err(|e| e.to_string());
        let table = table.and_then(|t| {
            wanted(ops)
                .find(|name| t.column(name).is_none())
                .map_or(Ok(t), |name| Err(missing(name)))
        });
        // Столбцы могут лежать в разных таблицах листа: тогда каждая правка найдёт свою.
        let table = table.or_else(|why| {
            let found = |n: &str| sheet.read_table(s, std::iter::once(n)).ok();
            let mut names = wanted(ops).peekable();
            let first = names.peek().copied();
            let all = names.all(|n| found(n).is_some_and(|t| t.column(n).is_some()));
            first.filter(|_| all).and_then(found).ok_or(why)
        });
        // Одни правки по шапке без шапки: делать нечего, копия не нужна.
        let only_table = ops.iter().all(|o| {
            matches!(
                o,
                Op::Sort { .. }
                    | Op::AddColumn { .. }
                    | Op::Total { .. }
                    | Op::FormatColumn { .. }
                    | Op::StyleTable { .. }
            )
        });
        match &table {
            Err(why) if only_table => sheet.locked = Some(why.clone()),
            _ => match excel_backup::save(s, &doc.document, &active) {
                Ok(taken) => sheet.backup = Some(taken),
                Err(_) => sheet.locked = Some("не снял копию, таблицу не трогаю".to_owned()),
            },
        }
        sheet.table = Some(table);
        sheet.blank = sheet.backup.is_some() && is_blank(s, &active);
        Ok(sheet)
    }

    /// Лист прошлого дела, чтобы дописать: копия уже есть, новая не снимается.
    pub(super) fn resume<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        app: O,
        sheet: O,
        owner: bool,
    ) -> Self {
        let mut resumed = Self {
            app,
            sheet,
            table: None,
            backup: None,
            added: excel_backup::Added::default(),
            locked: None,
            blank: false,
            own: Vec::new(),
            onto: None,
            lost: false,
            landed: None,
        };
        if owner {
            resumed.table = Some(
                resumed
                    .read_table(s, std::iter::empty())
                    .map_err(|e| e.to_string()),
            );
        }
        resumed
    }

    /// После работы, удачной или нет: запомнить копию для «верни как было» — операция могла
    /// записать часть и сорваться. Лист не прочитался — файл копии всё равно остаётся.
    pub(super) fn keep_backup<C: Com<Obj = O>>(&self, s: &Session<'_, C>, doc: &Document<O>) {
        if let Some(taken) = self.backup.clone() {
            let _ = excel_backup::keep(s, &self.sheet, taken, self.added.clone());
        } else if doc.created && self.table.is_none() {
            // Своя новая книга: «верни как было» закроет её без сохранения.
            let _ = excel_backup::keep_new(s, &doc.document, &self.sheet);
        }
    }

    fn value<C: Com<Obj = O>>(&self, s: &Session<'_, C>, column: u32, row: u32) -> Res<Val<O>> {
        let cell = self.range(s, &address(column, row))?;
        s.call(&cell, "Value2", &[])
    }

    fn shown<C: Com<Obj = O>>(&self, s: &Session<'_, C>, column: u32, row: u32) -> String {
        self.range(s, &address(column, row))
            .and_then(|c| s.text(&c, "Text"))
            .unwrap_or_default()
    }

    /// Таблица с названными в `names` столбцами (иначе первая): на листе их может быть несколько.
    #[allow(clippy::needless_pass_by_value)]
    pub(super) fn read_table<'n, C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        names: impl Iterator<Item = &'n str> + Clone,
    ) -> Res<Table> {
        let area = excel_backup::area(s, &self.sheet)?;
        if area.rows.saturating_mul(area.cols) > MAX_AREA {
            return Err(ComError::Failed("таблица слишком велика".to_owned()));
        }
        let rows = read_cells(s, &self.sheet, area)?;
        let number = |n: usize| u32::try_from(n).unwrap_or(0);
        let tables: Vec<Table> = blocks(&rows)
            .into_iter()
            .filter(|b| b.right - b.left < MAX_WIDTH as usize)
            .map(|b| {
                let total =
                    total_row(&rows[b.end][b.left..=b.right]).then(|| area.top + number(b.end));
                Table {
                    top: area.top + number(b.head),
                    left: area.left + number(b.left),
                    last: area.top + number(b.end) - u32::from(total.is_some()),
                    headers: rows[b.head][b.left..=b.right]
                        .iter()
                        .map(|c| c.text.clone())
                        .collect(),
                    total,
                }
            })
            .collect();
        let wanted = tables
            .iter()
            .position(|t| names.clone().all(|n| t.column(n).is_some()))
            .unwrap_or(0);
        tables
            .into_iter()
            .nth(wanted)
            .ok_or_else(|| ComError::Failed("нет таблицы".to_owned()))
    }

    /// Ячейка, куда дописывается своё (итог, новый столбец), должна быть пустой.
    fn free<C: Com<Obj = O>>(&self, s: &Session<'_, C>, at: &str) -> Res<O> {
        let cell = self.range(s, at)?;
        match s.call(&cell, "Formula", &[])? {
            Val::Empty => Ok(cell),
            Val::Str(t) if t.is_empty() => Ok(cell),
            _ => Err(ComError::Failed(format!("ячейка {at} занята"))),
        }
    }

    pub(super) fn apply_to_table<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &Op,
    ) -> Res<()> {
        let mut table = match &self.table {
            Some(Ok(t)) => t.clone(),
            Some(Err(why)) => return Err(ComError::Failed(why.clone())),
            None => return Err(ComError::Failed("нет таблицы".to_owned())),
        };
        // Названный столбец в другой таблице листа: дело переходит к ней.
        let named = match op {
            Op::Sort { by, .. } | Op::SplitSheets { by } | Op::Summary { by, .. } => {
                Some(by.as_str())
            }
            Op::Total { column, .. } | Op::FormatColumn { column, .. } => Some(column.as_str()),
            _ => None,
        };
        if let Some(name) = named
            && table.column(name).is_none()
            && let Ok(other) = self.read_table(s, std::iter::once(name))
            && other.column(name).is_some()
        {
            table = other;
        }
        let column = |t: &Table, name: &str| {
            t.column(name)
                .ok_or_else(|| ComError::Failed(missing(name)))
        };
        let span =
            |a: u32, from: u32, b: u32, to: u32| format!("{}:{}", address(a, from), address(b, to));
        match op {
            Op::Sort { by, desc } => {
                let key = column(&table, by)?;
                let data =
                    self.range(s, &span(table.left, table.top, table.right(), table.last))?;
                let key = self.range(s, &address(key, table.top))?;
                // Order1: xlAscending = 1, xlDescending = 2; восьмой довод Header: xlYes = 1.
                let order = Val::Int(if *desc { 2 } else { 1 });
                let mut args = vec![Val::Obj(key), order];
                args.extend([const { Val::Missing }; 5]);
                args.push(Val::Int(1));
                s.call(&data, "Sort", &args)?;
            }
            Op::AddColumn { header } => {
                if table.column(header).is_none() {
                    let cell = self.free(s, &address(table.right() + 1, table.top))?;
                    s.put(&cell, "Value2", Val::Str(super::literal(header)))?;
                    s.set(&cell, &["Font"], "Bold", Val::Bool(true))?;
                    table.headers.push(header.clone());
                }
            }
            Op::Total { column: name, func } => {
                let at = column(&table, name)?;
                let row = table.total.unwrap_or(table.last + 1);
                if table.total.is_none() {
                    self.free(s, &address(at, row))?;
                }
                if table.total.is_none() && at != table.left {
                    let label = self.range(s, &address(table.left, row))?;
                    s.put(&label, "Value2", Val::Str("Итого".to_owned()))?;
                    s.set(&label, &["Font"], "Bold", Val::Bool(true))?;
                }
                let cell = self.range(s, &address(at, row))?;
                let over = span(at, table.top + 1, at, table.last);
                let text = format!("={}({over})", formula(*func));
                s.put(&cell, "Formula", Val::Str(text))?;
                s.set(&cell, &["Font"], "Bold", Val::Bool(true))?;
                table.total = Some(row);
            }
            Op::FormatColumn {
                column: name,
                format,
            } => {
                let at = column(&table, name)?;
                let end = table.total.unwrap_or(table.last);
                let range = self.range(s, &span(at, table.top + 1, at, end))?;
                s.put(&range, "NumberFormat", Val::Str(format.clone()))?;
            }
            Op::StyleTable { style } => {
                let lists = s.obj(&self.sheet, "ListObjects", &[])?;
                if s.number(&lists, "Count")? >= 1.0 {
                    let list = s.item(&self.sheet, "ListObjects", 1)?;
                    s.put(
                        &list,
                        "TableStyle",
                        Val::Str(table_style(*style).to_owned()),
                    )?;
                } else {
                    let data =
                        self.range(s, &span(table.left, table.top, table.right(), table.last))?;
                    let name = self.list_object(s, data, *style)?;
                    self.added.lists.push(name);
                }
            }
            _ => return Err(ComError::Failed("не для таблицы".to_owned())),
        }
        self.table = Some(Ok(table));
        Ok(())
    }

    /// Прочитать сделанное обратно. Расхождение попадает в отчёт вместе с адресом ячейки; чего
    /// прочитать не вышло, то не судим.
    pub(super) fn verify<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        ops: &[Op],
        report: &mut Report,
    ) {
        let last_sort = ops.iter().rposition(|o| matches!(o, Op::Sort { .. }));
        let last_insert = ops
            .iter()
            .rposition(|o| matches!(o, Op::InsertRows { .. } | Op::InsertColumns { .. }))
            .unwrap_or(0);
        let elsewhere = on_new_sheets(ops);
        for (i, op) in ops.iter().enumerate() {
            if i < last_insert
                || elsewhere.contains(&i)
                || report.failed.iter().any(|(n, _)| *n == i)
            {
                continue;
            }
            let wrong = match op {
                Op::Range { at, values, .. } => self.wrong_cell(s, at, values),
                Op::Fill { range, .. } => self.wrong_fill(s, range),
                Op::Sort { by, desc } if last_sort == Some(i) => self.wrong_order(s, by, *desc),
                Op::Total { column, func } => self.wrong_total(s, column, *func),
                _ => None,
            };
            if let Some(why) = wrong {
                report.failed.push((i, why));
            }
        }
    }

    fn wrong_cell<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        at: &str,
        values: &[Vec<Cell>],
    ) -> Option<String> {
        let (left, top) = cell_ref(at)?;
        let cells = (top..)
            .zip(values)
            .flat_map(|(r, line)| (left..).zip(line).map(move |(c, v)| (c, r, v)));
        for (c, r, expected) in cells.take(MAX_CHECKED) {
            let here = address(c, r);
            if is_error(&self.shown(s, c, r)) {
                return Some(format!("{here}: ошибка формулы"));
            }
            let Ok(found) = self.value(s, c, r) else {
                continue;
            };
            let lost = match expected {
                Cell::Number(n) => {
                    matches!(found, Val::Empty)
                        || number(&found).is_some_and(|x| (x - n).abs() > 1e-9 * n.abs().max(1.0))
                }
                Cell::Text(t) => !t.is_empty() && matches!(found, Val::Empty),
                Cell::Blank => false,
            };
            if lost {
                return Some(format!("{here}: значение не то"));
            }
        }
        None
    }

    /// Протянутая формула: ошибка (`#ДЕЛ/0!` и прочие) в массиве значений приходит пустотой,
    /// а верная формула пустой не бывает.
    fn wrong_fill<C: Com<Obj = O>>(&self, s: &Session<'_, C>, range: &str) -> Option<String> {
        let rows = s.grid(&self.range(s, range).ok()?, "Value2").ok()?;
        let (left, top) = cell_ref(range.split(':').next()?)?;
        (top..).zip(&rows).find_map(|(r, row)| {
            let bad = (left..).zip(row).find(|(_, v)| matches!(v, Val::Empty))?;
            Some(format!("{}: ошибка формулы", address(bad.0, r)))
        })
    }

    /// Числа столбца в строках данных.
    fn numbers<C: Com<Obj = O>>(&self, s: &Session<'_, C>, t: &Table, column: u32) -> Vec<f64> {
        if t.last <= t.top {
            return Vec::new();
        }
        let span = format!("{}:{}", address(column, t.top + 1), address(column, t.last));
        let Ok(rows) = self.range(s, &span).and_then(|r| s.grid(&r, "Value2")) else {
            return Vec::new();
        };
        rows.iter().flatten().filter_map(number).collect()
    }

    fn wrong_order<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        by: &str,
        desc: bool,
    ) -> Option<String> {
        let t = self.table.as_ref()?.as_ref().ok()?;
        let values = self.numbers(s, t, t.column(by)?);
        let sorted = values
            .windows(2)
            .all(|w| if desc { w[0] >= w[1] } else { w[0] <= w[1] });
        (!sorted).then(|| format!("«{by}»: порядок не тот"))
    }

    fn wrong_total<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        name: &str,
        func: Func,
    ) -> Option<String> {
        let t = self.table.as_ref()?.as_ref().ok()?;
        let (column, row) = (t.column(name)?, t.total?);
        let here = address(column, row);
        if is_error(&self.shown(s, column, row)) {
            return Some(format!("{here}: ошибка формулы"));
        }
        // Несколько итогов делят одну строку: у столбца остаётся последний, он и сверяется.
        let found = number(&self.value(s, column, row).ok()?)?;
        let expected = computed(func, &self.numbers(s, t, column))?;
        ((found - expected).abs() > 1e-6 * expected.abs().max(1.0))
            .then(|| format!("{here}: итог не сходится"))
    }
}

#[cfg(test)]
mod tests;
