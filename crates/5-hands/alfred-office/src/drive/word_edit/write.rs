//! Переписать и оформить абзац на месте.

use super::super::word::style_id;
use super::super::word_map::holds_object;
use super::super::{Com, Res, Session, Val, rgb};
use super::{
    CUT, Editor, NO_TEXT, OBJECT, Piece, WRONG, difference, fail, int, occurrences, plain, units,
};
use crate::ops::{EditParagraph, ParaAlign, ParaLook};

impl<O: Clone> Editor<O> {
    /// Куски абзаца. Поля и ссылки длиннее своего текста: места знаков в них не найти.
    fn pieces<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        i: usize,
        parts: &[(usize, usize)],
    ) -> Res<Vec<O>> {
        let (start, end) = self.edges(s, i)?;
        if end - start != int(units(&self.lines[i].body) + 1) {
            return Err(fail(OBJECT));
        }
        parts
            .iter()
            .map(|&(a, z)| self.between(s, start + int(a), start + int(z)))
            .collect()
    }

    /// Заменить куски абзаца, с последнего к первому: остальное оформление абзаца цело.
    pub(super) fn write<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        i: usize,
        parts: Vec<Piece>,
        body: String,
    ) -> Res<()> {
        let places: Vec<_> = parts.iter().map(|p| (p.0, p.1)).collect();
        let ranges = self.pieces(s, i, &places)?;
        for (range, part) in ranges.iter().zip(parts).rev() {
            s.put(range, "Text", Val::Str(part.2))?;
        }
        self.lines[i].body = body;
        Ok(())
    }

    fn rewrite<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, i: usize, text: &str) -> Res<()> {
        let line = &self.lines[i];
        if !line.seen {
            return Err(fail(CUT));
        }
        if holds_object(&line.body) {
            return Err(fail(OBJECT));
        }
        let new = plain(text);
        if new == line.body {
            return Ok(());
        }
        let part = difference(&line.body, &new);
        self.write(s, i, vec![part], new)
    }

    pub(in crate::drive) fn edit<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &EditParagraph,
    ) -> Res<()> {
        self.sync(s)?;
        let places = self.places(op.n, op.to)?;
        if let Some(text) = &op.text {
            self.rewrite(s, places[0], text)?;
            self.settle(s, &places)?;
        }
        let Some(look) = &op.look else {
            return Ok(());
        };
        if let Some(part) = &op.part {
            let part = plain(part);
            let mut found = false;
            for &i in &places {
                let parts: Vec<_> = occurrences(&self.lines[i].body, &part)
                    .map(|(a, z, _)| (a, z))
                    .collect();
                if parts.is_empty() {
                    continue;
                }
                found = true;
                for range in self.pieces(s, i, &parts)? {
                    Self::dress(s, &range, look, true)?;
                }
            }
            return if found { Ok(()) } else { Err(fail(NO_TEXT)) };
        }
        // Соседние абзацы оформляются одним куском.
        for run in places.chunk_by(|a, b| a + 1 == *b) {
            let span = run[0]..run[run.len() - 1] + 1;
            let checked = self.lines[span.clone()].iter().all(|l| l.table == 0);
            let range = self.whole(s, &span)?;
            Self::dress(s, &range, look, checked)?;
        }
        Ok(())
    }

    /// Вид куска; `checked` — прочитать обратно (в таблице знаки ячеек отвечают вразнобой).
    pub(super) fn dress<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        range: &O,
        look: &ParaLook,
        checked: bool,
    ) -> Res<()> {
        if let Some(style) = look.style {
            s.put(range, "Style", Val::Int(style_id(style)))?;
        }
        let set = |of: &str, name: &str, value: Val<O>| -> Res<()> {
            let target = s.obj(range, of, &[])?;
            s.put(&target, name, value.clone())?;
            if !checked {
                return Ok(());
            }
            let same = match (&value, s.call(&target, name, &[])?) {
                (Val::Int(a), Val::Int(b)) => *a == b,
                (Val::Int(a), Val::Num(b)) => (f64::from(*a) - b).abs() < 0.1,
                (Val::Num(a), Val::Num(b)) => (a - b).abs() < 0.1,
                (Val::Num(a), Val::Int(b)) => (a - f64::from(b)).abs() < 0.1,
                (Val::Str(a), Val::Str(b)) => a.eq_ignore_ascii_case(&b),
                _ => false,
            };
            if same { Ok(()) } else { Err(fail(WRONG)) }
        };
        let on = |yes: bool| Val::Int(if yes { -1 } else { 0 });
        if let Some(name) = &look.font {
            set("Font", "Name", Val::Str(name.clone()))?;
        }
        if let Some(size) = look.size {
            set("Font", "Size", Val::Num(size))?;
        }
        if let Some(bold) = look.bold {
            set("Font", "Bold", on(bold))?;
        }
        if let Some(italic) = look.italic {
            set("Font", "Italic", on(italic))?;
        }
        if let Some(line) = look.underline {
            // wdUnderlineSingle = 1.
            set("Font", "Underline", Val::Int(i32::from(line)))?;
        }
        if let Some(color) = &look.color {
            set("Font", "Color", Val::Int(rgb(color)))?;
        }
        if let Some(align) = look.align {
            let value = match align {
                ParaAlign::Center => 1,
                ParaAlign::Right => 2,
                ParaAlign::Justify => 3,
                ParaAlign::Left => 0,
            };
            set("ParagraphFormat", "Alignment", Val::Int(value))?;
        }
        if let Some(lines) = look.spacing {
            // wdLineSpaceMultiple = 5, строка — 12 пунктов. Ровно 1, 1,5 и 2 программа потом
            // зовёт своими именами, поэтому сверяется только величина.
            s.set(range, &["ParagraphFormat"], "LineSpacingRule", Val::Int(5))?;
            set("ParagraphFormat", "LineSpacing", Val::Num(lines * 12.0))?;
        }
        if let Some(cm) = look.indent_cm {
            let points = cm * super::super::word::CM;
            set("ParagraphFormat", "FirstLineIndent", Val::Num(points))?;
        }
        Ok(())
    }
}
