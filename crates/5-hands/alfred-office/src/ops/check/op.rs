//! Правила каждой операции словаря.

use super::super::{App, Cell, FilterRule, MAX_SLIDES, Op, Rule};
use super::{
    Check, State, cell_ref, ensure, font, header, hex, number_format, opt_hex, opt_within,
    para_look, place, range_ref, safe_across_sheets, safe_formula, sheet_name, slide_number, span,
    within,
};

/// Отказ в формуле: мозгу для второй попытки.
const UNSAFE: &str = "formula not allowed: up to 500 characters, English function names, no INDIRECT, HYPERLINK, \
UNIQUE, FILTER, no named ranges, another sheet only as SRC!A1 or 'Name'!A1";

/// Что можно после `new_sheet`.
const OWN_ONLY: &str = "after new_sheet only range, fill, cell_style, number_format, list_object, conditional, freeze, \
autofit, validate, borders and chart (all go to the new sheet), summary, split_sheets, copy_sheet or another new_sheet; \
put ops on the owner's sheet before new_sheet";

impl<'a> State<'a> {
    // Один разбор по словарю: правила каждой операции рядом.
    pub(super) fn op(&mut self, app: App, op: &'a Op) -> Check {
        use App::{Excel, PowerPoint, Word};
        let only = |wanted: App| ensure(app == wanted, "op is not for this program");
        // Итоговые листы делаются с таблицы хозяина и с нового листа тоже.
        let anywhere = matches!(
            op,
            Op::NewSheet { .. }
                | Op::Summary { .. }
                | Op::SplitSheets { .. }
                | Op::CopySheet { .. }
        );
        ensure(!self.fresh || op.fits_own_sheet() || anywhere, OWN_ONLY)?;
        match op {
            Op::AddSlide {
                title, subtitle, ..
            } => {
                only(PowerPoint)?;
                self.slides += 1;
                ensure(self.slides <= MAX_SLIDES, "too many slides")?;
                self.ids.clear();
                self.opt_text(title.as_ref())?;
                self.opt_text(subtitle.as_ref())
            }
            Op::Shape(s) => {
                only(PowerPoint)?;
                self.slide()?;
                place(s.x, s.y, s.w, s.h)?;
                opt_hex(s.fill.as_ref())?;
                opt_hex(s.color.as_ref())?;
                if let Some(line) = &s.line {
                    hex(&line.color)?;
                    opt_within(line.weight, 0.0, 50.0)?;
                }
                opt_within(s.radius, 0.0, 0.5)?;
                opt_within(s.size, 6.0, 200.0)?;
                font(s.font.as_ref())?;
                self.opt_text(s.text.as_ref())?;
                self.new_id(s.id.as_ref())
            }
            Op::SlideDone {} => only(PowerPoint).and_then(|()| self.slide()),
            Op::Edit(e) => {
                only(PowerPoint)?;
                slide_number(e.slide)?;
                ensure(e.row.is_some() == e.column.is_some(), "give row and column")?;
                let place = [e.size, e.x, e.y, e.w, e.h];
                ensure(
                    [&e.text, &e.color, &e.fill].iter().any(|s| s.is_some())
                        || place.iter().any(Option::is_some)
                        || e.bold.is_some()
                        || e.align.is_some(),
                    "edit changes nothing: give text, size, bold, color, fill, align or x, y, w, h",
                )?;
                opt_hex(e.color.as_ref())?;
                opt_hex(e.fill.as_ref())?;
                opt_within(e.size, 6.0, 200.0)?;
                opt_within(e.x, -100.0, 1100.0)?;
                opt_within(e.y, -100.0, 700.0)?;
                opt_within(e.w, 1.0, 1200.0)?;
                opt_within(e.h, 1.0, 800.0)?;
                self.opt_text(e.text.as_ref())
            }
            Op::OnSlide { slide } => {
                only(PowerPoint)?;
                slide_number(*slide)?;
                self.on = true;
                self.ids.clear();
                Ok(())
            }
            Op::AfterSlide { slide } => {
                only(PowerPoint)?;
                ensure(usize::from(*slide) <= 500, "bad slide number")
            }
            Op::MoveSlide { slide, to } => {
                only(PowerPoint)?;
                slide_number(*slide)?;
                slide_number(*to)
            }
            Op::DeleteSlide { slide }
            | Op::DeleteShape { slide, .. }
            | Op::ReplaceSlide { slide } => {
                only(PowerPoint)?;
                slide_number(*slide)
            }
            Op::CopySlide { slide } => {
                only(PowerPoint)?;
                slide_number(*slide)?;
                self.slides += 1;
                ensure(self.slides <= MAX_SLIDES, "too many slides")
            }
            Op::Textbox(t) => {
                only(PowerPoint)?;
                self.slide()?;
                place(t.x, t.y, t.w, t.h)?;
                opt_hex(t.color.as_ref())?;
                opt_within(t.size, 6.0, 200.0)?;
                font(t.font.as_ref())?;
                self.text(&t.text)?;
                self.new_id(t.id.as_ref())
            }
            Op::SetBackground {
                slide,
                color,
                gradient,
            } => {
                only(PowerPoint)?;
                if let Some(slide) = slide {
                    slide_number(*slide)?;
                    self.on = true;
                    self.ids.clear();
                }
                self.slide()?;
                ensure(
                    color.is_some() != gradient.is_some(),
                    "give color or gradient",
                )?;
                opt_hex(color.as_ref())?;
                gradient.as_ref().map_or(Ok(()), |g| {
                    hex(&g.from)?;
                    hex(&g.to)?;
                    within(g.angle, 0.0, 359.0)
                })
            }
            Op::Group { ids } => {
                only(PowerPoint)?;
                self.known(ids, 2)?;
                // После группы отдельные фигуры больше не трогаем.
                for i in ids {
                    self.ids.remove(i.as_str());
                }
                Ok(())
            }
            Op::Align { ids, .. } => {
                only(PowerPoint)?;
                self.known(ids, 2)
            }
            Op::Distribute { ids, .. } => {
                only(PowerPoint)?;
                self.known(ids, 3)
            }
            Op::Animation { id, .. } => {
                only(PowerPoint)?;
                ensure(self.ids.contains(id.as_str()), "unknown id")
            }
            Op::Theme {
                colors,
                heading_font,
                body_font,
            } => {
                only(PowerPoint)?;
                ensure(colors.len() <= 6, "at most 6 accent colors")?;
                colors.iter().try_for_each(|c| hex(c))?;
                font(heading_font.as_ref())?;
                font(body_font.as_ref())
            }
            Op::Table(t) => {
                ensure(app != Excel, "use range and list_object in Excel")?;
                let cols = t.data.first().map_or(0, Vec::len);
                ensure(
                    t.data.iter().all(|r| r.len() == cols),
                    "rows differ in length",
                )?;
                self.grid(t.data.len(), cols)?;
                t.data.iter().flatten().try_for_each(|c| self.text(c))?;
                opt_hex(t.header_fill.as_ref())?;
                opt_within(t.size, 6.0, 72.0)?;
                if app == Word {
                    return ensure(cols <= 12, "at most 12 columns");
                }
                self.slide()?;
                ensure(t.data.len() <= 30 && cols <= 12, "slide table too big")?;
                let (Some(x), Some(y), Some(w), Some(h)) = (t.x, t.y, t.w, t.h) else {
                    return Err("table needs x y w h");
                };
                place(x, y, w, h)?;
                self.new_id(t.id.as_ref())
            }
            Op::Chart(c) => self.chart(app, c),
            Op::Heading { level, text } => {
                only(Word)?;
                ensure((1..=3).contains(level), "heading level 1-3")?;
                self.text(text)
            }
            Op::Paragraph {
                text, size, color, ..
            } => {
                only(Word)?;
                opt_within(*size, 6.0, 72.0)?;
                opt_hex(color.as_ref())?;
                self.text(text)
            }
            Op::Bullets { items, .. } => {
                only(Word)?;
                ensure((1..=100).contains(&items.len()), "1-100 items")?;
                items.iter().try_for_each(|t| self.text(t))
            }
            Op::Styles {
                font: name,
                size,
                heading_color,
            } => {
                only(Word)?;
                font(name.as_ref())?;
                opt_within(*size, 6.0, 72.0)?;
                opt_hex(heading_color.as_ref())
            }
            Op::PageSetup { margin_cm, .. } => {
                only(Word)?;
                opt_within(*margin_cm, 0.5, 6.0)
            }
            Op::Toc {} | Op::PageBreak {} | Op::PageNumbers {} => only(Word),
            Op::EditParagraph(e) => {
                only(Word)?;
                span(e.n, e.to)?;
                ensure(
                    e.text.is_some() || e.look.is_some(),
                    "edit_paragraph needs text or look",
                )?;
                ensure(
                    e.text.is_none() || e.to.is_none_or(|to| to == e.n),
                    "text changes one paragraph: use one edit_paragraph for each",
                )?;
                ensure(
                    e.part.as_ref().is_none_or(|p| !p.trim().is_empty())
                        && !(e.part.is_some() && e.look.is_none()),
                    "part needs look",
                )?;
                e.look.as_ref().map_or(Ok(()), para_look)?;
                self.opt_text(e.text.as_ref())
            }
            Op::InsertParagraphs(i) => {
                only(Word)?;
                ensure(
                    (1..=200).contains(&i.texts.len()),
                    "insert_paragraphs needs 1 to 200 texts",
                )?;
                i.look.as_ref().map_or(Ok(()), para_look)?;
                i.texts.iter().try_for_each(|t| self.text(t))
            }
            Op::DeleteParagraphs { n, to } => only(Word).and_then(|()| span(*n, *to)),
            Op::MoveParagraphs { n, to, after } => {
                only(Word)?;
                span(*n, *to)?;
                ensure(
                    !(*n..=to.unwrap_or(*n)).contains(after),
                    "after must be outside the moved paragraphs",
                )
            }
            Op::ReplaceText { find, with } => {
                only(Word)?;
                ensure(
                    !find.trim().is_empty() && find.chars().count() <= 200 && find != with,
                    "bad find",
                )?;
                self.text(with)
            }
            Op::Change { range, formula } => {
                only(Excel)?;
                self.area(range)?;
                ensure(safe_formula(formula), "change: unsafe or unknown formula")?;
                self.text(formula)
            }
            Op::Filter {
                column,
                value,
                rule,
            } => {
                only(Excel)?;
                ensure(
                    column.is_some() == (value.is_some() || *rule == FilterRule::Empty),
                    "filter: give column and value, or neither to clear",
                )?;
                column.as_deref().map_or(Ok(()), header)?;
                self.opt_text(value.as_ref())
            }
            Op::MoveColumn { column, before } => {
                only(Excel)?;
                header(column)?;
                before.as_deref().map_or(Ok(()), header)
            }
            Op::DeleteColumns { column } => only(Excel).and_then(|()| header(column)),
            Op::DeleteRows {
                row,
                count,
                column,
                rule,
                value,
            } => {
                only(Excel)?;
                match (row, column) {
                    (Some(row), None) => ensure(
                        (2..=10_000).contains(row) && (1..=500).contains(count),
                        "delete_rows: row from 2 and count 1-500",
                    ),
                    (None, Some(column)) => {
                        header(column)?;
                        ensure(
                            value.is_some() != (*rule == FilterRule::Empty),
                            "delete_rows: a condition needs a value, except rule empty",
                        )?;
                        self.opt_text(value.as_ref())
                    }
                    _ => Err("delete_rows: give row or column, not both"),
                }
            }
            Op::Gridlines { .. } | Op::CopySheet { name: None } => only(Excel),
            Op::Title { text, column } => {
                only(Excel)?;
                column.as_deref().map_or(Ok(()), header)?;
                header(text)
            }
            Op::Page {
                fit,
                width,
                landscape,
                repeat_header,
            } => {
                only(Excel)?;
                ensure(
                    *fit || *width || *repeat_header || landscape.is_some(),
                    "page: give fit, landscape or repeat_header",
                )
            }
            Op::Borders { range, .. } => {
                only(Excel)?;
                range.as_deref().map_or(Ok(()), |range| self.area(range))
            }
            Op::NewSheet { name } => {
                only(Excel)?;
                self.fresh = true;
                self.sheets += 1;
                ensure(self.sheets <= 10, "too many new sheets")?;
                sheet_name(name)
            }
            Op::Clean { column, .. } => only(Excel).and_then(|()| header(column)),
            Op::RemoveDuplicates { columns } => {
                only(Excel)?;
                ensure(columns.len() <= 30, "too many columns")?;
                columns.iter().try_for_each(|c| header(c))
            }
            Op::SplitSheets { by } => only(Excel).and_then(|()| header(by)),
            Op::HideColumn { column, .. } => only(Excel).and_then(|()| header(column)),
            Op::Summary { .. } => only(Excel).and_then(|()| summary(op)),
            Op::CopySheet { name: Some(name) } | Op::RenameSheet { name } => {
                only(Excel)?;
                sheet_name(name)
            }
            Op::InsertRows { row, count } => {
                only(Excel)?;
                ensure(
                    (1..=100_000).contains(row) && (1..=50).contains(count),
                    "insert_rows: row and count 1-50",
                )
            }
            Op::InsertColumns { column, count } => {
                only(Excel)?;
                ensure(
                    cell_ref(&format!("{column}1")).is_some() && (1..=20).contains(count),
                    "insert_columns: column letter and count 1-20",
                )
            }
            Op::Range {
                at,
                values,
                fill,
                color,
                ..
            } => {
                only(Excel)?;
                ensure(cell_ref(at).is_some(), "bad cell address")?;
                let cols = values.iter().map(Vec::len).max().unwrap_or(0);
                self.grid(values.len(), cols)?;
                ensure(
                    values.iter().flatten().any(|c| *c != Cell::Blank),
                    "range has only nulls",
                )?;
                opt_hex(fill.as_ref())?;
                opt_hex(color.as_ref())?;
                values.iter().flatten().try_for_each(|c| match c {
                    Cell::Blank => Ok(()),
                    Cell::Number(n) => within(*n, -1e15, 1e15),
                    Cell::Text(t) => {
                        ensure(!t.starts_with('=') || safe_across_sheets(t), UNSAFE)?;
                        self.text(t)
                    }
                })
            }
            Op::NumberFormat { range, format } => {
                only(Excel)?;
                range_ref(range)?;
                number_format(format)
            }
            Op::Fill { range, formula, .. } => {
                only(Excel)?;
                self.area(range)?;
                ensure(safe_across_sheets(formula), UNSAFE)?;
                self.text(formula)
            }
            Op::CellStyle {
                range,
                fill,
                color,
                number_format: format,
                align,
                ..
            } => {
                only(Excel)?;
                self.area(range)?;
                ensure(
                    align.is_none_or(|a| {
                        use super::super::Align::{Center, Left, Right};
                        matches!(a, Left | Center | Right)
                    }),
                    "cell_style align: left, center or right",
                )?;
                opt_hex(fill.as_ref())?;
                opt_hex(color.as_ref())?;
                format.as_deref().map_or(Ok(()), number_format)
            }
            Op::ListObject { range, .. } => {
                only(Excel)?;
                range_ref(range)
            }
            Op::Conditional {
                range,
                rule,
                value,
                color,
                formula,
                ..
            } => {
                only(Excel)?;
                range_ref(range)?;
                opt_hex(color.as_ref())?;
                ensure(
                    (*rule == Rule::Formula) == formula.is_some()
                        && formula.as_deref().is_none_or(safe_formula),
                    "rule formula needs a safe formula for the first cell of the range",
                )?;
                opt_within(*value, -1e15, 1e15)?;
                ensure(
                    !matches!(
                        rule,
                        Rule::Greater | Rule::Less | Rule::AtLeast | Rule::AtMost
                    ) || value.is_some(),
                    "greater/less need a value",
                )
            }
            Op::Freeze { rows, cols } => {
                only(Excel)?;
                ensure(*rows <= 20 && *cols <= 10, "freeze out of range")
            }
            Op::Validate { range, list, .. } => {
                only(Excel)?;
                ensure(
                    list.len() <= 30
                        && list.iter().all(|v| {
                            !v.trim().is_empty()
                                && v.chars().count() <= 40
                                && !v.starts_with('=')
                                && !v.contains([',', ';'])
                        }),
                    "list: up to 30 short plain values",
                )?;
                // Длиннее Excel принимает, но сохранённая книга открывается повреждённой.
                ensure(
                    list.iter().map(|v| v.chars().count() + 1).sum::<usize>() <= 256,
                    "list: all values together up to 255 characters",
                )?;
                range_ref(range)
            }
            Op::Autofit { range } => {
                only(Excel)?;
                range.as_deref().map_or(Ok(()), range_ref)
            }
            Op::Sort { by: column, .. } | Op::Total { column, .. } => {
                only(Excel)?;
                header(column)
            }
            Op::AddColumn { header: name } => {
                only(Excel)?;
                header(name)
            }
            Op::FormatColumn { column, format } => {
                only(Excel)?;
                header(column)?;
                number_format(format)
            }
            Op::StyleTable { .. } | Op::OnSheet {} | Op::CannotSee {} | Op::Cannot {} => {
                only(Excel)
            }
        }
    }
}

/// Правила сводки.
fn summary(op: &Op) -> Check {
    use super::super::Func::{Average, Count, Sum};
    let Op::Summary {
        by,
        period: _,
        across,
        columns,
        func,
        name,
        sort,
        desc: _,
        times,
        chart,
        chart_columns,
    } = op
    else {
        return Ok(());
    };
    header(by)?;
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    if let Some(across) = across {
        header(across)?;
        ensure(!same(across, by), "summary: by and across must differ")?;
        ensure(
            chart.is_none() && sort.is_none() && columns.len() <= 1,
            "summary with across: one column at most, no chart and no sort",
        )?;
    }
    times.as_deref().map_or(Ok(()), header)?;
    ensure(
        times.is_none() || (*func == Sum && !columns.is_empty()),
        "summary: times needs columns and func sum",
    )?;
    columns.iter().try_for_each(|c| header(c))?;
    ensure(
        columns.len() <= 20 && matches!(func, Sum | Average | Count),
        "summary: up to 20 columns, func sum, average or count",
    )?;
    let listed = |name: &String| columns.iter().any(|c| same(c, name));
    ensure(
        sort.as_ref()
            .is_none_or(|name| same(name, by) || listed(name)),
        "summary: sort must be by or one of columns",
    )?;
    ensure(
        chart_columns.is_empty()
            || (chart.is_some() && chart_columns.len() <= 5 && chart_columns.iter().all(listed)),
        "summary: chart_columns are up to 5 of columns and need chart",
    )?;
    name.as_deref().map_or(Ok(()), sheet_name)
}
