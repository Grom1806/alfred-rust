//! Просмотр готовых слайдов: тексты, выросшие таблицы, диаграммы на тёмном фоне.

use super::{Deck, Page};
use crate::com::{Com, Val};
use crate::contrast;
use crate::drive::verify::{self, Outcome};
use crate::drive::{Report, Res, Session};

impl<O: Clone> Deck<O> {
    fn background<C: Com<Obj = O>>(s: &Session<'_, C>, page: &Page<O>) -> Vec<u32> {
        if let Some(back) = &page.back {
            return back.clone();
        }
        let read = s
            .path(&page.slide, &["Background", "Fill", "ForeColor"])
            .and_then(|c| s.number(&c, "RGB"));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let color = read.map_or(0x00FF_FFFF, |v| contrast::swap(v.max(0.0) as u32));
        vec![color]
    }

    /// Проверить итог по самому документу и исправить до ответа.
    pub(super) fn verify<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        report: &mut Report,
        progress: &dyn Fn(),
    ) {
        let backs: Vec<Vec<u32>> = self.pages.iter().map(|p| Self::background(s, p)).collect();
        let mut broken = 0;
        for item in &self.written[self.checked.0..] {
            let Some(back) = item.back.as_ref().or_else(|| backs.get(item.slide)) else {
                continue;
            };
            match verify::text(s, item, back) {
                Ok(Outcome::Fixed) => report.fixed += 1,
                Ok(Outcome::Empty) | Err(_) => broken += 1,
                Ok(Outcome::Fine) => {}
            }
            progress();
        }
        for (table, end) in &self.tables[self.checked.1..] {
            if self.lower(s, table, *end).unwrap_or(false) {
                report.fixed += 1;
            }
        }
        for (page, chart) in &self.charts[self.checked.2..] {
            if let Some(back) = backs.get(*page)
                && contrast::is_dark(back)
                && Self::darken(s, chart, back).is_ok()
            {
                report.fixed += 1;
            }
        }
        self.checked = (self.written.len(), self.tables.len(), self.charts.len());
        if broken > 0 {
            report
                .failed
                .push((report.done, format!("не читается надписей: {broken}")));
        }
    }

    /// Таблица выросла за край слайда: уменьшить кегль её ячеек.
    fn lower<C: Com<Obj = O>>(&self, s: &Session<'_, C>, table: &O, end: usize) -> Res<bool> {
        let bottom = self.height * self.scale.1.max(1.0);
        let cells = &self.written[..end];
        let mut changed = false;
        for _ in 0..4 {
            if s.number(table, "Top")? + s.number(table, "Height")? <= bottom {
                break;
            }
            for cell in cells
                .iter()
                .rev()
                .take_while(|c| c.height == Some(f64::MAX))
            {
                let font = s.path(&cell.shape, &["TextFrame", "TextRange", "Font"])?;
                let size = s.number(&font, "Size")?;
                s.put(&font, "Size", Val::Num((size * 0.9).floor().max(10.0)))?;
            }
            changed = true;
        }
        Ok(changed)
    }

    /// Диаграмма на тёмном слайде: её подписи по умолчанию тёмные.
    fn darken<C: Com<Obj = O>>(s: &Session<'_, C>, chart: &O, back: &[u32]) -> Res<()> {
        let format = s.path(chart, &["ChartArea", "Format"])?;
        let fill = s.obj(&format, "Fill", &[])?;
        s.call(&fill, "Solid", &[])?;
        let under = contrast::swap(back.first().copied().unwrap_or(0)).cast_signed();
        s.set(&fill, &["ForeColor"], "RGB", Val::Int(under))?;
        let letters = s.path(&format, &["TextFrame2", "TextRange", "Font", "Fill"])?;
        let ink = contrast::swap(contrast::ink(back)).cast_signed();
        s.set(&letters, &["ForeColor"], "RGB", Val::Int(ink))
    }
}
