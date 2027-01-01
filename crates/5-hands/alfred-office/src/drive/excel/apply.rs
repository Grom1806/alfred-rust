//! Разбор операций своего листа.

use super::super::{Com, ComError, Res, Session, Val, literal, rgb};
use super::own::put_formula;
use super::{Sheet, fill_chart, paint, place_chart, readable};
use crate::drive::excel_split::Wish;
use crate::ops::{Cell, Op, Rule, address, cell_ref};

impl<O: Clone> Sheet<O> {
    /// Операция на своём листе, минуя открытый новый ([`super::own`]).
    pub(in crate::drive) fn apply_here<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &Op,
    ) -> Res<()> {
        // Листа или копии нет: лист хозяина не трогает ничто, даже ширина.
        if let Some(why) = &self.locked {
            return Err(ComError::Failed(why.clone()));
        }
        // На листе хозяина занятую ячейку меняет только операция с `replace`.
        if self.table.is_some() {
            self.keep_theirs(s, op)?;
        }
        match op {
            Op::OnSheet {} => {
                // Вторая часть одного задания: первая могла добавить столбцы и строки.
                if matches!(self.table, Some(Ok(_))) {
                    let table = self.read_table(s, std::iter::empty());
                    self.table = Some(table.map_err(|e| e.to_string()));
                }
                Ok(())
            }
            Op::Cannot {} => Err(ComError::Failed("этого я не умею".to_owned())),
            Op::Change { range, formula } => self.change(s, range, formula),
            Op::Filter {
                column,
                value,
                rule,
            } => {
                // «Пустые» идут без значения: это отбор, а не снятие отбора.
                let value = value
                    .as_deref()
                    .or((*rule == crate::ops::FilterRule::Empty).then_some(""));
                self.filter(s, column.as_deref().zip(value), *rule)
            }
            Op::MoveColumn { column, before } => self.move_column(s, column, before.as_deref()),
            Op::DeleteColumns { column } => self.delete_column(s, column),
            Op::DeleteRows {
                row,
                count,
                column,
                rule,
                value,
            } => match (row, column) {
                (Some(row), _) => self.delete_rows(s, *row, *count),
                (None, Some(column)) => self.delete_where(s, column, *rule, value.as_deref()),
                (None, None) => Err(ComError::Failed("нет строк".to_owned())),
            },
            Op::CopySheet { name } => self.copy_sheet(s, name.as_deref()),
            Op::SplitSheets { by } => self.split_sheets(s, by),
            Op::Summary {
                by,
                period,
                across,
                columns,
                func,
                name,
                sort,
                desc,
                times,
                chart,
                chart_columns,
            } => self.summary(
                s,
                &Wish {
                    by,
                    period: *period,
                    across: across.as_deref(),
                    columns,
                    func: *func,
                    name: name.as_deref(),
                    sort: sort.as_deref().map(|name| (name, *desc)),
                    times: times.as_deref(),
                    chart: *chart,
                    chart_columns,
                },
            ),
            Op::Clean { column, to } => self.clean(s, column, *to),
            Op::RemoveDuplicates { columns } => self.remove_duplicates(s, columns),
            Op::NewSheet { name } => self.new_sheet(s, name),
            Op::HideColumn { column, show } => self.hide_column(s, column, *show),
            Op::Gridlines { show } => self.gridlines(s, *show),
            Op::Title { text, column } => self.title(s, text, column.as_deref()),
            Op::Page {
                fit,
                width,
                landscape,
                repeat_header,
            } => {
                let size = (*fit || *width).then_some(*width);
                self.page(s, size, *landscape, *repeat_header)
            }
            Op::Borders { range, style } => self.borders(s, range.as_deref(), *style),
            Op::RenameSheet { name } => self.rename(s, name),
            Op::CannotSee {} => Err(ComError::Failed("не вижу открытую таблицу".to_owned())),
            Op::InsertRows { row, count } => {
                let span = format!("{row}:{}", row + count - 1);
                self.insert(s, "Rows", span)
            }
            Op::InsertColumns { column, count } => {
                let (first, _) = cell_ref(&format!("{column}1"))
                    .ok_or_else(|| ComError::Failed("адрес".to_owned()))?;
                let letters = |c: u32| address(c, 1).trim_end_matches('1').to_owned();
                let span = format!("{}:{}", letters(first), letters(first + count - 1));
                self.insert(s, "Columns", span)
            }
            Op::Range {
                at,
                values,
                bold,
                fill,
                color,
                ..
            } => {
                let (column, row) =
                    cell_ref(at).ok_or_else(|| ComError::Failed("адрес".to_owned()))?;
                for (r, line) in (row..).zip(values) {
                    for (c, value) in (column..).zip(line) {
                        let cell = self.range(s, &address(c, r))?;
                        match value {
                            Cell::Blank => {}
                            Cell::Number(n) => s.put(&cell, "Value2", Val::Num(*n))?,
                            Cell::Text(t) if t.starts_with('=') => {
                                put_formula(s, &cell, t)?;
                            }
                            Cell::Text(t) => s.put(&cell, "Value2", Val::Str(literal(t)))?,
                        }
                        if *bold {
                            s.set(&cell, &["Font"], "Bold", Val::Bool(true))?;
                        }
                        if let Some(color) = readable(color.as_deref(), fill.as_deref()) {
                            s.set(&cell, &["Font"], "Color", Val::Int(color))?;
                        }
                        if let Some(fill) = fill {
                            s.set(&cell, &["Interior"], "Color", Val::Int(rgb(fill)))?;
                        }
                    }
                }
                Ok(())
            }
            Op::NumberFormat { range, format } => {
                let range = self.range(s, range)?;
                s.put(&range, "NumberFormat", Val::Str(format.clone()))
            }
            Op::Fill { range, formula, .. } => {
                let range = self.range(s, range)?;
                put_formula(s, &range, formula)
            }
            Op::CellStyle {
                range,
                bold,
                fill,
                color,
                number_format,
                align,
            } => {
                let range = self.range(s, range)?;
                if let Some(align) = align {
                    let side = match align {
                        crate::ops::Align::Center => -4108,
                        crate::ops::Align::Right => -4152,
                        _ => -4131,
                    };
                    s.put(&range, "HorizontalAlignment", Val::Int(side))?;
                }
                if *bold {
                    s.set(&range, &["Font"], "Bold", Val::Bool(true))?;
                }
                if let Some(color) = readable(color.as_deref(), fill.as_deref()) {
                    s.set(&range, &["Font"], "Color", Val::Int(color))?;
                }
                if let Some(fill) = fill {
                    s.set(&range, &["Interior"], "Color", Val::Int(rgb(fill)))?;
                }
                if let Some(format) = number_format {
                    s.put(&range, "NumberFormat", Val::Str(format.clone()))?;
                }
                Ok(())
            }
            Op::ListObject { range, style } => {
                let range = self.range(s, range)?;
                let name = self.list_object(s, range, *style)?;
                if self.table.is_some() {
                    self.added.lists.push(name);
                }
                Ok(())
            }
            Op::Chart(spec) => {
                let source = spec
                    .range
                    .as_deref()
                    .ok_or_else(|| ComError::Failed("нет диапазона".to_owned()))?;
                let source = self.with_numbers(s, source)?;
                let shape = place_chart(s, &self.sheet, spec)?;
                // Имя запоминается до наполнения: сорвётся на полпути, а диаграмма уже лежит.
                if self.table.is_some() {
                    self.added.charts.push(s.text(&shape, "Name")?);
                }
                fill_chart(s, &shape, source, spec)
            }
            Op::Conditional {
                range,
                rule,
                value,
                color,
                bold,
                formula,
            } => {
                let look = (color.as_deref(), *bold);
                let at = range;
                let range = self.range(s, range)?;
                let conditions = s.obj(&range, "FormatConditions", &[])?;
                // Не прочлось — не наше дело снимать: возврат обойдётся одним переносом ячеек.
                if self.table.is_some() && !self.added.own_rules {
                    let all = s
                        .obj(&self.sheet, "Cells", &[])
                        .and_then(|cells| s.obj(&cells, "FormatConditions", &[]))
                        .and_then(|rules| s.number(&rules, "Count"));
                    self.added.own_rules = all.is_ok_and(|n| n < 0.5);
                }
                match rule {
                    Rule::DataBar => s.call(&conditions, "AddDatabar", &[]).map(|_| ()),
                    Rule::ColorScale => s
                        .call(&conditions, "AddColorScale", &[Val::Int(3)])
                        .map(|_| ()),
                    Rule::Top => {
                        let top = s.obj(&conditions, "AddTop10", &[])?;
                        #[allow(clippy::cast_possible_truncation)]
                        let rank = value.map_or(3, |v| v as i32);
                        // xlTop10Top = 1.
                        s.put(&top, "TopBottom", Val::Int(1))?;
                        s.put(&top, "Rank", Val::Int(rank))?;
                        paint(s, &top, look)
                    }
                    Rule::Duplicates => {
                        let same = s.obj(&conditions, "AddUniqueValues", &[])?;
                        // xlDuplicate = 1.
                        s.put(&same, "DupeUnique", Val::Int(1))?;
                        paint(s, &same, look)
                    }
                    Rule::Formula => {
                        let formula = formula
                            .as_deref()
                            .ok_or_else(|| ComError::Failed("нет условия".to_owned()))?;
                        let local = self.localized(s, formula)?;
                        // Относительные ссылки условия Excel считает от выделенной ячейки.
                        let first = at.split(':').next().unwrap_or(at);
                        s.call(&self.range(s, first)?, "Select", &[])?;
                        // xlExpression = 2.
                        let one = s.obj(
                            &conditions,
                            "Add",
                            &[Val::Int(2), Val::Missing, Val::Str(local)],
                        )?;
                        paint(s, &one, look)
                    }
                    Rule::Greater | Rule::Less | Rule::AtLeast | Rule::AtMost => {
                        // xlCellValue = 1; xlGreater = 5, xlLess = 6, xlGreaterEqual = 7,
                        // xlLessEqual = 8.
                        let operator = match rule {
                            Rule::Greater => 5,
                            Rule::Less => 6,
                            Rule::AtLeast => 7,
                            _ => 8,
                        };
                        let one = s.obj(
                            &conditions,
                            "Add",
                            &[
                                Val::Int(1),
                                Val::Int(operator),
                                Val::Str(self.number_text(s, value.unwrap_or(0.0))?),
                            ],
                        )?;
                        paint(s, &one, look)
                    }
                }
            }
            Op::Freeze { rows, cols } => {
                let window = self.own_window(s)?;
                s.put(&window, "FreezePanes", Val::Bool(false))?;
                let number = |n: u32| Val::Int(i32::try_from(n).unwrap_or(0));
                s.put(&window, "SplitRow", number(*rows))?;
                s.put(&window, "SplitColumn", number(*cols))?;
                s.put(&window, "FreezePanes", Val::Bool(true))
            }
            Op::Validate { range, list, rule } => self.validate(s, range, list, *rule),
            Op::Autofit { range } => {
                let target = match range {
                    Some(r) => self.range(s, r)?,
                    None => s.obj(&self.sheet, "UsedRange", &[])?,
                };
                let columns = s.obj(&target, "Columns", &[])?;
                s.call(&columns, "AutoFit", &[]).map(|_| ())
            }
            Op::Sort { .. }
            | Op::AddColumn { .. }
            | Op::Total { .. }
            | Op::FormatColumn { .. }
            | Op::StyleTable { .. } => self.apply_to_table(s, op),
            _ => Err(ComError::Failed("не для Excel".to_owned())),
        }
    }
}
