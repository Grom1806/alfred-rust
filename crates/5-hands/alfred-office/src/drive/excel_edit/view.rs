//! Копия листа, его вид, печать и имя.

use super::super::excel::Sheet;
use super::super::excel_backup::{self, Step};
use super::super::excel_shape::blocks;
use super::super::sheet_map::read_cells;
use super::super::{Com, ComError, Res, Session, Val};
use super::refuse;
use crate::drive::excel_backup::Kept;
use crate::ops::{Border, address};

impl<O: Clone> Sheet<O> {
    /// Копия листа сразу за ним; впереди остаётся прежний лист.
    pub(in crate::drive) fn copy_sheet<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        name: Option<&str>,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let copied = self.copied(s, name).map(|_| ());
        let back = s.call(&self.sheet, "Activate", &[]).map(|_| ());
        copied.and(back)
    }

    /// Копия листа, записанная за заданием; она осталась впереди.
    pub(in crate::drive) fn copied<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        name: Option<&str>,
    ) -> Res<O> {
        s.call(
            &self.sheet,
            "Copy",
            &[Val::Missing, Val::Obj(self.sheet.clone())],
        )?;
        let copy = s.obj(&self.app, "ActiveSheet", &[])?;
        if s.text(&copy, "Name")? == s.text(&self.sheet, "Name")? {
            return Err(refuse("копия листа не появилась"));
        }
        self.note_copy(s, &copy, name)?;
        Ok(copy)
    }

    /// Записать копию за заданием сразу: что бы ни сорвалось дальше, возврат о ней знает.
    fn note_copy<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        copy: &O,
        name: Option<&str>,
    ) -> Res<()> {
        let first = s.text(copy, "Name")?;
        self.added.copies.push((first, 0));
        let renamed = name.map_or(Ok(()), |name| {
            s.put(copy, "Name", Val::Str(name.to_owned()))
        });
        let kept = s.text(copy, "Name")?;
        let mark = excel_backup::mark(s, copy)?;
        if let Some(last) = self.added.copies.last_mut() {
            *last = (kept, mark);
        }
        renamed
    }

    pub(in crate::drive) fn gridlines<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        show: bool,
    ) -> Res<()> {
        let window = s.obj(&self.app, "ActiveWindow", &[])?;
        if self.added.gridlines.is_none() {
            self.added.gridlines = Some(matches!(
                s.call(&window, "DisplayGridlines", &[])?,
                Val::Bool(true)
            ));
        }
        s.put(&window, "DisplayGridlines", Val::Bool(show))
    }

    /// Строка с названием над таблицей: по центру всей ширины без слияния, чтобы отбор и
    /// сортировка не ломались.
    pub(in crate::drive) fn title<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        text: &str,
        column: Option<&str>,
    ) -> Res<()> {
        let table = match column {
            Some(column) => self.located(s, column)?.0,
            None => self.read_table(s, std::iter::empty())?,
        };
        // Новая строка идёт через весь лист: соседнюю таблицу она не должна разрезать.
        let area = excel_backup::area(s, &self.sheet)?;
        let row = usize::try_from(table.top.saturating_sub(area.top)).unwrap_or(0);
        let splits = blocks(&read_cells(s, &self.sheet, area)?)
            .iter()
            .any(|b| b.head < row && row <= b.end);
        if splits {
            return Err(refuse(
                "не ставлю название: новая строка разрезала бы соседнюю таблицу",
            ));
        }
        let span = format!("{0}:{0}", table.top);
        let lines = s.obj(&self.sheet, "Rows", &[Val::Str(span.clone())])?;
        s.call(&lines, "Insert", &[])?;
        self.added.steps.push(Step::Inserted("Rows", span));
        let first = address(table.left, table.top);
        let last = address(table.left + table.width() - 1, table.top);
        // Название, похожее на формулу, остаётся словами.
        let written = if text.starts_with(['=', '+', '-', '@']) {
            format!("'{text}")
        } else {
            text.to_owned()
        };
        s.put(&self.range(s, &first)?, "Value2", Val::Str(written))?;
        let row = self.range(s, &format!("{first}:{last}"))?;
        // xlCenterAcrossSelection = 7.
        s.put(&row, "HorizontalAlignment", Val::Int(7))?;
        s.set(&row, &["Font"], "Bold", Val::Bool(true))?;
        s.set(&row, &["Font"], "Size", Val::Int(14))?;
        self.reread(s);
        Ok(())
    }

    /// Настройки печати листа; прежние значения запоминаются для возврата. `size` — вписать в
    /// страницу: `true` только по ширине.
    pub(in crate::drive) fn page<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        size: Option<bool>,
        landscape: Option<bool>,
        repeat_header: bool,
    ) -> Res<()> {
        let mut wanted: Vec<(&'static str, Val<O>)> = Vec::new();
        if let Some(width_only) = size {
            // Длинная таблица на одной странице нечитаема: тогда только по ширине.
            let long = !width_only && excel_backup::area(s, &self.sheet)?.rows > READABLE_ROWS;
            self.added.width_only |= long;
            wanted.push(("Zoom", Val::Bool(false)));
            wanted.push(("FitToPagesWide", Val::Int(1)));
            let tall = if width_only || long {
                Val::Bool(false)
            } else {
                Val::Int(1)
            };
            wanted.push(("FitToPagesTall", tall));
        }
        if let Some(landscape) = landscape {
            // xlPortrait = 1, xlLandscape = 2.
            wanted.push(("Orientation", Val::Int(if landscape { 2 } else { 1 })));
        }
        if repeat_header {
            let top = self.read_table(s, std::iter::empty())?.top;
            wanted.push(("PrintTitleRows", Val::Str(format!("${top}:${top}"))));
        }
        // Без принтера программа не даёт параметры страницы.
        let no_setup = |_: ComError| refuse("не могу настроить печать");
        let setup = s.obj(&self.sheet, "PageSetup", &[]).map_err(no_setup)?;
        for (name, value) in wanted {
            let was = Kept::read(&s.call(&setup, name, &[]).map_err(no_setup)?);
            if let Some(was) = was
                && !self.added.page.iter().any(|(n, _)| *n == name)
            {
                self.added.page.push((name, was));
            }
            s.put(&setup, name, value).map_err(no_setup)?;
        }
        Ok(())
    }

    pub(in crate::drive) fn borders<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        range: Option<&str>,
        style: Border,
    ) -> Res<()> {
        let target = match range {
            Some(range) => self.range(s, range)?,
            None => s.obj(&self.sheet, "UsedRange", &[])?,
        };
        // xlContinuous = 1, xlLineStyleNone = -4142; xlThin = 2, xlMedium = -4138.
        let line = if style == Border::None { -4142 } else { 1 };
        s.set(&target, &["Borders"], "LineStyle", Val::Int(line))?;
        if style != Border::None {
            let weight = if style == Border::Medium { -4138 } else { 2 };
            s.set(&target, &["Borders"], "Weight", Val::Int(weight))?;
        }
        Ok(())
    }

    pub(in crate::drive) fn rename<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        name: &str,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        s.put(&self.sheet, "Name", Val::Str(name.to_owned()))?;
        self.added.renamed = Some(name.to_owned());
        Ok(())
    }
}

/// Столько строк на одной странице ещё читается.
const READABLE_ROWS: u32 = 80;
