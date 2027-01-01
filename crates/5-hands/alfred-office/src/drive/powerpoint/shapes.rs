//! Фигуры и таблицы нового слайда.

use super::super::{Com, Res, Session, Val, rgb};
use super::{DARK_ROWS, Deck, HEADER, LIGHT_ROWS, TRUE};
use crate::contrast;
use crate::ops::{Rect, Shape, ShapeKind, Table, TableStyle, Text};

const fn autoshape(kind: ShapeKind) -> i32 {
    match kind {
        ShapeKind::Rect | ShapeKind::Line => 1,
        ShapeKind::Rounded => 5,
        ShapeKind::Ellipse => 9,
        ShapeKind::Arrow => 33,
        ShapeKind::Chevron => 52,
        ShapeKind::Triangle => 7,
        ShapeKind::Diamond => 4,
        ShapeKind::Hexagon => 10,
        ShapeKind::Pentagon => 51,
        ShapeKind::Donut => 18,
        ShapeKind::Star => 92,
        ShapeKind::Heart => 21,
        ShapeKind::Lightning => 22,
    }
}

impl<O: Clone> Deck<O> {
    pub(super) fn shape<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, spec: &Shape) -> Res<()> {
        let at = Rect {
            x: spec.x,
            y: spec.y,
            w: spec.w,
            h: spec.h,
        };
        let shapes = self.shapes(s)?;
        let shape = if spec.kind == ShapeKind::Line {
            let [x, y, ..] = self.place(at);
            let end_x = Val::Num((at.x + at.w) * self.scale.0);
            let end_y = Val::Num((at.y + at.h) * self.scale.1);
            let shape = s.obj(&shapes, "AddLine", &[x, y, end_x, end_y])?;
            let line = s.obj(&shape, "Line", &[])?;
            if let Some(color) = spec.line.as_ref().map(|l| &l.color).or(spec.fill.as_ref()) {
                s.set(&line, &["ForeColor"], "RGB", Val::Int(rgb(color)))?;
            }
            if let Some(weight) = spec.line.as_ref().and_then(|l| l.weight) {
                s.put(&line, "Weight", Val::Num(weight))?;
            }
            shape
        } else {
            let [x, y, w, h] = self.place(at);
            let kind = Val::Int(autoshape(spec.kind));
            let shape = s.obj(&shapes, "AddShape", &[kind, x, y, w, h])?;
            let fill = s.obj(&shape, "Fill", &[])?;
            match &spec.fill {
                Some(color) => {
                    s.call(&fill, "Solid", &[])?;
                    s.set(&fill, &["ForeColor"], "RGB", Val::Int(rgb(color)))?;
                }
                None => s.put(&fill, "Visible", Val::Int(0))?,
            }
            let line = s.obj(&shape, "Line", &[])?;
            match &spec.line {
                Some(stroke) => {
                    s.set(&line, &["ForeColor"], "RGB", Val::Int(rgb(&stroke.color)))?;
                    if let Some(weight) = stroke.weight {
                        s.put(&line, "Weight", Val::Num(weight))?;
                    }
                }
                None => s.put(&line, "Visible", Val::Int(0))?,
            }
            s.set(
                &shape,
                &["Shadow"],
                "Visible",
                Val::Int(if spec.shadow { TRUE } else { 0 }),
            )?;
            if let Some(radius) = spec.radius
                && spec.kind == ShapeKind::Rounded
            {
                let adjustments = s.obj(&shape, "Adjustments", &[])?;
                s.put_at(&adjustments, "Item", &[Val::Int(1)], Val::Num(radius))?;
            }
            if let Some(text) = &spec.text {
                let look = Text {
                    font: spec.font.as_deref(),
                    size: spec.size,
                    bold: spec.bold,
                    color: spec.color.as_deref(),
                    align: spec.align,
                };
                Self::write(s, &shape, text, &look)?;
                let back = spec
                    .fill
                    .as_deref()
                    .map(|c| vec![contrast::parse(c)])
                    .or_else(|| self.under(at));
                let height = at.h * self.scale.1;
                self.keep(&shape, text, back, Some(height));
            }
            if let (Some(color), None, Some(page)) =
                (&spec.fill, self.foreign, self.pages.get_mut(self.at_page))
            {
                page.filled.push((at, contrast::parse(color)));
            }
            shape
        };
        self.remember(spec.id.as_ref(), shape, at);
        Ok(())
    }

    pub(super) fn table<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, spec: &Table) -> Res<()> {
        let at = Rect {
            x: spec.x.unwrap_or(40.0),
            y: spec.y.unwrap_or(120.0),
            w: spec.w.unwrap_or(880.0),
            h: spec.h.unwrap_or(300.0),
        };
        let rows = i32::try_from(spec.data.len()).unwrap_or(1);
        let cols = i32::try_from(spec.data.first().map_or(1, Vec::len)).unwrap_or(1);
        let [x, y, w, h] = self.place(at);
        let shapes = self.shapes(s)?;
        let shape = s.obj(
            &shapes,
            "AddTable",
            &[Val::Int(rows), Val::Int(cols), x, y, w, h],
        )?;
        let table = s.obj(&shape, "Table", &[])?;
        // Встроенные стили задаются GUID; не принялся — остаётся стиль темы.
        let style = match spec.style {
            TableStyle::Light => "{69012ECD-51FC-41F1-AA8D-1B2483CD663E}",
            TableStyle::Medium => "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}",
            TableStyle::Dark => "{5202B0CA-FC54-4496-8BCA-5EF66A818D29}",
        };
        let _ = s.call(&table, "ApplyStyle", &[Val::Str(style.to_owned())]);
        // Цвета задаём сами: у стиля они зависят от темы и бывают нечитаемыми.
        let dark = spec.style == TableStyle::Dark
            || self
                .pages
                .get(self.at_page)
                .and_then(|p| p.back.as_deref())
                .is_some_and(contrast::is_dark);
        let rows_of = if dark { DARK_ROWS } else { LIGHT_ROWS };
        let header = spec.header_fill.as_deref().map_or(HEADER, contrast::parse);
        let mut first_failure = None;
        for (r, row) in (1..).zip(&spec.data) {
            let back = if r == 1 {
                header
            } else {
                rows_of[usize::from(r % 2 == 1)]
            };
            for (c, text) in (1..).zip(row) {
                // Одна неудачная ячейка не оставляет пустой всю таблицу.
                if let Err(e) = self.cell(s, &table, (r, c), text, back, spec.size) {
                    first_failure.get_or_insert(e);
                }
            }
        }
        if self.foreign.is_none() {
            self.tables.push((shape.clone(), self.written.len()));
        }
        if let Some(e) = first_failure {
            return Err(e);
        }
        self.remember(spec.id.as_ref(), shape, at);
        Ok(())
    }

    fn cell<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        table: &O,
        (row, column): (i32, i32),
        text: &str,
        back: u32,
        size: Option<f64>,
    ) -> Res<()> {
        let cell = s.obj(table, "Cell", &[Val::Int(row), Val::Int(column)])?;
        let inside = s.obj(&cell, "Shape", &[])?;
        let ink = format!("#{:06X}", contrast::ink(&[back]));
        let look = Text {
            size,
            bold: (row == 1).then_some(true),
            color: Some(&ink),
            ..Text::default()
        };
        // Сначала текст: оформление не должно его отменять.
        Self::write(s, &inside, text, &look)?;
        // Высота строки растёт сама: по ячейке размер не подгоняем.
        self.keep(&inside, text, Some(vec![back]), Some(f64::MAX));
        let fill = s.obj(&inside, "Fill", &[])?;
        let _ = s.call(&fill, "Solid", &[]);
        let color = contrast::swap(back).cast_signed();
        s.set(&fill, &["ForeColor"], "RGB", Val::Int(color))
    }
}
