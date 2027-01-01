//! Таблица Excel на столе: ячейки карты и правки мозга в них.
//!
//! Раньше после правки мозг видел прежние ячейки, думал, что она не легла, и рисовал её снова: дело
//! шло вдвое дольше, чем с живым Excel, а столбца никто не видел. Правку вида, которого здесь нет,
//! стол называет ([`Sheet::apply`]), и просьба в счёт не идёт.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value as Json;

use super::document::{gather, number, word};
use super::formula::{self, At, Value};

/// Меняют только вид: в карте их не видно, и лечь они могли.
const LOOKS: [&str; 17] = [
    "on_sheet",
    "number_format",
    "cell_style",
    "list_object",
    "conditional",
    "freeze",
    "autofit",
    "filter",
    "hide_column",
    "page",
    "validate",
    "gridlines",
    "borders",
    "format_column",
    "style_table",
    "chart",
    "cannot",
];

/// Правка этого вида столу не по силам: это его пробел, а не ошибка мозга.
pub(in crate::bench) const UNKNOWN: &str = "стол такой правки таблицы не умеет";

/// Открытый лист.
#[derive(Debug, Clone, Default)]
pub(in crate::bench) struct Sheet {
    name: String,
    /// Записанное в ячейках: значение или формула с `=`.
    cells: BTreeMap<(u32, u32), String>,
    /// Листы, с которых ушли на новый: их карты уже готовы.
    behind: Vec<String>,
}

/// Таблица листа: шапка, последняя строка и строка итога под ней.
struct Table {
    left: u32,
    right: u32,
    head: u32,
    end: u32,
    has_total: bool,
}

impl Sheet {
    /// Лист по карте `Лист1!A1:C7`, под которой строки с чертой между ячейками.
    pub(in crate::bench) fn read(map: &str) -> Self {
        let mut sheet = Self {
            name: "Лист1".to_owned(),
            ..Self::default()
        };
        let mut lines = map
            .lines()
            .filter(|line| !line.trim().is_empty())
            .peekable();
        let mut at = (1, 1);
        let head = lines.peek().and_then(|line| line.trim().rsplit_once('!'));
        if let Some((name, (from, _))) = head.and_then(|(n, r)| Some((n, formula::range(r)?))) {
            name.clone_into(&mut sheet.name);
            at = from;
            lines.next();
        }
        for (row, line) in (at.1..).zip(lines) {
            for (col, cell) in (at.0..).zip(line.split('|')) {
                sheet.put((col, row), cell.trim());
            }
        }
        sheet
    }

    /// Карта с числами, а не с формулами: так её видит мозг и с живым Excel.
    pub(in crate::bench) fn map(&self) -> String {
        let mut out: String = self.behind.concat();
        let Some((from, to)) = self.used() else {
            let _ = writeln!(out, "{}!A1:A1", self.name);
            return out;
        };
        let (first, last) = (formula::letters(from.0), formula::letters(to.0));
        let _ = writeln!(out, "{}!{first}{}:{last}{}", self.name, from.1, to.1);
        for row in from.1..=to.1 {
            let cells: Vec<String> = (from.0..=to.0).map(|col| self.shown((col, row))).collect();
            let _ = writeln!(out, "{}", cells.join(" | ").trim_end());
        }
        out
    }

    /// Исполнить правки ответа по порядку. Возвращает, какие не вышли и почему.
    pub(in crate::bench) fn apply(&mut self, reply: &str) -> Vec<String> {
        let from = reply.find(['{', '[']).unwrap_or(reply.len());
        let mut ops = Vec::new();
        let all = serde_json::Deserializer::from_str(&reply[from..]).into_iter::<Json>();
        for value in all.map_while(Result::ok) {
            gather(value, &mut ops);
        }
        ops.iter()
            .filter_map(|op| Some(format!("{}: {}", word(op, "op"), self.one(op).err()?)))
            .collect()
    }

    fn one(&mut self, op: &Json) -> Result<(), String> {
        match word(op, "op") {
            "range" => {
                let (at, _) = formula::range(word(op, "at")).ok_or("место не названо")?;
                let rows = op.get("values").and_then(Json::as_array);
                for (row, cells) in (at.1..).zip(rows.into_iter().flatten()) {
                    for (col, cell) in (at.0..).zip(cells.as_array().into_iter().flatten()) {
                        // Пустое в наборе занятую ячейку не стирает, как и в живой книге.
                        let text = said(cell);
                        if !text.is_empty() {
                            self.put((col, row), &text);
                        }
                    }
                }
            }
            "fill" => {
                let span = formula::range(word(op, "range")).ok_or("диапазон не назван")?;
                self.fill(span, word(op, "formula"));
            }
            "change" => self.change(op)?,
            "add_column" => {
                let table = self.table("")?;
                self.put((table.right + 1, table.head), word(op, "header"));
            }
            "sort" => self.sort(op)?,
            "total" => self.total(op)?,
            "insert_rows" => {
                let from = small(op, "row").ok_or("строка не названа")?;
                let more = small(op, "count").unwrap_or(1);
                self.moved(|(col, row)| Some((col, if row >= from { row + more } else { row })));
            }
            "insert_columns" => {
                let from = column_letter(word(op, "column")).ok_or("столбец не назван")?;
                let more = small(op, "count").unwrap_or(1);
                self.moved(|(col, row)| Some((if col >= from { col + more } else { col }, row)));
            }
            "delete_columns" => {
                let gone = self.column(word(op, "column"))?.0;
                self.without_column(gone);
            }
            "delete_rows" => self.without_rows(op)?,
            "move_column" => self.move_column(op)?,
            "title" => {
                let top = self.table("")?;
                self.moved(|(col, row)| Some((col, if row >= top.head { row + 1 } else { row })));
                self.put((top.left, top.head), word(op, "text"));
            }
            "rename_sheet" => word(op, "name").clone_into(&mut self.name),
            "new_sheet" => {
                self.behind.push(
                    Self {
                        behind: Vec::new(),
                        ..self.clone()
                    }
                    .map(),
                );
                self.cells.clear();
                word(op, "name").clone_into(&mut self.name);
            }
            look if LOOKS.contains(&look) => {}
            _ => return Err(UNKNOWN.to_owned()),
        }
        Ok(())
    }

    fn put(&mut self, at: At, text: &str) {
        let at = (at.1, at.0);
        if text.is_empty() {
            self.cells.remove(&at);
        } else {
            self.cells.insert(at, text.to_owned());
        }
    }

    fn raw(&self, at: At) -> String {
        self.cells.get(&(at.1, at.0)).cloned().unwrap_or_default()
    }

    fn value(&self, at: At) -> Option<Value> {
        formula::count(&|at| self.raw(at), at)
    }

    /// Записанное как есть, у формулы её число, а у непосчитанной сама формула.
    fn shown(&self, at: At) -> String {
        if !self.raw(at).starts_with('=') {
            return self.raw(at);
        }
        self.value(at).map_or_else(|| self.raw(at), |v| v.text())
    }

    fn used(&self) -> Option<(At, At)> {
        let rows = self.cells.keys().map(|(row, _)| *row);
        let cols = self.cells.keys().map(|(_, col)| *col);
        let first = (cols.clone().min()?, rows.clone().min()?);
        Some((first, (cols.max()?, rows.max()?)))
    }

    fn fill(&mut self, (from, to): (At, At), formula: &str) {
        for row in from.1..=to.1 {
            for col in from.0..=to.0 {
                let own = formula::shifted(formula, col - from.0, row - from.1);
                self.put((col, row), &own);
            }
        }
    }

    /// Новые значения на месте старых: формула читает прежние, пустое и формулы не трогает.
    fn change(&mut self, op: &Json) -> Result<(), String> {
        let (from, to) = formula::range(word(op, "range")).ok_or("диапазон не назван")?;
        let was = self.clone();
        for row in from.1..=to.1 {
            for col in from.0..=to.0 {
                let old = was.raw((col, row));
                if old.is_empty() || old.starts_with('=') {
                    continue;
                }
                let own = formula::shifted(word(op, "formula"), col - from.0, row - from.1);
                // Место вне листа: сама ячейка читает своё прежнее значение, и круга нет.
                let raw = |at: At| {
                    if at == (0, 0) {
                        own.clone()
                    } else {
                        was.raw(at)
                    }
                };
                let new = formula::count(&raw, (0, 0)).ok_or(UNKNOWN)?;
                self.put((col, row), &new.text());
            }
        }
        Ok(())
    }

    /// Первая таблица листа, а с непустым `header` та, в шапке которой он есть.
    fn table(&self, header: &str) -> Result<Table, String> {
        let (from, to) = self.used().ok_or("лист пуст")?;
        let width = |row| {
            (from.0..=to.0)
                .filter(|c| !self.raw((*c, row)).is_empty())
                .count()
        };
        let has = |row| {
            let mut cells = (from.0..=to.0).map(|c| self.raw((c, row)));
            header.is_empty() || cells.any(|c| same(&c, header))
        };
        let head = (from.1..=to.1).find(|row| width(*row) > 1 && has(*row));
        let head = head.ok_or_else(|| format!("столбца «{header}» нет"))?;
        let named = |col: &u32| !self.raw((*col, head)).is_empty();
        let left = (from.0..=to.0).find(named).unwrap_or(from.0);
        let right = (left..=to.0).take_while(named).last().unwrap_or(left);
        let end = (head..=to.1).take_while(|row| width(*row) > 0).last();
        let end = end.unwrap_or(head);
        let last = self.raw((left, end)).to_lowercase();
        let has_total = end > head && ["итог", "всего"].iter().any(|w| last.starts_with(w));
        Ok(Table {
            left,
            right,
            head,
            end,
            has_total,
        })
    }

    /// Столбец по шапке и его таблица.
    fn column(&self, header: &str) -> Result<(u32, Table), String> {
        let table = self.table(header)?;
        let mut all = table.left..=table.right;
        let found = all.find(|col| same(&self.raw((*col, table.head)), header));
        Ok((
            found.ok_or_else(|| format!("столбца «{header}» нет"))?,
            table,
        ))
    }

    fn sort(&mut self, op: &Json) -> Result<(), String> {
        let (by, table) = self.column(word(op, "by"))?;
        let is_down = op.get("desc").and_then(Json::as_bool) == Some(true);
        self.settle();
        let last = table.end - u32::from(table.has_total);
        let mut rows: Vec<Vec<String>> = (table.head + 1..=last)
            .map(|row| {
                (table.left..=table.right)
                    .map(|col| self.raw((col, row)))
                    .collect()
            })
            .collect();
        let at = (by - table.left) as usize;
        rows.sort_by(|a, b| {
            let (a, b) = (Value::of(&a[at]), Value::of(&b[at]));
            // Пустые Excel оставляет внизу при любом порядке.
            let empty = (a == Value::Empty).cmp(&(b == Value::Empty));
            let order = a.order(&b);
            empty.then(if is_down { order.reverse() } else { order })
        });
        for (row, cells) in (table.head + 1..).zip(rows) {
            for (col, text) in (table.left..).zip(cells) {
                self.put((col, row), &text);
            }
        }
        Ok(())
    }

    fn total(&mut self, op: &Json) -> Result<(), String> {
        let (col, table) = self.column(word(op, "column"))?;
        let func = match word(op, "func") {
            "" => "SUM".to_owned(),
            func => func.to_uppercase(),
        };
        let row = table.end + u32::from(!table.has_total);
        let letter = formula::letters(col);
        if !table.has_total {
            self.put((table.left, row), "Итого");
        }
        let (first, last) = (table.head + 1, row - 1);
        self.put(
            (col, row),
            &format!("={func}({letter}{first}:{letter}{last})"),
        );
        Ok(())
    }

    fn without_column(&mut self, gone: u32) {
        self.moved(|(col, row)| {
            (col != gone).then_some((if col > gone { col - 1 } else { col }, row))
        });
    }

    fn without_rows(&mut self, op: &Json) -> Result<(), String> {
        let gone: Vec<u32> = if let Some(row) = small(op, "row") {
            (row..row + small(op, "count").unwrap_or(1)).collect()
        } else {
            let (col, table) = self.column(word(op, "column"))?;
            let wanted = op.get("value").map_or_else(String::new, said);
            let right = Value::of(&wanted);
            let mark = match word(op, "rule") {
                "" | "equals" => "=",
                "greater" => ">",
                "less" => "<",
                "at_least" => ">=",
                "at_most" => "<=",
                other => other,
            };
            let fits = |row: &u32| {
                let own = self.value((col, *row)).unwrap_or(Value::Empty);
                match mark {
                    "contains" => own.text().to_lowercase().contains(&wanted.to_lowercase()),
                    "empty" => own == Value::Empty,
                    _ => own != Value::Empty && formula::holds(&own, mark, &right),
                }
            };
            let last = table.end - u32::from(table.has_total);
            (table.head + 1..=last).filter(fits).collect()
        };
        self.moved(|(col, row)| {
            let above = gone.iter().filter(|g| **g < row).count();
            let above = u32::try_from(above).unwrap_or(0);
            (!gone.contains(&row)).then_some((col, row - above))
        });
        Ok(())
    }

    fn move_column(&mut self, op: &Json) -> Result<(), String> {
        let (from, table) = self.column(word(op, "column"))?;
        let to = match word(op, "before") {
            "" => table.right + 1,
            before => self.column(before)?.0,
        };
        let to = if to > from { to - 1 } else { to };
        self.moved(|(col, row)| {
            let col = match col {
                c if c == from => to,
                c if from < c && c <= to => c - 1,
                c if to <= c && c < from => c + 1,
                c => c,
            };
            Some((col, row))
        });
        Ok(())
    }

    /// Переставить ячейки. Формулы сначала становятся числами: за сдвигом ссылок стол не следит.
    fn moved(&mut self, place: impl Fn(At) -> Option<At>) {
        self.settle();
        let all = std::mem::take(&mut self.cells);
        for ((row, col), text) in all {
            if let Some((col, row)) = place((col, row)) {
                self.cells.insert((row, col), text);
            }
        }
    }

    fn settle(&mut self) {
        let was = self.clone();
        for ((row, col), text) in &mut self.cells {
            if text.starts_with('=') {
                *text = was.shown((*col, *row));
            }
        }
    }
}

/// Значение из ответа, как его записали бы в ячейку.
fn said(cell: &Json) -> String {
    match cell {
        Json::String(text) => text.trim().to_owned(),
        Json::Null => String::new(),
        Json::Bool(yes) => Value::Is(*yes).text(),
        other => other.to_string(),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn small(op: &Json, name: &str) -> Option<u32> {
    number(op, name).and_then(|n| u32::try_from(n).ok())
}

fn column_letter(text: &str) -> Option<u32> {
    formula::address(&format!("{}1", text.trim())).map(|((col, _), _)| col)
}
