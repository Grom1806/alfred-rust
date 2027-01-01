//! Накопленные пределы задания: тексты, ячейки, имена фигур.

use super::super::{
    App, Chart, HashSet, MAX_CELLS, MAX_NAME_CHARS, MAX_POINTS, MAX_SERIES, MAX_TEXT_CHARS,
    MAX_TOTAL_TEXT_CHARS,
};
use super::{
    Check, State, cell_ref, chart_range, ensure, hex, opt_within, place, range_ref, within,
};

impl<'a> State<'a> {
    pub(super) fn text(&mut self, text: &str) -> Check {
        let n = text.chars().count();
        self.chars += n;
        ensure(
            n <= MAX_TEXT_CHARS && self.chars <= MAX_TOTAL_TEXT_CHARS,
            "text too long",
        )
    }

    pub(super) fn opt_text(&mut self, text: Option<&String>) -> Check {
        text.map_or(Ok(()), |t| self.text(t))
    }

    pub(super) fn slide(&self) -> Check {
        ensure(
            self.slides > 0 || self.on,
            "add_slide or on_slide must come first",
        )
    }

    pub(super) fn new_id(&mut self, id: Option<&'a String>) -> Check {
        id.map_or(Ok(()), |id| {
            ensure(
                !id.is_empty() && id.len() <= MAX_NAME_CHARS && self.ids.insert(id),
                "bad or duplicate id",
            )
        })
    }

    pub(super) fn known(&self, ids: &[String], least: usize) -> Check {
        ensure(
            ids.len() >= least && ids.len() <= 100,
            "wrong number of ids",
        )?;
        let mut seen = HashSet::new();
        ensure(
            ids.iter()
                .all(|i| self.ids.contains(i.as_str()) && seen.insert(i)),
            "ids must be distinct shapes of the current slide",
        )
    }

    pub(super) fn grid(&mut self, rows: usize, cols: usize) -> Check {
        self.cells += rows * cols;
        ensure(
            rows >= 1 && (1..=30).contains(&cols) && self.cells <= MAX_CELLS,
            "table too big or empty",
        )
    }

    /// Диапазон одной операции: его ячейки идут в общий предел.
    pub(super) fn area(&mut self, range: &str) -> Check {
        range_ref(range)?;
        let (a, b) = range.split_once(':').unwrap_or((range, range));
        if let (Some(a), Some(b)) = (cell_ref(a), cell_ref(b)) {
            let side = |x: u32, y: u32| x.abs_diff(y) as usize + 1;
            self.cells = self.cells.saturating_add(side(a.0, b.0) * side(a.1, b.1));
        }
        ensure(self.cells <= MAX_CELLS, "range too big")
    }

    pub(super) fn chart(&mut self, app: App, c: &'a Chart) -> Check {
        c.colors.iter().try_for_each(|c| hex(c))?;
        ensure(c.colors.len() <= MAX_POINTS, "too many colors")?;
        self.opt_text(c.title.as_ref())?;
        if app == App::Excel {
            ensure(
                c.series.is_empty() && c.categories.is_empty(),
                "Excel chart takes a range, not series",
            )?;
            chart_range(c.range.as_deref().ok_or("chart needs a range")?)?;
            opt_within(c.x, 0.0, 5000.0)?;
            opt_within(c.y, 0.0, 5000.0)?;
            opt_within(c.w, 50.0, 1200.0)?;
            return opt_within(c.h, 50.0, 800.0);
        }
        ensure(c.range.is_none(), "range is only for Excel")?;
        ensure(
            (1..=MAX_POINTS).contains(&c.categories.len())
                && (1..=MAX_SERIES).contains(&c.series.len()),
            "chart needs 1-50 categories and 1-8 series",
        )?;
        c.categories.iter().try_for_each(|t| self.text(t))?;
        c.series.iter().try_for_each(|s| {
            self.text(&s.name)?;
            ensure(
                s.values.len() == c.categories.len(),
                "one value per category",
            )?;
            s.values.iter().try_for_each(|v| within(*v, -1e12, 1e12))
        })?;
        if app == App::PowerPoint {
            self.slide()?;
            let (Some(x), Some(y), Some(w), Some(h)) = (c.x, c.y, c.w, c.h) else {
                return Err("chart needs x y w h");
            };
            place(x, y, w, h)?;
            self.new_id(c.id.as_ref())?;
        }
        Ok(())
    }
}
