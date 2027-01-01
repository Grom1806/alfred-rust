//! Excel: всегда свой лист (в новой книге — первый), ячейки хозяина не перезаписываются.

use super::excel_backup::{Added, Pending, Step};
use super::excel_data::Table;
use super::{Com, ComError, Document, Res, Session, Val, chart_type, rgb, style_chart};
use crate::contrast;
use crate::ops::{Cell, Input, Op, TableStyle, address, cell_ref};

mod apply;
mod own;
pub(super) use own::{on_new_sheets, put_formula, wrote_here};

#[allow(clippy::struct_field_names)]
pub(super) struct Sheet<O> {
    pub(super) app: O,
    pub(super) sheet: O,
    /// Таблица хозяина на открытом листе или почему с ней работать нельзя.
    pub(super) table: Option<Result<Table, String>>,
    /// Копия книги, снятая до правок.
    pub(super) backup: Option<Pending>,
    /// Что задание добавило на лист хозяина: для «верни как было».
    pub(super) added: Added,
    /// Почему лист хозяина не трогать совсем (нет копии или самого листа).
    pub(super) locked: Option<String>,
    /// Лист хозяина был пуст: таблица на нём целиком наша.
    pub(super) blank: bool,
    /// Новые листы этого задания: имя из просьбы и сам лист.
    pub(super) own: Vec<(String, Self)>,
    /// Какой из них сейчас принимает операции.
    pub(super) onto: Option<usize>,
    /// Последний новый лист не вышел: его операции никуда не идут.
    pub(super) lost: bool,
    /// Легло ли что-то на этот новый лист; `None`: ещё ничего не клали.
    pub(super) landed: Option<bool>,
}

impl<O: Clone> Sheet<O> {
    pub(super) fn new<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        doc: &Document<O>,
        ops: &[Op],
        seen: Option<u64>,
    ) -> Res<Self> {
        // Открытых книг не было: «на открытом листе» значит на новом.
        let new_is_fine = doc.created && ops.iter().all(|o| matches!(o, Op::OnSheet {}));
        if ops.iter().any(Op::on_owner_table) && !new_is_fine {
            return Self::on_table(s, doc, ops, seen);
        }
        let sheets = s.obj(&doc.document, "Worksheets", &[])?;
        let sheet = if doc.created {
            s.item(&doc.document, "Worksheets", 1)?
        } else {
            s.obj(&sheets, "Add", &[])?
        };
        s.call(&sheet, "Activate", &[])?;
        Ok(Self {
            app: doc.app.clone(),
            sheet,
            table: None,
            backup: None,
            added: Added::default(),
            locked: None,
            blank: false,
            own: Vec::new(),
            onto: None,
            lost: false,
            landed: None,
        })
    }

    pub(super) fn range<C: Com<Obj = O>>(&self, s: &Session<'_, C>, at: &str) -> Res<O> {
        let one = |part: &str| s.obj(&self.sheet, "Range", &[Val::Str(part.trim().to_owned())]);
        if !at.contains([',', ';']) {
            return one(at);
        }
        // Области врозь собираются Union: строку с разделителем Excel хозяина не принял.
        let parts = at
            .split([',', ';'])
            .map(|part| one(part).map(Val::Obj))
            .collect::<Res<Vec<_>>>()?;
        let program = s.obj(&self.sheet, "Application", &[])?;
        s.obj(&program, "Union", &parts)
    }

    /// Диапазон диаграммы. Мозг порой даёт один столбец названий: числа тогда в соседнем.
    fn with_numbers<C: Com<Obj = O>>(&self, s: &Session<'_, C>, at: &str) -> Res<O> {
        let wider = || {
            let (from, to) = at.split_once(':')?;
            let ((column, top), (last, bottom)) = (cell_ref(from)?, cell_ref(to)?);
            let value = |column| {
                let cell = self.range(s, &address(column, bottom)).ok()?;
                s.call(&cell, "Value", &[]).ok()
            };
            (column == last
                && matches!(value(column), Some(Val::Str(_)))
                && matches!(value(column + 1), Some(Val::Int(_) | Val::Num(_))))
            .then(|| format!("{}:{}", address(column, top), address(column + 1, bottom)))
        };
        self.range(s, wider().as_deref().unwrap_or(at))
    }

    /// Превратить диапазон с шапкой в таблицу Excel.
    pub(super) fn list_object<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        range: O,
        style: TableStyle,
    ) -> Res<String> {
        let lists = s.obj(&self.sheet, "ListObjects", &[])?;
        // xlSrcRange = 1, xlYes = 1.
        let list = s.obj(
            &lists,
            "Add",
            &[Val::Int(1), Val::Obj(range), Val::Missing, Val::Int(1)],
        )?;
        s.put(&list, "TableStyle", Val::Str(table_style(style).to_owned()))?;
        s.text(&list, "Name")
    }

    /// Операция пишет значения в занятую ячейку хозяина без `replace` — отказ целиком.
    fn keep_theirs<C: Com<Obj = O>>(&self, s: &Session<'_, C>, op: &Op) -> Res<()> {
        let bad = || ComError::Failed("адрес".to_owned());
        let (left, top, wanted) = match op {
            Op::Range {
                at,
                values,
                replace: false,
                ..
            } => {
                let (left, top) = cell_ref(at).ok_or_else(bad)?;
                (left, top, Some(values))
            }
            Op::Fill {
                range,
                replace: false,
                ..
            } => {
                let first = range.split(':').next().ok_or_else(bad)?;
                let (left, top) = cell_ref(&first.replace('$', "")).ok_or_else(bad)?;
                (left, top, None)
            }
            _ => return Ok(()),
        };
        let span = match (op, wanted) {
            (_, Some(values)) => {
                let rows = u32::try_from(values.len()).map_err(|_| bad())?;
                let cols = values.iter().map(Vec::len).max().unwrap_or(0);
                let cols = u32::try_from(cols).map_err(|_| bad())?;
                if rows == 0 || cols == 0 {
                    return Ok(());
                }
                format!(
                    "{}:{}",
                    address(left, top),
                    address(left + cols - 1, top + rows - 1)
                )
            }
            (Op::Fill { range, .. }, None) => range.clone(),
            _ => return Ok(()),
        };
        let now = s.grid(&self.range(s, &span)?, "Formula")?;
        for (r, row) in now.iter().enumerate() {
            for (c, here) in row.iter().enumerate() {
                let held = match here {
                    Val::Empty => continue,
                    Val::Str(t) if t.is_empty() => continue,
                    Val::Str(t) => t.clone(),
                    Val::Num(n) => n.to_string(),
                    Val::Int(i) => i.to_string(),
                    _ => String::new(),
                };
                let new = wanted.map(|v| v.get(r).and_then(|line| line.get(c)));
                let same = match new {
                    // Здесь операция ничего не пишет.
                    Some(None | Some(Cell::Blank)) => true,
                    Some(Some(Cell::Number(n))) => held
                        .parse::<f64>()
                        .is_ok_and(|h| h.to_bits() == n.to_bits()),
                    Some(Some(Cell::Text(t))) => held == *t,
                    None => false,
                };
                if !same {
                    let at = address(
                        left + u32::try_from(c).unwrap_or(0),
                        top + u32::try_from(r).unwrap_or(0),
                    );
                    return Err(ComError::Failed(format!("ячейка {at} занята")));
                }
            }
        }
        Ok(())
    }

    /// Вставить строки или столбцы и заново разобрать таблицу: всё ниже и правее уехало.
    fn insert<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        collection: &'static str,
        span: String,
    ) -> Res<()> {
        let lines = s.obj(&self.sheet, collection, &[Val::Str(span.clone())])?;
        s.call(&lines, "Insert", &[])?;
        if self.table.is_some() {
            self.added.steps.push(Step::Inserted(collection, span));
        }
        if self.table.is_some() {
            self.table = Some(
                self.read_table(s, std::iter::empty())
                    .map_err(|e| e.to_string()),
            );
        }
        Ok(())
    }

    /// Окно впереди, только если в нём наш лист: хозяин мог перейти в свою книгу.
    pub(super) fn own_window<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<O> {
        let window = s.obj(&self.app, "ActiveWindow", &[])?;
        let front = s.obj(&window, "ActiveSheet", &[])?;
        let named = |sheet: &O| -> Res<(String, String)> {
            let book = s.obj(sheet, "Parent", &[])?;
            Ok((s.text(&book, "Name")?, s.text(sheet, "Name")?))
        };
        if named(&front)? == named(&self.sheet)? {
            Ok(window)
        } else {
            Err(ComError::Failed("впереди уже другая таблица".to_owned()))
        }
    }

    /// Стоит ли на этих ячейках правило ввода хозяина: его не заменить и не вернуть.
    fn ruled<C: Com<Obj = O>>(&self, s: &Session<'_, C>, target: &O) -> bool {
        let cells = s.obj(&self.sheet, "Cells", &[]);
        // xlCellTypeAllValidation = -4174; правил на листе нет, значит, программа отказывает.
        let Ok(ruled) = cells.and_then(|c| s.obj(&c, "SpecialCells", &[Val::Int(-4174)])) else {
            return false;
        };
        let both = [Val::Obj(target.clone()), Val::Obj(ruled)];
        !matches!(s.call(&self.app, "Intersect", &both), Ok(Val::Empty))
    }

    /// Проверка ввода: выпадающий список, неотрицательное число или дата. Чужие правила в таблице
    /// хозяина не заменяются.
    fn validate<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        range: &str,
        list: &[String],
        rule: Input,
    ) -> Res<()> {
        let target = self.range(s, range)?;
        if self.table.is_some() && !self.blank {
            // Свои правила этого же задания не чужие: повтор их заменяет.
            if !self.added.ruled.iter().any(|r| r == range) && self.ruled(s, &target) {
                return Err(ComError::Failed(
                    "на этих ячейках уже стоит ваше правило ввода".to_owned(),
                ));
            }
            self.added.ruled.push(range.to_owned());
        }
        let check = s.obj(&target, "Validation", &[])?;
        // Повтор на том же диапазоне без этого не встаёт; лист свой, чужих правил тут нет.
        let _ = s.delete_validation(&check);
        // xlValidateList = 3, xlValidateDecimal = 2, xlValidateDate = 4; xlValidAlertStop = 1;
        // xlBetween = 1, xlGreaterEqual = 7.
        let add = |kind: i32, operator: i32, first: String| {
            let args = [
                Val::Int(kind),
                Val::Int(1),
                Val::Int(operator),
                Val::Str(first),
            ];
            s.call(&check, "Add", &args).map(|_| ())
        };
        if list.is_empty() {
            return match rule {
                Input::Number => add(2, 7, "0".to_owned()),
                // 1 января 2000 года числом: вид даты зависит от языка.
                Input::Date => add(4, 7, "36526".to_owned()),
            };
        }
        // Программа из кода ждёт запятую, но на части систем свой разделитель (xlListSeparator
        // = 5). Узнаётся делом: по ячейке, где уже стоит значение из списка.
        let local = match s.call(&self.app, "International", &[Val::Int(5)]) {
            Ok(Val::Str(t)) if !t.is_empty() && t != "," => Some(t),
            _ => None,
        };
        let filled = s
            .grid(&target, "Value2")?
            .iter()
            .enumerate()
            .find_map(|(r, row)| {
                row.iter()
                    .position(|v| matches!(v, Val::Str(t) if list.contains(t)))
                    .map(|c| (r, c))
            });
        for comma in std::iter::once(",".to_owned()).chain(local) {
            add(3, 1, list.join(&comma))?;
            let Some((r, c)) = filled else {
                return Ok(());
            };
            let at = |n: usize| Val::Int(i32::try_from(n + 1).unwrap_or(1));
            let cell = s.obj(&target, "Cells", &[at(r), at(c)])?;
            let fits = s
                .path(&cell, &["Validation"])
                .and_then(|v| s.call(&v, "Value", &[]));
            if !matches!(fits, Ok(Val::Bool(false) | Val::Int(0))) {
                return Ok(());
            }
            s.delete_validation(&check)?;
        }
        Err(ComError::Failed("список ввода не встал".to_owned()))
    }
}

/// Вид совпавших с правилом ячеек: заливка с читаемым на ней текстом, жирный или то и другое.
fn paint<C: Com>(
    s: &Session<'_, C>,
    rule: &C::Obj,
    (color, bold): (Option<&str>, bool),
) -> Res<()> {
    if bold {
        s.set(rule, &["Font"], "Bold", Val::Bool(true))?;
        if color.is_none() {
            return Ok(());
        }
    }
    let color = color.unwrap_or("#C6EFCE");
    if let Some(ink) = readable(None, Some(color)) {
        s.set(rule, &["Font"], "Color", Val::Int(ink))?;
    }
    s.set(rule, &["Interior"], "Color", Val::Int(rgb(color)))
}

/// Название готового стиля таблицы.
pub(super) const fn table_style(style: TableStyle) -> &'static str {
    match style {
        TableStyle::Light => "TableStyleLight9",
        TableStyle::Medium => "TableStyleMedium2",
        TableStyle::Dark => "TableStyleDark2",
    }
}

/// Цвет текста ячейки: заданный, если он читается на заливке (или белом листе), иначе подобранный.
/// `None` — оставить как есть.
fn readable(color: Option<&str>, fill: Option<&str>) -> Option<i32> {
    let back = [fill.map_or(0x00FF_FFFF, contrast::parse)];
    let asked = color.map(contrast::parse);
    let ink = match asked {
        Some(c) if contrast::worst(c, &back) >= contrast::LARGE_TEXT => c,
        None if fill.is_none() => return None,
        _ => contrast::ink(&back),
    };
    Some(contrast::swap(ink).cast_signed())
}

/// Пустая диаграмма на листе.
pub(super) fn place_chart<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    spec: &crate::ops::Chart,
) -> Res<C::Obj> {
    let shapes = s.obj(sheet, "Shapes", &[])?;
    s.obj(
        &shapes,
        "AddChart2",
        &[
            Val::Int(-1),
            Val::Int(chart_type(spec.kind)),
            Val::Num(spec.x.unwrap_or(420.0)),
            Val::Num(spec.y.unwrap_or(20.0)),
            Val::Num(spec.w.unwrap_or(480.0)),
            Val::Num(spec.h.unwrap_or(280.0)),
        ],
    )
}

/// Данные и вид диаграммы.
pub(super) fn fill_chart<C: Com>(
    s: &Session<'_, C>,
    shape: &C::Obj,
    source: C::Obj,
    spec: &crate::ops::Chart,
) -> Res<()> {
    let chart = s.obj(shape, "Chart", &[])?;
    s.call(&chart, "SetSourceData", &[Val::Obj(source), Val::Int(2)])?;
    let all = s.obj(&chart, "SeriesCollection", &[])?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let series = s.number(&all, "Count")? as usize;
    style_chart(s, &chart, spec, series.min(8))
}
