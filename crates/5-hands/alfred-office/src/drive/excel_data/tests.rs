//! Поддельный лист с ячейками: копия, сортировка и формулы считаются по-настоящему.

#![allow(clippy::match_same_arms, clippy::cast_possible_truncation)]

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::com::{Com, ComError, Val};
use crate::drive::{Options, Report, run_job, run_stream};
use crate::ops::{App, Op, address, cell_ref, parse_reply};
use crate::{RestoreError, forget, has_left, restore, review, take_fresh, take_left};

type Cells = BTreeMap<(u32, u32), Val<String>>;

#[derive(Default)]
struct Book {
    /// Листы: ячейки по (строка, столбец). Последний — активный.
    sheets: RefCell<Vec<Cells>>,
    /// Снятые копии листа по пути файла.
    saved: RefCell<Vec<(String, Cells)>>,
    /// Форматы ячеек, отличные от общего.
    formats: RefCell<BTreeMap<(u32, u32), String>>,
    /// Всё, что пытались записать или подогнать.
    touched: RefCell<Vec<String>>,
    /// Формулы дают не то, что должны.
    broken: bool,
    /// Диаграммы на листе по именам.
    charts: RefCell<Vec<String>>,
    /// Новое имя листа.
    name: RefCell<Option<String>>,
    /// Сетка на экране выключена.
    no_grid: std::cell::Cell<bool>,
    /// Номер копии листа, стоит ли она впереди и удалили ли её.
    copy: std::cell::Cell<(usize, bool, bool)>,
    /// Имена своих листов и какие из них удалены.
    names: RefCell<BTreeMap<usize, String>>,
    gone: RefCell<Vec<usize>>,
    /// Вырезанный кусок столбца.
    cut: RefCell<String>,
    /// Полное имя книги; у ни разу не сохранённой без папки.
    full: &'static str,
    /// Структура книги под защитой: листы не добавляются.
    sealed: bool,
}

fn spot(address: &str) -> (u32, u32) {
    let (c, r) = cell_ref(address).unwrap();
    (r, c)
}

fn times(formula: &str) -> Option<(String, f64)> {
    let (of, by) = formula.strip_prefix('=')?.split_once('*')?;
    cell_ref(of)?;
    Some((of.to_owned(), by.parse().ok()?))
}

/// Ответ на диапазон «A1:B3» массивом, на одну ячейку — значением, как у программы.
fn ranged(at: &str, one: impl Fn((u32, u32)) -> Val<String>) -> Val<String> {
    let Some((a, b)) = at.split_once(':') else {
        return one(spot(at));
    };
    let (from, to) = (spot(a), spot(b));
    Val::Grid(
        (from.0..=to.0)
            .map(|r| (from.1..=to.1).map(|c| one((r, c))).collect())
            .collect(),
    )
}

impl Book {
    fn with(rows: &[[&str; 2]]) -> Self {
        let mut cells = Cells::new();
        for (r, row) in (1u32..).zip(rows) {
            for (c, text) in (1u32..).zip(row) {
                let value = text
                    .parse()
                    .map_or_else(|_| Val::Str((*text).to_owned()), Val::Num);
                cells.insert((r, c), value);
            }
        }
        Self {
            sheets: RefCell::new(vec![cells]),
            saved: RefCell::default(),
            formats: RefCell::default(),
            touched: RefCell::default(),
            broken: false,
            charts: RefCell::default(),
            name: RefCell::default(),
            cut: RefCell::default(),
            full: "C:\\t.xlsx",
            sealed: false,
            names: RefCell::default(),
            gone: RefCell::default(),
            no_grid: std::cell::Cell::default(),
            copy: std::cell::Cell::default(),
        }
    }

    fn get(&self, sheet: usize, at: (u32, u32)) -> Val<String> {
        let value = self.sheets.borrow()[sheet].get(&at).cloned();
        match value {
            Some(Val::Str(f)) if f.starts_with("=SUM(") => {
                if self.broken {
                    return Val::Str("#REF!".to_owned());
                }
                let (a, b) = f[5..f.len() - 1].split_once(':').unwrap();
                let (from, to) = (spot(a), spot(b));
                let sum = (from.0..=to.0)
                    .filter_map(|r| match self.get(sheet, (r, from.1)) {
                        Val::Num(n) => Some(n),
                        _ => None,
                    })
                    .sum();
                Val::Num(sum)
            }
            // «=SUMPRODUCT(--('Лист1'!$A$2:$A$9=$A2))»: сколько строк равны значению.
            Some(Val::Str(f)) if f.starts_with("=SUMPRODUCT(--(") && f.ends_with("))") => {
                let (area, key) = f[15..f.len() - 2].split_once('=').unwrap();
                let area = area.rsplit('!').next().unwrap().replace('$', "");
                let (a, b) = area.split_once(':').unwrap();
                let key = self.get(sheet, spot(&key.replace('$', "")));
                let same = |v: Val<String>| match (&v, &key) {
                    (Val::Str(v), Val::Str(k)) => *v == k.trim_start_matches('\''),
                    _ => v == key,
                };
                let count = (spot(a).0..=spot(b).0)
                    .filter(|r| same(self.get(0, (*r, spot(a).1))))
                    .count();
                Val::Num(if self.broken {
                    0.0
                } else {
                    f64::from(u32::try_from(count).unwrap())
                })
            }
            // Ошибка формулы в массиве значений приходит пустотой.
            Some(Val::Str(f)) if f == "=1/0" => Val::Empty,
            Some(Val::Str(f)) if f.starts_with("=TRIM(") => {
                match self.get(sheet, spot(&f[6..f.len() - 1])) {
                    Val::Str(t) => Val::Str(t.trim().to_owned()),
                    other => other,
                }
            }
            // «=C2*2»: столько арифметики хватает для правки на месте.
            Some(Val::Str(f)) if times(&f).is_some() => {
                let (of, by) = times(&f).unwrap();
                match self.get(sheet, spot(&of)) {
                    Val::Num(n) => Val::Num(n * by),
                    _ => Val::Empty,
                }
            }
            Some(v) => v,
            None => Val::Empty,
        }
    }

    fn start(&self, sheet: usize) -> (u32, u32) {
        let sheets = self.sheets.borrow();
        let min = |f: fn(&(u32, u32)) -> u32| sheets[sheet].keys().map(f).min().unwrap_or(1);
        (min(|k| k.0), min(|k| k.1))
    }

    fn size(&self, sheet: usize) -> (u32, u32) {
        let sheets = self.sheets.borrow();
        let max = |f: fn(&(u32, u32)) -> u32| sheets[sheet].keys().map(f).max().unwrap_or(0);
        (max(|k| k.0), max(|k| k.1))
    }

    fn column(&self, sheet: usize, column: u32) -> Vec<String> {
        (1..=self.size(sheet).0)
            .map(|r| match self.get(sheet, (r, column)) {
                Val::Str(s) => s,
                Val::Num(n) => n.to_string(),
                _ => String::new(),
            })
            .collect()
    }
}

impl Com for Book {
    type Obj = String;

    fn attach(&self, _: &str) -> Result<String, ComError> {
        Ok("app".to_owned())
    }

    fn create(&self, _: &str) -> Result<String, ComError> {
        Ok("app".to_owned())
    }

    fn call(
        &self,
        obj: &String,
        name: &str,
        args: &[Val<String>],
    ) -> Result<Val<String>, ComError> {
        let mut parts = obj.splitn(3, '/');
        let kind = parts.next().unwrap();
        let sheet: usize = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let at = parts.next().unwrap_or("");
        let active = 0;
        let whole = |n: u32| Val::Int(i32::try_from(n).unwrap());
        Ok(match (kind, name) {
            (_, "ActiveSheet") => {
                let (copy, front, _) = self.copy.get();
                Val::Obj(format!("sheet/{}", if front { copy } else { active }))
            }
            ("sheet", "Copy") => {
                let cells = self.sheets.borrow()[sheet].clone();
                self.sheets.borrow_mut().push(cells);
                self.copy.set((self.sheets.borrow().len() - 1, true, false));
                Val::Empty
            }
            ("sheet", "Delete") => {
                let (copy, front, _) = self.copy.get();
                assert_ne!(sheet, 0, "удаляется только своя копия");
                self.gone.borrow_mut().push(sheet);
                self.copy.set((copy, front, true));
                Val::Empty
            }
            ("sheet", "Rows" | "Columns") => {
                let Some(Val::Str(span)) = args.first() else {
                    return Err(ComError::Failed("что вставить".to_owned()));
                };
                Val::Obj(format!("lines/{sheet}/{span}"))
            }
            ("lines", "Insert") => {
                let (a, b) = at.split_once(':').unwrap();
                let column = |c: &str| spot(&format!("{c}1")).1;
                let rows = a.parse::<u32>().is_ok();
                let (from, to) = if rows {
                    (a.parse().unwrap(), b.parse().unwrap())
                } else {
                    (column(a), column(b))
                };
                let by = to - from + 1;
                let moved = std::mem::take(&mut self.sheets.borrow_mut()[sheet]);
                self.sheets.borrow_mut()[sheet] = moved
                    .into_iter()
                    .map(|((r, c), v)| match () {
                        () if rows && r >= from => ((r + by, c), v),
                        () if !rows && c >= from => ((r, c + by), v),
                        () => ((r, c), v),
                    })
                    .collect();
                Val::Empty
            }
            ("lines", "Delete") => {
                let (a, b) = at.split_once(':').unwrap();
                let column = |c: &str| spot(&format!("{c}1")).1;
                let rows = a.parse::<u32>().is_ok();
                let (from, to) = if rows {
                    (a.parse().unwrap(), b.parse().unwrap())
                } else {
                    (column(a), column(b))
                };
                let by = to - from + 1;
                self.touched.borrow_mut().push(format!("Delete {at}"));
                // Ссылки других листов на сдвинутые ячейки Excel переписывает сам.
                for other in self.sheets.borrow_mut().iter_mut().skip(1) {
                    for v in other.values_mut() {
                        if let Val::Str(f) = v
                            && f.contains("'!$")
                        {
                            *f = f.replace("$4", "$3");
                        }
                    }
                }
                let moved = std::mem::take(&mut self.sheets.borrow_mut()[sheet]);
                self.sheets.borrow_mut()[sheet] = moved
                    .into_iter()
                    .filter_map(|((r, c), v)| match () {
                        () if rows && (from..=to).contains(&r) => None,
                        () if !rows && (from..=to).contains(&c) => None,
                        () if rows && r > to => Some(((r - by, c), v)),
                        () if !rows && c > to => Some(((r, c - by), v)),
                        () => Some(((r, c), v)),
                    })
                    .collect();
                Val::Empty
            }
            (_, "AddChart2") => {
                let name = format!("Диаграмма {}", self.charts.borrow().len() + 1);
                self.charts.borrow_mut().push(name.clone());
                Val::Obj(format!("shape/{sheet}/{name}"))
            }
            ("shape", "Name") => Val::Str(at.to_owned()),
            ("cell", "Left") => Val::Num(300.0),
            (_, "Shapes") => Val::Obj(format!("shapes/{sheet}")),
            ("shapes", "Item") => {
                let Some(Val::Str(name)) = args.first() else {
                    return Err(ComError::Failed("имя".to_owned()));
                };
                Val::Obj(format!("shape/{sheet}/{name}"))
            }
            ("shape", "Delete") => {
                self.charts.borrow_mut().retain(|n| n != at);
                Val::Empty
            }
            (_, "Count") if kind == "lists" => Val::Int(0),
            // Таблица Excel: новая получает своё имя, разбирается только названная.
            ("lists", "Add") => Val::Obj("list/0/Таблица9".to_owned()),
            ("lists", "Item") => {
                let Some(Val::Str(name)) = args.first() else {
                    return Err(ComError::Failed("по номеру чужую не берём".to_owned()));
                };
                Val::Obj(format!("list/{sheet}/{name}"))
            }
            ("list", "Name") => Val::Str(at.to_owned()),
            ("list", "Unlist") => {
                self.touched.borrow_mut().push(format!("Unlist {at}"));
                Val::Empty
            }
            (_, "Count") if kind == "rows" => whole(self.size(sheet).0 + 1 - self.start(sheet).0),
            (_, "Count") if kind == "cols" => whole(self.size(sheet).1 + 1 - self.start(sheet).1),
            ("names", "Count") => Val::Int(0),
            ("shapes", "Count") => whole(u32::try_from(self.charts.borrow().len()).unwrap()),
            ("chartobjects", "Count") => whole(u32::try_from(self.charts.borrow().len()).unwrap()),
            (_, "Count") => Val::Int(1),
            (_, "ChartObjects") => Val::Obj("chartobjects".to_owned()),
            (_, "Parent") => Val::Obj("book".to_owned()),
            (_, "Names" | "Charts") => Val::Obj("names".to_owned()),
            (_, "International") => Val::Str(",".to_owned()),
            (_, "ActiveWindow") => Val::Obj("window".to_owned()),
            (_, "Application") => Val::Obj("app".to_owned()),
            ("window", "DisplayGridlines") => Val::Bool(!self.no_grid.get()),
            ("cell", "AutoFilter") => {
                self.touched
                    .borrow_mut()
                    .push(format!("AutoFilter {at} {args:?}"));
                Val::Empty
            }
            ("sheet", "AutoFilterMode") => Val::Bool(
                self.touched
                    .borrow()
                    .iter()
                    .rev()
                    .find(|t| t.starts_with("AutoFilter"))
                    .is_some_and(|t| t.starts_with("AutoFilter ")),
            ),
            ("cell", "Add") => {
                self.touched.borrow_mut().push(format!("Add {args:?}"));
                Val::Obj(obj.clone())
            }
            ("cell", "FormulaLocal") => match self.sheets.borrow()[sheet].get(&spot(at)) {
                Some(Val::Str(f)) => Val::Str(f.replace(',', ";")),
                _ => Val::Str(String::new()),
            },
            ("cell", "Cut") => {
                at.clone_into(&mut self.cut.borrow_mut());
                Val::Empty
            }
            // Вставка вырезанного: столбец переезжает перед этим, остальные сдвигаются.
            ("cell", "Insert") => {
                let cut = self.cut.borrow().clone();
                let (a, b) = cut.split_once(':').unwrap();
                let (top, from) = spot(a);
                let (bottom, _) = spot(b);
                let to = spot(at.split(':').next().unwrap()).1;
                let moved = std::mem::take(&mut self.sheets.borrow_mut()[sheet]);
                self.sheets.borrow_mut()[sheet] = moved
                    .into_iter()
                    .map(|((r, c), v)| {
                        let c = match () {
                            () if !(top..=bottom).contains(&r) => c,
                            () if c == from && from < to => to - 1,
                            () if c == from => to,
                            () if from < to && c > from && c < to => c - 1,
                            () if to < from && c >= to && c < from => c + 1,
                            () => c,
                        };
                        ((r, c), v)
                    })
                    .collect();
                Val::Empty
            }
            (_, "AutoFit") => {
                self.touched.borrow_mut().push(name.to_owned());
                Val::Empty
            }
            (_, "SaveCopyAs") => {
                let Some(Val::Str(path)) = args.first() else {
                    return Err(ComError::Failed("путь".to_owned()));
                };
                let copy = self.sheets.borrow()[0].clone();
                self.saved.borrow_mut().push((path.clone(), copy));
                Val::Empty
            }
            (_, "Open") => {
                let Some(Val::Str(path)) = args.first() else {
                    return Err(ComError::Failed("путь".to_owned()));
                };
                // Формат внутри файла не тот, что в расширении: программа его не открывает.
                if path.contains(".ods") == self.full.contains('\\') {
                    return Err(ComError::Failed("Open: 0x800A03EC".to_owned()));
                }
                let saved = self.saved.borrow();
                let (_, copy) = saved.iter().find(|(p, _)| p == path).unwrap();
                self.sheets.borrow_mut().push(copy.clone());
                Val::Obj(format!("copy/{}", self.sheets.borrow().len() - 1))
            }
            (_, "Worksheets") => Val::Obj(format!("sheets/{sheet}")),
            ("sheets", "Add") if self.sealed => {
                return Err(ComError::Failed("книга под защитой".to_owned()));
            }
            ("sheets", "Add") => {
                self.sheets.borrow_mut().push(Cells::new());
                let new = self.sheets.borrow().len() - 1;
                self.copy.set((new, true, false));
                Val::Obj(format!("sheet/{new}"))
            }
            ("sheets", "Item") => {
                let names = self.names.borrow();
                let own = |n: &str| names.iter().find(|(_, name)| *name == n).map(|(i, _)| *i);
                if let Some(Val::Str(n)) = args.first()
                    && let Some(own) = own(n)
                {
                    return Ok(Val::Obj(format!("sheet/{own}")));
                }
                let copy = matches!(args.first(), Some(Val::Str(n)) if n == "Копия");
                Val::Obj(format!(
                    "sheet/{}",
                    if copy { self.copy.get().0 } else { sheet }
                ))
            }
            ("sheet", "Name") if sheet != 0 => {
                let names = self.names.borrow();
                Val::Str(names.get(&sheet).map_or("Копия", String::as_str).to_owned())
            }
            (_, "FullName") => Val::Str(self.full.to_owned()),
            // Программа хозяина по умолчанию пишет OpenDocument.
            (_, "FileFormat") => Val::Int(if self.full.contains('\\') { 51 } else { 60 }),
            (_, "Name") => Val::Str(
                self.name
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| "Лист1".to_owned()),
            ),
            (_, "Activate") => {
                let (copy, _, gone) = self.copy.get();
                self.copy.set((copy, false, gone));
                Val::Empty
            }
            (_, "Close") => {
                self.touched.borrow_mut().push(name.to_owned());
                Val::Empty
            }
            (_, "Unlist") => {
                self.touched.borrow_mut().push(name.to_owned());
                Val::Empty
            }
            ("used", "Formula" | "Value2") => {
                let (from, to) = (self.start(sheet), self.size(sheet));
                let cells = self.sheets.borrow();
                Val::Grid(
                    (from.0..=to.0)
                        .map(|r| {
                            (from.1..=to.1)
                                .map(|c| cells[sheet].get(&(r, c)).cloned().unwrap_or(Val::Empty))
                                .collect()
                        })
                        .collect(),
                )
            }
            ("cell", "Formula") => ranged(at, |spot| {
                Val::Str(match self.sheets.borrow()[sheet].get(&spot) {
                    Some(Val::Str(s)) => s.clone(),
                    Some(Val::Num(n)) => n.to_string(),
                    _ => String::new(),
                })
            }),
            // Разные форматы в диапазоне программа отдаёт пустым значением.
            ("cell", "NumberFormat") => {
                let Val::Grid(rows) = ranged(at, |spot| {
                    let formats = self.formats.borrow();
                    let format = formats.get(&spot).map_or("General", String::as_str);
                    Val::Str(format.to_owned())
                }) else {
                    return Ok(Val::Str(
                        self.formats
                            .borrow()
                            .get(&spot(at))
                            .cloned()
                            .unwrap_or_else(|| "General".to_owned()),
                    ));
                };
                let first = rows[0][0].clone();
                if rows.iter().flatten().all(|v| *v == first) {
                    first
                } else {
                    Val::Empty
                }
            }
            ("cell", "ColumnWidth") => Val::Num(8.0),
            ("cell", "Clear") => {
                let (a, b) = at.split_once(':').unwrap_or((at, at));
                let (from, to) = (spot(a), spot(b));
                self.sheets.borrow_mut()[sheet].retain(|&(r, c), _| {
                    !(from.0..=to.0).contains(&r) || !(from.1..=to.1).contains(&c)
                });
                Val::Empty
            }
            ("cell", "Copy") => {
                let Some(Val::Obj(dest)) = args.first() else {
                    return Err(ComError::Failed("куда".to_owned()));
                };
                let to: usize = dest.split('/').nth(1).unwrap().parse().unwrap();
                let (a, b) = at.split_once(':').unwrap_or((at, at));
                let (from, end) = (spot(a), spot(b));
                let cells: Vec<_> = self.sheets.borrow()[sheet]
                    .iter()
                    .filter(|((r, c), _)| {
                        (from.0..=end.0).contains(r) && (from.1..=end.1).contains(c)
                    })
                    .map(|(k, v)| (*k, v.clone()))
                    .collect();
                self.sheets.borrow_mut()[to].extend(cells);
                Val::Empty
            }
            (_, "UsedRange") => Val::Obj(format!("used/{sheet}")),
            ("used", "Row") => whole(self.start(sheet).0),
            ("used", "Column") => whole(self.start(sheet).1),
            ("used", "Rows") => Val::Obj(format!("rows/{sheet}")),
            ("used", "Columns") => Val::Obj(format!("cols/{sheet}")),
            (_, "ListObjects") => Val::Obj(format!("lists/{sheet}")),
            (_, "Range") => {
                let Some(Val::Str(a)) = args.first() else {
                    return Err(ComError::Failed("адрес".to_owned()));
                };
                Val::Obj(format!("cell/{sheet}/{a}"))
            }
            ("cell", "Value2") => ranged(at, |spot| self.get(sheet, spot)),
            ("cell", "Text") => Val::Str(match self.get(sheet, spot(at)) {
                Val::Str(s) => s,
                Val::Num(n) => n.to_string(),
                _ => String::new(),
            }),
            ("cell", "Sort") => {
                let (Some(Val::Obj(key)), Some(Val::Int(order))) = (args.first(), args.get(1))
                else {
                    return Err(ComError::Failed("сортировка".to_owned()));
                };
                let (a, b) = at.split_once(':').unwrap();
                let (from, to) = (spot(a), spot(b));
                let key = spot(key.rsplit('/').next().unwrap()).1;
                let mut rows: Vec<Vec<Val<String>>> = (from.0 + 1..=to.0)
                    .map(|r| (from.1..=to.1).map(|c| self.get(sheet, (r, c))).collect())
                    .collect();
                let number = |row: &Vec<Val<String>>| match row[(key - from.1) as usize] {
                    Val::Num(n) => n,
                    _ => 0.0,
                };
                rows.sort_by(|x, y| number(x).total_cmp(&number(y)));
                if *order == 2 {
                    rows.reverse();
                }
                for (r, row) in (from.0 + 1..).zip(rows) {
                    for (c, v) in (from.1..).zip(row) {
                        self.sheets.borrow_mut()[sheet].insert((r, c), v);
                    }
                }
                Val::Empty
            }
            _ => Val::Obj(obj.clone()),
        })
    }

    fn put(
        &self,
        obj: &String,
        name: &str,
        _: &[Val<String>],
        value: Val<String>,
    ) -> Result<(), ComError> {
        if name == "DisplayGridlines" {
            self.no_grid.set(value == Val::Bool(false));
        }
        if name == "Name"
            && let Val::Str(new) = &value
        {
            match obj.strip_prefix("sheet/").and_then(|n| n.parse().ok()) {
                Some(own) if own != 0 => {
                    self.names.borrow_mut().insert(own, new.clone());
                }
                _ => {
                    self.name.replace(Some(new.clone()));
                }
            }
        }
        if name == "AutoFilterMode" {
            self.touched.borrow_mut().push("AutoFilterOff".to_owned());
        } else if name != "Visible" && name != "UserControl" {
            self.touched.borrow_mut().push(name.to_owned());
        }
        if let Some(rest) = obj.strip_prefix("cell/")
            && matches!(name, "Value2" | "Formula")
        {
            let (sheet, at) = rest.split_once('/').unwrap();
            let cells = &mut self.sheets.borrow_mut()[sheet.parse::<usize>().unwrap()];
            let (first, _) = at.split_once(':').unwrap_or((at, at));
            let (top, left) = spot(first);
            match value {
                Val::Grid(rows) => {
                    for (r, row) in (top..).zip(rows) {
                        for (c, v) in (left..).zip(row) {
                            cells.insert((r, c), v);
                        }
                    }
                }
                // Одно значение на диапазон ложится во все ячейки; сдвигает ссылки подделка
                // только в «=C2*2».
                one => {
                    let last = spot(at.split_once(':').map_or(at, |(_, last)| last));
                    for r in top..=last.0 {
                        for c in left..=last.1 {
                            let shifted = match &one {
                                Val::Str(f) => times(f)
                                    .map(|(of, by)| {
                                        let (row, column) = spot(&of);
                                        let of = address(column + c - left, row + r - top);
                                        Val::Str(format!("={of}*{by}"))
                                    })
                                    .or_else(|| {
                                        f.contains("=$A2)").then(|| {
                                            Val::Str(f.replace("=$A2)", &format!("=$A{r})")))
                                        })
                                    }),
                                _ => None,
                            };
                            cells.insert((r, c), shifted.unwrap_or_else(|| one.clone()));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn job(book: &Book, ops: &str) -> Report {
    let spec = parse_reply(App::Excel, &format!("{{\"name\":\"t\",\"ops\":[{ops}]}}")).unwrap();
    let options = Options {
        pause: std::time::Duration::ZERO,
        ..Options::default()
    };
    run_job(book, App::Excel, &spec, options, &|| false, &|| {}).unwrap()
}

fn alone() -> std::sync::MutexGuard<'static, ()> {
    crate::drive::alone()
}

const SALES: [[&str; 2]; 4] = [
    ["Статья", "Сумма"],
    ["Еда", "300"],
    ["Аренда", "500"],
    ["Связь", "20"],
];

#[test]
fn the_sheet_itself_is_changed_and_can_be_returned() {
    let _one = alone();
    let book = Book::with(&SALES);
    let report = job(
        &book,
        r#"{"op":"sort","by":"сумме","desc":true},{"op":"total","column":"Сумма"}"#,
    );
    assert_eq!((report.done, report.failed.len()), (2, 0), "{report:?}");
    assert_eq!(book.column(0, 2), ["Сумма", "500", "300", "20", "820"]);
    assert_eq!(book.column(0, 1)[4], "Итого");
    let id = take_fresh().expect("копия снята");
    assert_eq!(take_fresh(), None);
    restore(&book, id).unwrap();
    assert_eq!(book.column(0, 2), ["Сумма", "300", "500", "20"]);
    assert_eq!(book.column(0, 1), ["Статья", "Еда", "Аренда", "Связь"]);
    assert_eq!(restore(&book, id), Err(RestoreError::Gone));
}

#[test]
fn the_finished_table_is_checked_against_the_request() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(
        &book,
        r#"{"op":"range","at":"A1","values":[["Статья","Сумма"],["Еда",300],["Аренда",500],["Связь",20],["Итого","=SUM(B2:B3)"]]}"#,
    );
    let gaps = review(&book, "бюджет: еда 300, аренда 500, такси 70").unwrap();
    assert!(gaps.iter().any(|g| g == "нет числа 70"), "{gaps:?}");
    assert!(
        gaps.iter().any(|g| g.starts_with("нет строки «так")),
        "{gaps:?}"
    );
    assert!(
        gaps.iter()
            .any(|g| g == "итог в B5 складывает не все строки"),
        "{gaps:?}"
    );
    // Шапка с годами над итогом не повод его «чинить».
    job(
        &book,
        r#"{"op":"range","at":"A1","values":[["Статья",2026],["Еда",300],["Аренда",500],["Связь",20],["Итого","=SUM(B2:B4)"]]}"#,
    );
    assert_eq!(review(&book, "бюджет").unwrap(), Vec::<String>::new());
}

#[test]
fn what_was_left_is_added_to_the_same_table_only_while_it_is_untouched() {
    let _one = alone();
    let book = Book::with(&SALES);
    let spec = parse_reply(
        App::Excel,
        r#"{"name":"t","ops":[{"op":"range","at":"C1","values":[["а"]]},{"op":"range","at":"D1","values":[["б"]]}]}"#,
    )
    .unwrap();
    // «Стоп» после первой операции: вторая не выполнена и запомнена.
    let stop = std::cell::Cell::new(0);
    let report = run_job(
        &book,
        App::Excel,
        &spec,
        Options {
            pause: std::time::Duration::ZERO,
            ..Options::default()
        },
        &|| stop.replace(stop.get() + 1) > 1,
        &|| {},
    )
    .unwrap();
    assert!(report.stopped && report.done == 1 && has_left());
    let id = take_fresh().expect("есть что убрать");
    let resume = |book: &Book, ops: Vec<Op>| {
        let mut ops = ops.into_iter();
        let options = Options {
            pause: std::time::Duration::ZERO,
            resume: true,
            ..Options::default()
        };
        run_stream(
            book,
            App::Excel,
            &mut || ops.next(),
            options,
            &|| false,
            &|| {},
        )
    };
    let left = take_left();
    let kept = book.sheets.borrow()[0].clone();
    book.sheets.borrow_mut()[0].insert((9, 9), Val::Num(1.0));
    assert!(resume(&book, left.clone()).is_err(), "хозяин менял лист");
    book.sheets.borrow_mut()[0] = kept;
    assert_eq!(resume(&book, left).unwrap().done, 1);
    assert_eq!(book.column(0, 4)[0], "б");
    // Отмена по-прежнему одна и знает о дописанном.
    assert_eq!(restore(&book, id), Ok(true));
}

#[test]
fn what_the_brain_left_out_belongs_only_to_the_table_of_that_job() {
    use crate::unfinished::{Unfinished, has_unfinished, keep_unfinished, take_unfinished};
    let _one = alone();
    forget();
    let book = Book::with(&SALES);
    let work = || {
        let spec = parse_reply(
            App::Excel,
            r#"{"name":"t","ops":[{"op":"range","at":"C1","values":[["а"]]}]}"#,
        )
        .unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            ..Options::default()
        };
        run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
    };
    let lacking = || Unfinished {
        topic: "т".into(),
        reply: "{".into(),
        rejected: Vec::new(),
        cut: true,
    };
    let before = crate::table_id();
    work();
    // Дело сделало таблицу: дописывать можно, один раз.
    assert!(keep_unfinished(before, lacking()) && has_unfinished());
    assert_eq!(take_unfinished(), Some(lacking()));
    // Следующее дело остановили раньше, чем оно сняло копию: прошлая таблица ни при чём.
    let before = crate::table_id();
    assert!(before.is_some() && !keep_unfinished(before, lacking()));
    assert!(!has_unfinished());
    // После недоделанного было другое дело с таблицей.
    work();
    assert!(keep_unfinished(before, lacking()));
    work();
    assert!(!has_unfinished() && take_unfinished().is_none());
}

#[test]
fn a_later_portion_cannot_write_by_address_into_the_owner_table() {
    let _one = alone();
    let book = Book::with(&SALES);
    let ops = |json: &str| {
        parse_reply(App::Excel, &format!("{{\"name\":\"t\",\"ops\":[{json}]}}"))
            .unwrap()
            .ops
    };
    let mut coming = ops(r#"{"op":"sort","by":"Сумма"}"#);
    coming.extend(ops(r#"{"op":"range","at":"A2","values":[["затёр"]]}"#));
    let mut coming = coming.into_iter();
    let options = Options {
        pause: std::time::Duration::ZERO,
        ..Options::default()
    };
    let report = run_stream(
        &book,
        App::Excel,
        &mut || coming.next(),
        options,
        &|| false,
        &|| {},
    )
    .unwrap();
    assert_eq!((report.done, report.failed.len()), (1, 1), "{report:?}");
    assert!(!book.column(0, 1).contains(&"затёр".to_owned()));
}

#[test]
fn a_new_table_is_closed_unsaved_on_return_unless_the_owner_changed_it() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(&book, r#"{"op":"range","at":"C1","values":[["Итог"],[1]]}"#);
    let id = take_fresh().expect("есть что убрать");
    let kept = book.sheets.borrow()[0].clone();
    book.sheets.borrow_mut()[0].insert((9, 9), Val::Num(1.0));
    assert_eq!(restore(&book, id), Err(RestoreError::Changed));
    assert!(!book.touched.borrow().iter().any(|t| t == "Close"));
    book.sheets.borrow_mut()[0] = kept;
    assert_eq!(restore(&book, id), Ok(true));
    assert!(book.touched.borrow().iter().any(|t| t == "Close"));
    // Перед закрытием легла копия, и `forget` её не убрал.
    assert!(book.saved.borrow().iter().any(|c| c.0.contains("zakryto-")));
}

#[test]
fn a_filled_formula_goes_in_one_write_and_its_error_is_reported() {
    let _one = alone();
    let book = Book::with(&SALES);
    let good = job(&book, r#"{"op":"fill","range":"C2:C4","formula":"=B2*2"}"#);
    assert_eq!((good.done, good.failed.len()), (1, 0), "{good:?}");
    let writes = book
        .touched
        .borrow()
        .iter()
        .filter(|t| *t == "Formula")
        .count();
    assert_eq!(writes, 1);
    let bad = job(&book, r#"{"op":"fill","range":"C2:C4","formula":"=1/0"}"#);
    assert_eq!(bad.failed, [(0, "C2: ошибка формулы".to_owned())]);
}

#[test]
fn a_book_never_saved_is_returned_too() {
    let _one = alone();
    let mut book = Book::with(&SALES);
    book.full = "Книга 1.5";
    let before = book.sheets.borrow()[0].clone();
    job(&book, r#"{"op":"sort","by":"Сумма"}"#);
    assert_ne!(book.sheets.borrow()[0], before);
    let id = take_fresh().expect("копия снята");
    assert_eq!(restore(&book, id), Ok(false));
    assert_eq!(book.sheets.borrow()[0], before);
}

#[test]
fn an_empty_place_in_a_table_is_left_for_the_formula() {
    let _one = alone();
    let book = Book::with(&SALES);
    let report = job(
        &book,
        r#"{"op":"range","at":"D1","values":[["Цена","Сумма","Куплено"],[5,null,"нет"]]},{"op":"fill","range":"E2","formula":"=D2*2"}"#,
    );
    assert_eq!((report.done, report.failed.len()), (2, 0), "{report:?}");
}

#[test]
fn a_later_format_change_is_noticed() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(&book, r#"{"op":"sort","by":"Сумма"}"#);
    let id = take_fresh().expect("копия снята");
    book.formats.borrow_mut().insert((3, 2), "0.00".to_owned());
    assert_eq!(restore(&book, id), Err(RestoreError::Changed));
    book.formats.borrow_mut().clear();
    assert_eq!(restore(&book, id), Ok(false));
}

#[test]
fn forgetting_keeps_the_copy_of_another_run() {
    let _one = alone();
    let folder = crate::drive::excel_backup::folder();
    std::fs::create_dir_all(&folder).expect("папка копий");
    let own = folder.join(format!("alfred-undo-{}.xlsx", std::process::id()));
    let other = folder.join(format!("alfred-undo-{}0.xlsx", std::process::id()));
    for path in [&own, &other] {
        std::fs::write(path, b"x").expect("копия");
    }
    crate::forget();
    assert!(!own.exists() && other.exists());
    std::fs::remove_file(other).expect("убрать за собой");
}

#[test]
fn only_copies_of_finished_runs_are_swept() {
    use crate::drive::excel_backup::{folder, lock_path};
    let _one = alone();
    std::fs::create_dir_all(folder()).expect("папка копий");
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_hours(48);
    let [running, gone] = ["900000001", "900000002"].map(|pid| {
        let path = folder().join(format!("alfred-undo-{pid}.xlsx"));
        let file = std::fs::File::create(&path).expect("копия");
        file.set_modified(long_ago).expect("дата");
        path
    });
    let lock = std::fs::File::create(lock_path("900000001")).expect("замок");
    lock.try_lock().expect("свободен");
    crate::sweep();
    assert!(running.exists() && !gone.exists());
    drop(lock);
    crate::sweep();
    assert!(!running.exists());
    let _ = std::fs::remove_file(lock_path("900000001"));
}

#[test]
fn a_table_alfred_made_is_removed_on_return() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(&book, r#"{"op":"style_table"}"#);
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert!(book.touched.borrow().iter().any(|t| t == "Unlist Таблица9"));
}

#[test]
fn later_owner_edits_are_never_overwritten() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(&book, r#"{"op":"sort","by":"Сумма"}"#);
    let id = take_fresh().expect("копия снята");
    book.sheets.borrow_mut()[0].insert((2, 2), Val::Num(7.0));
    assert_eq!(restore(&book, id), Err(RestoreError::Changed));
    assert_eq!(book.column(0, 2)[1], "7");
    forget();
}

#[test]
fn unknown_column_leaves_the_book_alone_and_a_bad_formula_is_reported() {
    let _one = alone();
    let book = Book::with(&SALES);
    let report = job(&book, r#"{"op":"sort","by":"Цена"},{"op":"autofit"}"#);
    assert_eq!(report.done, 0);
    assert!(report.failed[0].1.contains("Цена"), "{report:?}");
    assert_eq!(take_fresh(), None);
    assert_eq!(book.saved.borrow().len(), 0);
    assert!(book.touched.borrow().is_empty(), "{:?}", book.touched);

    let mut book = Book::with(&SALES);
    book.broken = true;
    let report = job(&book, r#"{"op":"total","column":"Сумма"}"#);
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert!(report.failed[0].1.starts_with(&address(2, 5)));
}

#[test]
fn owner_table_ops_cannot_be_mixed_with_writing_cells() {
    let reply =
        r#"{"name":"t","ops":[{"op":"sort","by":"a"},{"op":"range","at":"A1","values":[["x"]]}]}"#;
    assert!(parse_reply(App::Excel, reply).is_err());
    let word = r#"{"name":"t","ops":[{"op":"sort","by":"a"}]}"#;
    assert!(parse_reply(App::Word, word).is_err());
}

#[test]
fn a_stop_before_the_program_opens_keeps_the_rest_for_later() {
    let _one = alone();
    let book = Book::with(&SALES);
    job(&book, r#"{"op":"range","at":"C1","values":[["а"]]}"#);
    let mut ops = parse_reply(
        App::Excel,
        r#"{"name":"t","ops":[{"op":"range","at":"D1","values":[["б"]]}]}"#,
    )
    .unwrap()
    .ops
    .into_iter();
    let options = Options {
        pause: std::time::Duration::ZERO,
        resume: true,
        ..Options::default()
    };
    let writes = book.touched.borrow().len();
    let report = run_stream(
        &book,
        App::Excel,
        &mut || ops.next(),
        options,
        &|| true,
        &|| {},
    )
    .unwrap();
    assert!(report.stopped && has_left());
    assert_eq!(book.touched.borrow().len(), writes);
    assert_eq!(take_left().len(), 1);
}

const HEAD: &str = r#"{"op":"on_sheet"}"#;

/// Дело на открытом листе: выполненное и причины отказов.
fn on_sheet(book: &Book, ops: &str) -> Report {
    job(book, &format!("{HEAD},{ops}"))
}

#[test]
fn ordinary_requests_work_on_the_owner_sheet_and_undo_returns_it() {
    let _one = alone();
    // (просьба, операции мозга, столбец, каким он должен стать)
    let cases: [(&str, &str, u32, &[&str]); 10] = [
        (
            "итог внизу",
            r#"{"op":"total","column":"Сумма"}"#,
            2,
            &["Сумма", "300", "500", "20", "820"],
        ),
        (
            "по убыванию",
            r#"{"op":"sort","by":"Сумма","desc":true}"#,
            1,
            &["Статья", "Аренда", "Еда", "Связь"],
        ),
        (
            "столбец с налогом",
            r#"{"op":"range","at":"C1","values":[["Налог"]]},{"op":"fill","range":"C2:C4","formula":"=B2*0.2"}"#,
            3,
            &["Налог", "=B2*0.2", "=B3*0.2", "=B4*0.2"],
        ),
        (
            "диаграмма",
            r#"{"op":"chart","type":"column","range":"A1:B4"}"#,
            1,
            &["Статья", "Еда", "Аренда", "Связь"],
        ),
        (
            "раскрась шапку",
            r##"{"op":"cell_style","range":"A1:B1","bold":true,"fill":"#1E3A8A"}"##,
            1,
            &["Статья", "Еда", "Аренда", "Связь"],
        ),
        (
            "подсветь дорогое",
            r#"{"op":"conditional","range":"B2:B4","rule":"greater","value":100}"#,
            2,
            &["Сумма", "300", "500", "20"],
        ),
        (
            "в евро и закрепи шапку",
            r##"{"op":"number_format","range":"B2:B4","format":"#,##0 €"},{"op":"freeze","rows":1}"##,
            2,
            &["Сумма", "300", "500", "20"],
        ),
        (
            "добавь строку воды после еды",
            r#"{"op":"insert_rows","row":3},{"op":"range","at":"A3","values":[["Вода",40]]}"#,
            1,
            &["Статья", "Еда", "Вода", "Аренда", "Связь"],
        ),
        (
            "номер слева",
            r#"{"op":"insert_columns","column":"A"},{"op":"range","at":"A1","values":[["№"],[1],[2],[3]]}"#,
            2,
            &["Статья", "Еда", "Аренда", "Связь"],
        ),
        (
            "замени еду на 350",
            r#"{"op":"range","at":"B2","values":[[350]],"replace":true}"#,
            2,
            &["Сумма", "350", "500", "20"],
        ),
    ];
    for (ask, ops, column, want) in cases {
        let book = Book::with(&SALES);
        let report = on_sheet(&book, ops);
        assert!(
            report.failed.is_empty() && report.done > 0,
            "{ask}: {report:?}"
        );
        let got: Vec<String> = book.sheets.borrow()[0]
            .iter()
            .filter(|((_, c), _)| *c == column)
            .map(|((r, c), v)| match v {
                Val::Str(t) => t.clone(),
                _ => match book.get(0, (*r, *c)) {
                    Val::Num(n) => n.to_string(),
                    _ => String::new(),
                },
            })
            .collect();
        // Формула итога читается значением.
        let got: Vec<String> = got
            .into_iter()
            .map(|t| {
                if t.starts_with("=SUM(") {
                    "820".to_owned()
                } else {
                    t
                }
            })
            .collect();
        assert_eq!(got, want, "{ask}");
        restore(&book, take_fresh().expect("копия снята")).unwrap();
        assert_eq!(
            book.column(0, 2)[..4],
            ["Сумма", "300", "500", "20"],
            "{ask}"
        );
        assert!(book.charts.borrow().is_empty(), "{ask}");
    }
}

#[test]
fn owner_values_are_kept_and_an_unseen_table_is_not_invented() {
    let _one = alone();
    // Занятая ячейка без replace: отказ целиком.
    for ops in [
        r#"{"op":"range","at":"A2","values":[["Хлеб",1]]}"#,
        r#"{"op":"fill","range":"B2:B4","formula":"=1+1"}"#,
    ] {
        let book = Book::with(&SALES);
        let report = on_sheet(&book, ops);
        assert_eq!((report.done, report.failed.len()), (0, 1), "{report:?}");
        assert!(report.failed[0].1.contains("занята"), "{report:?}");
        assert_eq!(book.column(0, 2), ["Сумма", "300", "500", "20"]);
    }
    let book = Book::with(&SALES);
    let report = job(&book, r#"{"op":"cannot_see"}"#);
    assert!(report.failed[0].1.contains("не вижу"), "{report:?}");
    // Пустой лист хозяина: таблица строится на нём, а не в новой книге.
    let empty = Book::with(&[]);
    empty.sheets.borrow_mut()[0].clear();
    empty.sheets.borrow_mut()[0].insert((1, 1), Val::Str(String::new()));
    let report = on_sheet(
        &empty,
        r#"{"op":"range","at":"A1","values":[["Товар","Цена"],["Мука",50]]}"#,
    );
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(empty.column(0, 1), ["Товар", "Мука"]);
}

#[test]
fn a_title_above_the_header_does_not_hide_the_columns() {
    let _one = alone();
    let book = Book::with(&[
        ["Мои расходы", ""],
        ["Статья", "Цена"],
        ["Еда", "3"],
        ["Свет", "9"],
    ]);
    book.sheets.borrow_mut()[0].remove(&(1, 2));
    let report = on_sheet(&book, r#"{"op":"sort","by":"цене","desc":true}"#);
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(book.column(0, 1), ["Мои расходы", "Статья", "Свет", "Еда"]);
}

#[test]
fn the_map_shows_the_open_sheet_and_hides_values_from_free_cloud() {
    let _one = alone();
    let book = Book::with(&SALES);
    let map = crate::sheet_map(&book, false).unwrap().0;
    for part in [
        "header in row 1",
        "A \"Статья\" text",
        "B \"Сумма\" number",
        "2: Еда | 300",
        "4: Связь | 20",
    ] {
        assert!(map.contains(part), "{part}: {map}");
    }
    let brief = crate::sheet_map(&book, true).unwrap().0;
    assert!(
        brief.contains("Сумма") && !brief.contains("Еда") && !brief.contains("300"),
        "{brief}"
    );
    let empty = Book::with(&[]);
    empty.sheets.borrow_mut()[0].insert((1, 1), Val::Str(String::new()));
    assert!(crate::sheet_map(&empty, false).unwrap().0.contains("EMPTY"));
}

/// Строка, дописанная в длинную таблицу, вытесняет из карты прежнюю последнюю; та никуда не делась.
#[test]
fn a_row_pushed_out_of_the_shown_part_is_not_called_deleted() {
    let _one = alone();
    let names: Vec<String> = (0..120).map(|n| format!("Статья расходов {n}")).collect();
    let mut rows: Vec<Vec<&str>> = vec![vec!["Статья", "Сумма"]];
    rows.extend(names.iter().map(|name| vec![name.as_str(), "10"]));
    let map = |rows: &[Vec<&str>]| {
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        crate::sheet_map(&sheet(&rows), false).unwrap().0
    };
    let before = map(&rows);
    rows.push(vec!["Новая", "7"]);
    let told = crate::changed(crate::App::Excel, Some(&before), &map(&rows), 1500);
    assert!(told.contains("122: Новая | 7"), "{told}");
    assert!(told.contains("121: Статья расходов 119 | 10"), "{told}");
    assert!(!told.contains("больше нет"), "{told}");
}

fn sheet(rows: &[&[&str]]) -> Book {
    let book = Book::with(&[]);
    let mut cells = Cells::new();
    for (r, row) in (1u32..).zip(rows) {
        for (c, text) in (1u32..).zip(*row) {
            if !text.is_empty() {
                let value = text
                    .parse()
                    .map_or_else(|_| Val::Str((*text).to_owned()), Val::Num);
                cells.insert((r, c), value);
            }
        }
    }
    book.sheets.borrow_mut()[0] = cells;
    book
}

/// Что лежит в ячейке: значение или формула как записана.
fn held(book: &Book, at: &str) -> String {
    match book.sheets.borrow()[0].get(&spot(at)) {
        Some(Val::Str(t)) => t.clone(),
        Some(Val::Num(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Дело прошло целиком, ячейки стали такими, а «верни как было» вернул прежние.
fn check(ask: &str, rows: &[&[&str]], ops: &str, want: &[(&str, &str)]) {
    let book = sheet(rows);
    let before = book.sheets.borrow()[0].clone();
    let report = on_sheet(&book, ops);
    assert!(report.failed.is_empty(), "{ask}: {report:?}");
    for (at, value) in want {
        assert_eq!(held(&book, at), *value, "{ask}: {at}");
    }
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    for (at, value) in &before {
        assert_eq!(book.sheets.borrow()[0].get(at), Some(value), "{ask}");
    }
}

const STACKED: &[&[&str]] = &[
    &["Статья", "Сумма"],
    &["Еда", "3"],
    &["Свет", "9"],
    &[],
    &["Доход", "Рублей"],
    &["Оклад", "50"],
    &["Премия", "70"],
];
const BESIDE: &[&[&str]] = &[
    &["Статья", "Сумма", "", "Город", "Продажи"],
    &["Еда", "3", "", "Омск", "10"],
    &["Свет", "9", "", "Пермь", "30"],
];

#[test]
fn two_tables_on_one_sheet_stay_apart() {
    let _one = alone();
    check(
        "отсортируй доходы",
        STACKED,
        r#"{"op":"sort","by":"Рублей","desc":true}"#,
        &[
            ("A6", "Премия"),
            ("A7", "Оклад"),
            ("A2", "Еда"),
            ("A3", "Свет"),
        ],
    );
    check(
        "итог по продажам",
        BESIDE,
        r#"{"op":"total","column":"Продажи"}"#,
        &[
            ("E4", "=SUM(E2:E3)"),
            ("D4", "Итого"),
            ("B4", ""),
            ("A4", ""),
        ],
    );
    check(
        "оба итога",
        STACKED,
        r#"{"op":"total","column":"Рублей"},{"op":"sort","by":"Сумма","desc":true}"#,
        &[("B8", "=SUM(B6:B7)"), ("A2", "Свет"), ("A6", "Оклад")],
    );
    check(
        "налог рядом с расходами",
        BESIDE,
        r#"{"op":"add_column","header":"Налог"}"#,
        &[("C1", "Налог"), ("D1", "Город")],
    );
}

#[test]
fn headers_titles_and_gaps_are_understood() {
    let _one = alone();
    check(
        "двухэтажная шапка",
        &[
            &["Отдел", "Выручка", ""],
            &["", "Было", "Стало"],
            &["Юг", "1", "2"],
            &["Север", "5", "7"],
        ],
        r#"{"op":"sort","by":"Стало","desc":true}"#,
        &[("A3", "Север"), ("A4", "Юг"), ("B2", "Было")],
    );
    check(
        "название и пустая строка",
        &[
            &["Мой бюджет"],
            &[],
            &["Статья", "Сумма"],
            &["Еда", "3"],
            &["Свет", "9"],
        ],
        r#"{"op":"total","column":"Сумма"}"#,
        &[("B6", "=SUM(B4:B5)"), ("A1", "Мой бюджет")],
    );
    check(
        "пустая строка внутри данных",
        &[&["Статья", "Сумма"], &["Еда", "3"], &[], &["Свет", "9"]],
        r#"{"op":"total","column":"Сумма"}"#,
        &[("B5", "=SUM(B2:B4)")],
    );
    check(
        "итоговая строка уже есть",
        &[
            &["Статья", "Сумма"],
            &["Еда", "3"],
            &["Свет", "9"],
            &["Всего", ""],
        ],
        r#"{"op":"total","column":"Сумма"}"#,
        &[("B4", "=SUM(B2:B3)"), ("B5", "")],
    );
}

#[test]
fn shares_conditions_tops_duplicates_and_dates() {
    let _one = alone();
    let costs: &[&[&str]] = &[
        &["Статья", "Сумма"],
        &["Еда", "300"],
        &["Свет", "90"],
        &["Еда", "300"],
    ];
    check(
        "доля каждой статьи",
        costs,
        r#"{"op":"range","at":"C1","values":[["Доля"]]},{"op":"fill","range":"C2:C4","formula":"=B2/SUM($B$2:$B$4)"},{"op":"number_format","range":"C2:C4","format":"0%"}"#,
        &[("C2", "=B2/SUM($B$2:$B$4)")],
    );
    check(
        "пометь дорогое",
        costs,
        r#"{"op":"range","at":"C1","values":[["Оценка"]]},{"op":"fill","range":"C2:C4","formula":"=IF(B2>100,\"дорого\",\"норм\")"}"#,
        &[("C3", "=IF(B2>100,\"дорого\",\"норм\")")],
    );
    check(
        "три самые большие",
        costs,
        r#"{"op":"conditional","range":"B2:B4","rule":"top","value":3}"#,
        &[("B2", "300")],
    );
    check(
        "найди повторы",
        costs,
        r##"{"op":"conditional","range":"A2:A4","rule":"duplicates","color":"#FDE68A"}"##,
        &[("A4", "Еда")],
    );
    check(
        "сколько дорогих",
        costs,
        r#"{"op":"range","at":"D1","values":[["Дорогих"],["=COUNTIF(B2:B4,\">100\")"]]}"#,
        &[("D2", "=COUNTIF(B2:B4,\">100\")")],
    );
    check(
        "дата оплаты",
        costs,
        r#"{"op":"range","at":"C1","values":[["Оплатить"],["=DATE(2026,3,12)"]]}"#,
        &[("C2", "=DATE(2026,3,12)")],
    );
}

#[test]
fn the_check_sees_holes_and_broken_columns_the_shown_rows_hide() {
    let _one = alone();
    let book = sheet(&[
        &["Имя", "Баллы", "Двойные"],
        &["а", "1", "=B2*2"],
        &["б", "2", "=B3*2"],
        &["в", "3", "=B4*2"],
        &["г", "", "=B5*2"],
        &["д", "5", "7"],
        &["е", "4", "=B7*2"],
    ]);
    let map = crate::sheet_map(&book, false).unwrap().0;
    assert!(map.contains("filled 5/6, first gap B5, unsorted"), "{map}");
    assert!(map.contains("formula breaks at C6"), "{map}");
    let two = crate::sheet_map(&sheet(STACKED), false).unwrap().0;
    assert!(
        two.contains("TABLE A1:B3") && two.contains("TABLE A5:B7"),
        "{two}"
    );
}

#[test]
fn what_was_added_above_or_beside_is_taken_back() {
    let _one = alone();
    // Таблица начинается с B2: записи выше и левее тоже уходят.
    check(
        "подпись над таблицей и сбоку",
        &[&[], &["", "Статья", "Сумма"], &["", "Еда", "3"]],
        r#"{"op":"range","at":"B1","values":[["Мои расходы"]]},{"op":"range","at":"A2","values":[["№"],[1]]}"#,
        &[("B1", "Мои расходы"), ("A2", "№")],
    );
    let book = sheet(&[&["Мои расходы"], &[], &["Статья", "Сумма"], &["Еда", "3"]]);
    on_sheet(
        &book,
        r#"{"op":"insert_rows","row":4},{"op":"list_object","range":"A3:B5"}"#,
    );
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(
        (held(&book, "A4"), held(&book, "A5")),
        ("Еда".to_owned(), String::new())
    );
    let touched = book.touched.borrow();
    assert!(touched.iter().any(|t| t == "Delete 4:4"), "{touched:?}");
    assert!(
        touched.iter().any(|t| t == "Unlist Таблица9"),
        "{touched:?}"
    );
    drop(touched);
    // Бесплатному облаку данные списка без шапки не уходят.
    let names = sheet(&[&["Иванов", "Омск"], &["Петров", "Пермь"]]);
    let brief = crate::sheet_map(&names, true).unwrap().0;
    assert!(!brief.contains("Иванов"), "{brief}");
}

#[test]
fn a_data_row_is_not_a_header_and_a_long_sheet_ends_where_it_ends() {
    let _one = alone();
    // В первой строке данных чисел нет: шапкой остаётся шапка.
    check(
        "налог рядом с людьми",
        &[
            &["Имя", "Город", "Возраст"],
            &["Иван", "Берлин", ""],
            &["Пётр", "Рим", "30"],
        ],
        r#"{"op":"add_column","header":"Налог"}"#,
        &[("D1", "Налог"), ("D2", "")],
    );
    let long: Vec<[String; 2]> = (1..3000)
        .map(|n| [format!("дело {n}"), n.to_string()])
        .collect();
    let mut rows = vec![["Статья".to_owned(), "Сумма".to_owned()]];
    rows.extend(long);
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let refs: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    let map = crate::sheet_map(&sheet(&refs), false).unwrap().0;
    assert!(map.contains("data rows 2-3000"), "{map}");
    assert!(map.contains("3000: дело 2999 | 2999"), "{map}");
}

#[test]
fn another_sheet_than_the_one_seen_is_left_alone() {
    let _one = alone();
    let book = sheet(&[&["Статья", "Сумма"], &["Еда", "3"]]);
    let seen = crate::sheet_map(&book, false).unwrap().1;
    for (place, written) in [(seen.map(|p| p + 1), ""), (seen, "Всё")] {
        let spec = parse_reply(
            App::Excel,
            r#"{"name":"t","ops":[{"op":"on_sheet"},{"op":"range","at":"C1","values":[["Всё"]]}]}"#,
        )
        .unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            place,
            ..Options::default()
        };
        let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        assert_eq!(held(&book, "C1"), written, "{:?}", report.failed);
    }
}

const STOCK: &[&[&str]] = &[
    &["Товар", "Остаток", "Закупка", "Поставщик"],
    &["Стол", "5", "100", "Дом"],
    &["Стул", "20", "40", "Свет"],
];

#[test]
fn values_change_in_place_and_formulas_stay() {
    let _one = alone();
    check(
        "цены на пять процентов",
        STOCK,
        r#"{"op":"change","range":"C2:C3","formula":"=C2*2"}"#,
        &[("C2", "200"), ("C3", "80"), ("E2", ""), ("C1", "Закупка")],
    );
    check(
        "формулы хозяина не портятся",
        &[&["Цена"], &["10"], &["=A2*3"]],
        r#"{"op":"change","range":"A2:A3","formula":"=A2*2"}"#,
        &[("A2", "20"), ("A3", "=A2*3")],
    );
}

#[test]
fn a_filter_a_moved_column_a_deletion_and_a_new_name_all_come_back() {
    let _one = alone();
    check(
        "только от Дома",
        STOCK,
        r#"{"op":"filter","column":"Поставщик","value":"Дом"}"#,
        &[("A3", "Стул")],
    );
    check(
        "меняем местами",
        STOCK,
        r#"{"op":"move_column","column":"Закупка","before":"Остаток"}"#,
        &[("B1", "Закупка"), ("C1", "Остаток"), ("B2", "100")],
    );
    check(
        "лист в Декабрь",
        STOCK,
        r#"{"op":"rename_sheet","name":"Декабрь"}"#,
        &[],
    );
    // Удаление: только когда хозяин просил.
    let book = sheet(STOCK);
    let ops = r#"{"op":"delete_columns","column":"Поставщик"}"#;
    let report = on_sheet(&book, ops);
    assert_eq!(report.done, 0);
    assert_eq!(held(&book, "D1"), "Поставщик");
    for (ops, at, was) in [
        (ops, "D1", "Поставщик"),
        (r#"{"op":"delete_rows","row":2}"#, "A2", "Стол"),
    ] {
        let book = sheet(STOCK);
        let spec = parse_reply(
            App::Excel,
            &format!(r#"{{"name":"t","ops":[{{"op":"on_sheet"}},{ops}]}}"#),
        )
        .unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            may_delete: true,
            ..Options::default()
        };
        let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        assert!(report.failed.is_empty(), "{report:?}");
        assert_ne!(held(&book, at), was);
        restore(&book, take_fresh().expect("копия снята")).unwrap();
        assert_eq!(held(&book, at), was);
    }
    for yes in [
        "убери поставщика",
        "удали столбец, который не нужен",
        "не нужен поставщик, выкинь его",
    ] {
        assert!(crate::wants_delete(yes), "{yes}");
    }
    for no in [
        "ничего не надо удалять",
        "ничего не удаляй, добавь строку",
        "сделай без удаления строк",
        "удалять ничего не нужно",
        "таблица про удалённую работу",
        "сколько удалось продать",
        "don't delete anything",
    ] {
        assert!(!crate::wants_delete(no), "{no}");
    }
}

#[test]
fn a_row_condition_is_written_in_the_owners_language() {
    let _one = alone();
    let book = sheet(STOCK);
    let report = on_sheet(
        &book,
        r##"{"op":"conditional","range":"A2:D3","rule":"formula","formula":"=AND($B2<10,$C2>1)","color":"#FCA5A5"}"##,
    );
    assert!(report.failed.is_empty(), "{report:?}");
    let touched = book.touched.borrow();
    assert!(
        touched.iter().any(|t| t.contains("=AND($B2<10;$C2>1)")),
        "{touched:?}"
    );
}

#[test]
fn a_text_code_stays_text_when_changed() {
    let _one = alone();
    check(
        "пробелы по краям убраны",
        &[&["Код"], &[" ааа "]],
        r#"{"op":"change","range":"A2","formula":"=TRIM(A2)"}"#,
        &[("A2", "ааа")],
    );
}

#[test]
fn a_trimmed_code_is_not_turned_into_a_number() {
    let _one = alone();
    let book = sheet(&[&["Код"], &["abc"]]);
    book.sheets.borrow_mut()[0].insert(spot("A2"), Val::Str(" 00123 ".to_owned()));
    let report = on_sheet(
        &book,
        r#"{"op":"change","range":"A2","formula":"=TRIM(A2)"}"#,
    );
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(held(&book, "A2"), "'00123");
}

#[test]
fn rows_found_by_a_condition_go_only_when_asked_and_come_back() {
    let _one = alone();
    let rows: &[&[&str]] = &[
        &["Имя", "Пропуски"],
        &["Аня", "12"],
        &["Боря", "15"],
        &["Вера", "3"],
        &["Глеб", "11"],
    ];
    let ops =
        r#"{"op":"on_sheet"},{"op":"delete_rows","column":"Пропуски","rule":"greater","value":10}"#;
    for may_delete in [false, true] {
        let book = sheet(rows);
        let spec = parse_reply(App::Excel, &format!(r#"{{"name":"t","ops":[{ops}]}}"#)).unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            may_delete,
            ..Options::default()
        };
        let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        if !may_delete {
            assert_eq!(report.done, 0);
            assert_eq!(held(&book, "A2"), "Аня");
            continue;
        }
        assert!(report.failed.is_empty(), "{report:?}");
        assert_eq!(
            (held(&book, "A2"), held(&book, "A3")),
            ("Вера".to_owned(), String::new())
        );
        restore(&book, take_fresh().expect("копия снята")).unwrap();
        for (at, name) in [("A2", "Аня"), ("A3", "Боря"), ("A5", "Глеб")] {
            assert_eq!(held(&book, at), name);
        }
    }
}

#[test]
fn a_condition_that_means_something_else_in_the_cell_deletes_nothing() {
    let _one = alone();
    let rows: &[&[&str]] = &[&["Имя", "Дата"], &["Аня", "46000"], &["Боря", "46100"]];
    for (value, format) in [("2025", "dd.mm.yyyy"), ("1 января", "General")] {
        let book = sheet(rows);
        for row in [2, 3] {
            book.formats
                .borrow_mut()
                .insert((row, 2), format.to_owned());
        }
        let op = format!(
            r#"{{"name":"t","ops":[{{"op":"on_sheet"}},{{"op":"delete_rows","column":"Дата","rule":"greater","value":"{value}"}}]}}"#
        );
        let spec = parse_reply(App::Excel, &op).unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            may_delete: true,
            ..Options::default()
        };
        let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        assert!(!report.failed.is_empty(), "{format}");
        assert_eq!(held(&book, "A3"), "Боря");
    }
}

#[test]
fn filtering_empty_cells_sets_a_filter_instead_of_clearing_it() {
    let _one = alone();
    let book = sheet(STOCK);
    let report = on_sheet(
        &book,
        r#"{"op":"filter","column":"Закупка","rule":"empty"}"#,
    );
    assert!(report.failed.is_empty(), "{report:?}");
    let touched = book.touched.borrow();
    assert!(
        touched.iter().any(|t| t.contains("AutoFilter")),
        "{touched:?}"
    );
}

#[test]
fn a_percent_condition_needs_the_sign() {
    let _one = alone();
    let rows: &[&[&str]] = &[&["Имя", "Доля"], &["Аня", "0.05"], &["Боря", "0.2"]];
    for (value, left) in [("0.1", "Боря"), ("10%", "")] {
        let book = sheet(rows);
        for row in [2, 3] {
            book.formats.borrow_mut().insert((row, 2), "0%".to_owned());
        }
        let op = format!(
            r#"{{"name":"t","ops":[{{"op":"on_sheet"}},{{"op":"delete_rows","column":"Доля","rule":"greater","value":"{value}"}}]}}"#
        );
        let spec = parse_reply(App::Excel, &op).unwrap();
        let options = Options {
            pause: std::time::Duration::ZERO,
            may_delete: true,
            ..Options::default()
        };
        let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        assert_eq!(report.failed.is_empty(), left.is_empty(), "{report:?}");
        assert_eq!(held(&book, "A3"), left);
        assert_eq!(held(&book, "A2"), "Аня");
    }
}

#[test]
fn a_title_goes_above_the_table_and_the_data_stays() {
    let _one = alone();
    let book = sheet(STOCK);
    let report = on_sheet(&book, r#"{"op":"title","text":"Склад"}"#);
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(held(&book, "A1"), "Склад");
    assert_eq!(
        (held(&book, "A2"), held(&book, "A3")),
        ("Товар".into(), "Стол".into())
    );
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(held(&book, "A1"), "Товар");
}

#[test]
fn a_title_never_cuts_the_neighbouring_table() {
    let _one = alone();
    let book = sheet(&[
        &["Товар", "Цена", "", "", ""],
        &["Стол", "5", "", "", ""],
        &["Стул", "7", "", "Имя", "Балл"],
        &["Шкаф", "9", "", "Аня", "4"],
    ]);
    let report = on_sheet(&book, r#"{"op":"title","text":"Оценки","column":"Балл"}"#);
    assert!(
        report
            .failed
            .iter()
            .any(|(_, why)| why.contains("разрезала")),
        "{report:?}"
    );
    assert_eq!(held(&book, "A3"), "Стул");
}

#[test]
fn hidden_grid_lines_come_back() {
    let _one = alone();
    let book = sheet(STOCK);
    let report = on_sheet(
        &book,
        r#"{"op":"gridlines","show":false},{"op":"borders","style":"thin"}"#,
    );
    assert!(report.failed.is_empty(), "{report:?}");
    assert!(book.no_grid.get());
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert!(!book.no_grid.get());
}

#[test]
fn a_sheet_copy_is_removed_by_undo_only_while_untouched() {
    let _one = alone();
    for edited in [false, true] {
        let book = sheet(STOCK);
        let report = on_sheet(&book, r#"{"op":"copy_sheet"}"#);
        assert!(report.failed.is_empty(), "{report:?}");
        if edited {
            let copy = book.copy.get().0;
            book.sheets.borrow_mut()[copy].insert((9, 1), Val::Str("моё".to_owned()));
        }
        let back = restore(&book, take_fresh().expect("копия снята"));
        assert_eq!(back.is_err(), edited, "{back:?}");
        assert_eq!(book.copy.get().2, !edited);
    }
}

#[test]
fn a_table_is_split_and_summed_on_new_sheets_and_undo_removes_them() {
    let _one = alone();
    let rows: &[&[&str]] = &[
        &["Город", "Сумма"],
        &["Тула", "10"],
        &["М6*20", "20"],
        &["Тула", "35"],
        &["", "5"],
        &["М6*120", "7"],
    ];
    let ops = r#"{"op":"summary","by":"Город","chart":"column"},{"op":"split_sheets","by":"Город"},{"op":"hide_column","column":"Сумма"}"#;
    let book = sheet(rows);
    let report = on_sheet(&book, ops);
    assert!(report.failed.is_empty(), "{report:?}");
    let names = book.names.borrow().clone();
    let of = |name: &str| *names.iter().find(|(_, n)| *n == name).unwrap().0;
    assert_eq!(book.column(of("Тула"), 2), ["Сумма", "10", "35"]);
    assert_eq!(book.column(of("М6 20"), 2), ["Сумма", "20"]);
    assert_eq!(book.column(of("Без значения"), 2), ["Сумма", "5"]);
    let summary = of("Сводка");
    let shown = book.column(summary, 1);
    let keys = [
        "'Город",
        "'Тула",
        "'М6*20",
        "'М6*120",
        "'Без значения",
        "'Итого",
    ];
    assert_eq!(shown, keys);
    // Звёздочка — просто знак: «М6*20» не захватил «М6*120».
    assert_eq!(book.column(summary, 2)[1..4], ["2", "1", "1"]);
    // Лист хозяина не тронут, после возврата новых листов нет.
    assert_eq!(book.column(0, 2), ["Сумма", "10", "20", "35", "5", "7"]);
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(book.gone.borrow().len(), 5);

    // Счёт не сошёлся: сводки с неверными числами на листе не остаётся.
    let mut book = sheet(rows);
    book.broken = true;
    let report = on_sheet(&book, r#"{"op":"summary","by":"Город"}"#);
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert_eq!(book.gone.borrow().len(), 1);
}

#[test]
fn a_blank_owner_sheet_is_finished_like_our_own() {
    let _one = alone();
    let table = r#"{"op":"range","at":"A1","values":[["Статья","Сумма"],["Еда",300]]},{"op":"validate","range":"A2:A2","list":["Еда"]}"#;
    // Пустой лист программа отдаёт одной пустой ячейкой.
    let book = Book::with(&[]);
    book.sheets.borrow_mut()[0].insert((1, 1), Val::Empty);
    let report = on_sheet(&book, table);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(
        book.touched.borrow().iter().any(|t| t == "PrintTitleRows"),
        "{:?}",
        book.touched.borrow()
    );
    // Занятый лист не оформляется, а проверка ввода не ложится поверх хозяйской.
    let book = Book::with(&SALES);
    let report = on_sheet(&book, r#"{"op":"validate","range":"A2:A4","list":["Еда"]}"#);
    assert_eq!(report.failed.len(), 1);
    assert!(!book.touched.borrow().iter().any(|t| t == "PrintTitleRows"));
}

/// Итог на новом листе той же книги: формулы читают лист хозяина, он сам не меняется.
#[test]
fn a_new_sheet_reads_the_owner_sheet_and_goes_on_undo() {
    let _one = alone();
    let book = Book::with(&SALES);
    let ops = r#"{"op":"new_sheet","name":"План"},{"op":"range","at":"A1","values":[["Всего"],["=MAX(SRC!$B$2:$B$4)*2"]]}"#;
    let report = on_sheet(&book, ops);
    assert!(report.failed.is_empty(), "{report:?}");
    let names = book.names.borrow().clone();
    let plan = *names.iter().find(|(_, n)| *n == "План").unwrap().0;
    let formula = book.sheets.borrow()[plan].get(&(2, 1)).cloned();
    assert_eq!(
        formula,
        Some(Val::Str("=MAX('Лист1'!$B$2:$B$4)*2".to_owned()))
    );
    assert_eq!(book.column(0, 2), ["Сумма", "300", "500", "20"]);
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(*book.gone.borrow(), [plan]);
}

/// Возврат сдвигает ссылки в формулах нового листа: это не правка хозяина, лист уходит.
#[test]
fn a_new_sheet_goes_even_when_undo_moves_the_rows_it_reads() {
    let _one = alone();
    let book = Book::with(&SALES);
    let ops = r#"{"op":"insert_rows","row":2},{"op":"new_sheet","name":"План"},{"op":"range","at":"A1","values":[["=MAX(SRC!$B$2:$B$4)*2"]]}"#;
    let report = on_sheet(&book, ops);
    assert!(report.failed.is_empty(), "{report:?}");
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(book.gone.borrow().len(), 1);
}

/// Грязный список: числа и имена приводятся, повторы уходят, «верни» возвращает как было.
#[test]
fn a_dirty_list_is_cleaned_and_repeats_go() {
    let _one = alone();
    let rows: &[&[&str]] = &[
        &["Клиент", "Сумма"],
        &["Орлов", "1 200,50 ₽"],
        &["орлов ", "1200.5"],
        &["Ким", "70"],
        &["КИМ", "80"],
    ];
    let ops = r#"{"op":"on_sheet"},{"op":"clean","column":"Клиент","as":"text"},{"op":"clean","column":"Сумма","as":"number"},{"op":"remove_duplicates"}"#;
    let book = sheet(rows);
    let spec = parse_reply(App::Excel, &format!(r#"{{"name":"t","ops":[{ops}]}}"#)).unwrap();
    let options = Options {
        pause: std::time::Duration::ZERO,
        may_delete: true,
        ..Options::default()
    };
    let report = run_job(&book, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(book.column(0, 1), ["Клиент", "Орлов", "Ким", "Ким"]);
    assert_eq!(book.column(0, 2), ["Сумма", "1200.5", "70", "80"]);
    restore(&book, take_fresh().expect("копия снята")).unwrap();
    assert_eq!(held(&book, "A3"), "орлов ");
    assert_eq!(held(&book, "B2"), "1 200,50 ₽");
}

#[test]
fn a_two_way_summary_keeps_the_table_order_and_leaves_empty_crossings_blank() {
    let _one = alone();
    let rows: &[&[&str]] = &[
        &["Месяц", "Статья", "Сумма"],
        &["Март", "Свет", "10"],
        &["Апрель", "Аренда", "20"],
        &["Март", "Аренда", "30"],
    ];
    let book = sheet(rows);
    let report = on_sheet(&book, r#"{"op":"summary","by":"Месяц","across":"Статья"}"#);
    assert!(report.failed.is_empty(), "{report:?}");
    let names = book.names.borrow().clone();
    let summary = *names.iter().find(|(_, n)| *n == "Сводка").unwrap().0;
    // Порядок как в таблице, а не по алфавиту; итоги последними.
    assert_eq!(
        book.column(summary, 1),
        ["'Месяц / Статья: Сумма", "'Март", "'Апрель", "'Итого"]
    );
    let text = |at: (u32, u32)| match book.get(summary, at) {
        Val::Str(s) => s,
        _ => String::new(),
    };
    let head: Vec<String> = (2..=4).map(|c| text((1, c))).collect();
    assert_eq!(head, ["'Свет", "'Аренда", "'Итого"]);
    let crossing = text((2, 2));
    assert!(crossing.starts_with("=IF(SUMPRODUCT("), "{crossing}");
    assert!(crossing.contains(r#")=0,"","#), "{crossing}");
}

/// Исправить формулы значит записать верную во весь столбец, вместо сломанных и чисел руками.
#[test]
fn wrong_formulas_are_replaced_by_the_right_one() {
    let _one = alone();
    let rows: &[&[&str]] = &[
        &["Цена", "С налогом"],
        &["10", "=A2*2"],
        &["20", "=1/0"],
        &["30", "77"],
    ];
    let whole = r#"{"op":"fill","range":"B2:B4","formula":"=A2*2","replace":true}"#;
    check(
        "исправь формулы",
        rows,
        whole,
        &[("B2", "=A2*2"), ("B3", "=A3*2"), ("B4", "=A4*2")],
    );
    // Одно число среди формул тоже становится формулой, а не другим числом.
    let one = r#"{"op":"fill","range":"B4:B4","formula":"=A4*2","replace":true}"#;
    check("одно число", rows, one, &[("B3", "=1/0"), ("B4", "=A4*2")]);
}

/// Новый лист не вышел: предназначенное ему не ложится на лист хозяина.
#[test]
fn what_was_meant_for_a_new_sheet_never_lands_on_the_owner_sheet() {
    let _one = alone();
    let mut book = Book::with(&SALES);
    book.sealed = true;
    let before = book.sheets.borrow()[0].clone();
    let ops = r#"{"op":"new_sheet","name":"План"},{"op":"range","at":"A1","values":[["Отчёт"]],"replace":true},{"op":"range","at":"D1","values":[["Ещё"]]}"#;
    let report = on_sheet(&book, ops);
    assert_eq!(report.failed.len(), 3, "{report:?}");
    assert_eq!(book.sheets.borrow()[0], before);
}

/// Просили только пустой лист: он остаётся, а столбцы хозяина не подгоняются.
#[test]
fn an_empty_new_sheet_stays_and_the_owner_sheet_keeps_its_look() {
    let _one = alone();
    let book = Book::with(&SALES);
    let report = on_sheet(&book, r#"{"op":"new_sheet","name":"План"}"#);
    assert!(report.failed.is_empty(), "{report:?}");
    assert!(book.gone.borrow().is_empty());
    assert!(!book.touched.borrow().iter().any(|t| t == "AutoFit"));
}

/// Excel, который после `calm` записей отвергает `refuses` вызовов: хозяин правит ячейку.
struct Typing {
    book: Book,
    calm: std::cell::Cell<usize>,
    refuses: std::cell::Cell<usize>,
}

impl Typing {
    fn busy(&self) -> Result<(), ComError> {
        let left = self.refuses.get();
        if self.calm.get() > 0 || left == 0 {
            return Ok(());
        }
        self.refuses.set(left - 1);
        Err(ComError::Busy(crate::Hold::Other))
    }
}

impl Com for Typing {
    type Obj = String;

    fn hold(&self) -> crate::Hold {
        crate::Hold::Cell
    }

    fn attach(&self, prog_id: &str) -> Result<String, ComError> {
        self.busy()?;
        self.book.attach(prog_id)
    }

    fn create(&self, _: &str) -> Result<String, ComError> {
        panic!("Excel уже открыт")
    }

    fn call(&self, o: &String, name: &str, a: &[Val<String>]) -> Result<Val<String>, ComError> {
        self.busy()?;
        self.book.call(o, name, a)
    }

    fn put(
        &self,
        o: &String,
        name: &str,
        a: &[Val<String>],
        value: Val<String>,
    ) -> Result<(), ComError> {
        self.busy()?;
        if name == "Value2" {
            self.calm.set(self.calm.get().saturating_sub(1));
        }
        self.book.put(o, name, a, value)
    }
}

/// Правка ячейки: мимолётная пережидается, долгая называется, а начатая запись не «не вышла».
#[test]
fn a_cell_being_edited_is_waited_out_briefly_and_a_torn_write_is_told() {
    let _one = alone();
    let ops = r#"{"name":"t","ops":[{"op":"on_sheet"},
{"op":"range","at":"D1","values":[["а"],["б"],["в"]]},
{"op":"range","at":"E1","values":[["г"]]}]}"#;
    let spec = parse_reply(App::Excel, ops).unwrap();
    let options = Options {
        pause: std::time::Duration::ZERO,
        ..Options::default()
    };
    let go = |calm: usize, refuses: usize| {
        let com = crate::Patient::new(Typing {
            book: Book::with(&SALES),
            calm: calm.into(),
            refuses: refuses.into(),
        });
        let done = run_job(&com, App::Excel, &spec, options, &|| false, &|| {});
        (done, com)
    };
    let (done, com) = go(1, 3);
    let report = done.unwrap();
    assert_eq!((report.done, report.busy, report.partial), (2, None, false));
    let typing = com.into_inner();
    assert_eq!(typing.book.column(0, 4)[..3], ["а", "б", "в"]);
    let wrote = typing.book.touched.into_inner();
    assert_eq!(wrote.iter().filter(|t| *t == "Value2").count(), 4);

    // Ничего не начато: причина, и второй Excel не запускается.
    assert_eq!(go(0, usize::MAX).0, Err(ComError::Busy(crate::Hold::Cell)));

    let (done, com) = go(1, usize::MAX);
    let report = done.unwrap();
    assert_eq!(report.done, 0);
    assert_eq!(
        (report.busy, report.partial),
        (Some(crate::Hold::Cell), true)
    );
    // Дальше первой записи не пошло и столбец E не тронут.
    let typing = com.into_inner();
    assert_eq!(typing.book.size(0).1, 4);
}
