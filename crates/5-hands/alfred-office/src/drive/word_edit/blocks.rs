//! Действия с целыми абзацами: вставка, удаление, перенос, замена слова.

use super::super::word_map::paragraphs;
use super::super::{Com, Res, Session, Val};
use super::{
    BODY_LEVEL, CHANGED, Editor, IN_TABLE, Line, MIXED, NO_SUCH, NO_TEXT, OBJECT, Piece, SHAPE,
    fail, occurrences, plain, raised, restart_numbers, spliced, with_space,
};
use crate::ops::{InsertParagraphs, ParaStyle};
use std::ops::Range;

impl<O: Clone> Editor<O> {
    /// Последний абзац перед местом вставки: за абзацем `after` карты, за всей его таблицей и за
    /// тем, что уже вставлено после него. `None` — самое начало.
    fn gap(&self, after: u32) -> Res<Option<usize>> {
        let mut last = if after == 0 {
            None
        } else {
            let i = self.at(after)?;
            if !self.lines[i].ours {
                return Err(fail(CHANGED));
            }
            let table = self.lines[i].table;
            let rest = self.lines[i..]
                .iter()
                .take_while(|l| table > 0 && l.table == table)
                .count();
            Some(i + rest.saturating_sub(1))
        };
        let anchor = usize::try_from(after).ok();
        while self
            .lines
            .get(last.map_or(0, |l| l + 1))
            .is_some_and(|l| l.behind == anchor)
        {
            last = Some(last.map_or(0, |l| l + 1));
        }
        Ok(last)
    }

    /// Пустой абзац сразу за `gap`; вид он берёт у соседа. Возвращает своё место.
    fn blank<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        gap: Option<usize>,
        behind: Option<usize>,
    ) -> Res<usize> {
        let new = gap.map_or(0, |g| g + 1);
        match gap {
            Some(g) if self.lines[g].table == 0 => {
                // Перед самым знаком конца: за ним новый абзац взял бы вид следующего.
                let end = self.edges(s, g)?.1 - 1;
                s.call(&self.between(s, end, end)?, "InsertParagraphAfter", &[])?;
            }
            _ => {
                if self.lines.get(new).is_none_or(|l| l.table > 0) {
                    return Err(fail(IN_TABLE));
                }
                let range = s.obj(&self.paragraph(s, new)?, "Range", &[])?;
                s.call(&range, "InsertParagraphBefore", &[])?;
            }
        }
        self.lines.insert(new, Line::new(behind, String::new()));
        Ok(new)
    }

    /// Вставить абзацы. Ложь: они на месте, но нумерация продолжает прежний список.
    pub(in crate::drive) fn insert<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &InsertParagraphs,
    ) -> Res<bool> {
        self.sync(s)?;
        let gap = self.gap(op.after)?;
        let behind = usize::try_from(op.after).ok();
        // Обычный текст после заголовка заголовком не становится.
        let heading = match gap {
            Some(g) if self.lines[g].table == 0 => s
                .number(&self.paragraph(s, g)?, "OutlineLevel")
                .is_ok_and(|level| level < BODY_LEVEL),
            _ => false,
        };
        // Все места от одного соседа: вид у них общий.
        let mut first = 0;
        for _ in &op.texts {
            first = self.blank(s, gap, behind)?;
        }
        let span = first..first + op.texts.len();
        for (i, text) in span.clone().zip(&op.texts) {
            let text = plain(text);
            self.write(s, i, vec![(0, 0, text.clone())], text)?;
        }
        let touched: Vec<usize> = span.clone().collect();
        self.settle(s, &touched)?;
        let mut look = op.look.clone().unwrap_or_default();
        if heading && look.style.is_none() {
            look.style = Some(ParaStyle::Normal);
        }
        let range = self.whole(s, &span)?;
        if look.style.is_some() {
            // Другой стиль: ручное оформление соседа ему не нужно.
            for of in ["Font", "ParagraphFormat"] {
                s.call(&s.obj(&range, of, &[])?, "Reset", &[])?;
            }
        }
        Self::dress(s, &range, &look, true)?;
        if look.style == Some(ParaStyle::Number) {
            let before = span.start.checked_sub(1);
            let before = before.map(|i| self.whole(s, &(i..i + 1))).transpose()?;
            return Ok(restart_numbers(s, &self.document, before.as_ref(), &range));
        }
        Ok(true)
    }

    /// Стиль и вид абзаца `i`.
    fn shape<C: Com<Obj = O>>(&self, s: &Session<'_, C>, i: usize) -> Res<(String, Vec<f64>)> {
        let one = self.paragraph(s, i)?;
        let style = s.text(&s.obj(&one, "Style", &[])?, "NameLocal")?;
        let range = s.obj(&one, "Range", &[])?;
        let value = |(of, name): &(&str, &str)| s.number(&s.obj(&range, of, &[])?, name);
        let values: Res<Vec<f64>> = SHAPE.iter().map(value).collect();
        Ok((style, values?))
    }

    /// Убрать абзацы. Последний знак документа Word не отдаёт: вместо пустого абзаца на его месте
    /// он может убрать знак предыдущего, и тогда вид предыдущего надо вернуть.
    fn cut<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, span: Range<usize>) -> Res<()> {
        let last = (span.end == self.lines.len() && span.start > 0).then(|| span.start - 1);
        let last = last.filter(|&i| self.lines[i].table == 0);
        let shape = last.map(|i| self.shape(s, i)).transpose()?;
        s.delete_asked(&self.whole(s, &span)?)?;
        let to_end = span.end == self.lines.len();
        self.lines.drain(span);
        if to_end && paragraphs(s, &self.document)?.len() > self.lines.len() {
            self.lines.push(Line::new(None, String::new()));
            return Ok(());
        }
        let (Some(i), Some((style, values))) = (last, shape) else {
            return Ok(());
        };
        let now = self.shape(s, i)?;
        let range = s.obj(&self.paragraph(s, i)?, "Range", &[])?;
        if now.0 != style {
            s.put(&range, "Style", Val::Str(style))?;
        }
        for ((of, name), value) in SHAPE.iter().zip(values) {
            let part = s.obj(&range, of, &[])?;
            if value < MIXED && (s.number(&part, name)? - value).abs() > 0.05 {
                s.put(&part, name, Val::Num(value))?;
            }
        }
        Ok(())
    }

    /// Просьба удалить проверена раньше ([`super::Options::may_delete`]).
    pub(in crate::drive) fn delete<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        from: u32,
        to: Option<u32>,
    ) -> Res<()> {
        self.sync(s)?;
        let span = self.block(from, to)?;
        let next = span.start;
        self.cut(s, span)?;
        // Соседний абзац цел, если его и раньше никто не менял.
        let near: Vec<usize> = Some(next)
            .filter(|&i| self.lines.get(i).is_some_and(|l| l.ours))
            .into_iter()
            .collect();
        self.settle(s, &near)
    }

    /// Перенести абзацы: копия вместе с видом на новое место, потом прежние убираются.
    pub(in crate::drive) fn relocate<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        (from, to): (u32, Option<u32>),
        after: u32,
    ) -> Res<()> {
        self.sync(s)?;
        let span = self.block(from, to)?;
        let gap = self.gap(after)?;
        if gap.is_some_and(|g| span.contains(&g)) {
            return Err(fail(NO_SUCH));
        }
        let new = gap.map_or(0, |g| g + 1);
        if new == span.start {
            return Ok(());
        }
        let count = span.len();
        let hole = self.blank(s, gap, None)?;
        let shift = |i: usize| if i >= hole { i + 1 } else { i };
        let old = shift(span.start)..shift(span.start) + count;
        let source = s.obj(&self.whole(s, &old)?, "FormattedText", &[])?;
        let start = self.edges(s, hole)?.0;
        let target = self.between(s, start, start)?;
        s.put(&target, "FormattedText", Val::Obj(source))?;
        let moved: Vec<Line> = self.lines[old.clone()].to_vec();
        for line in &mut self.lines[old.clone()] {
            line.number = 0;
        }
        self.lines.splice(hole..hole, moved);
        // Копия на месте? Без неё прежнее не удаляется.
        let copied: Vec<usize> = (hole..hole + count).collect();
        self.settle(s, &copied)?;
        let old = if old.start >= hole {
            old.start + count..old.end + count
        } else {
            old
        };
        let hole = hole + count;
        // Сначала дальнее: ближнее место от этого не сдвинется.
        let holes = hole..hole + 1;
        for part in if old.start > hole {
            [old, holes]
        } else {
            [holes, old]
        } {
            self.cut(s, part)?;
        }
        let now = self.places(from, to)?;
        self.settle(s, &now)
    }

    /// Заменить слово везде, и в таблицах тоже. Возвращает, в скольких абзацах не вышло.
    pub(in crate::drive) fn replace<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        find: &str,
        with: &str,
    ) -> Res<usize> {
        self.sync(s)?;
        let (find, with) = (plain(find), plain(with));
        let mut missed = 0;
        let mut touched = Vec::new();
        for i in 0..self.lines.len() {
            let body = &self.lines[i].body;
            let parts: Vec<Piece> = occurrences(body, &find)
                .map(|(a, z, capital)| {
                    if with.is_empty() {
                        let (a, z) = with_space(body, a, z);
                        (a, z, String::new())
                    } else if capital {
                        (a, z, raised(&with))
                    } else {
                        (a, z, with.clone())
                    }
                })
                .collect();
            if parts.is_empty() {
                continue;
            }
            let new = spliced(body, &parts);
            let ours = self.lines[i].ours;
            match self.write(s, i, parts, new) {
                Ok(()) => {
                    self.lines[i].ours = true;
                    touched.push((i, ours));
                }
                Err(e) if e == fail(OBJECT) => missed += 1,
                Err(e) => return Err(e),
            }
        }
        if touched.is_empty() {
            return Err(fail(if missed > 0 { OBJECT } else { NO_TEXT }));
        }
        let places: Vec<usize> = touched.iter().map(|t| t.0).collect();
        self.settle(s, &places)?;
        // Абзац, который хозяин успел изменить, остаётся чужим и после замены слова.
        for (i, ours) in touched {
            self.lines[i].ours = ours;
        }
        Ok(missed)
    }
}
