//! Правка того, что уже есть в презентации. Номера слайдов — какими они были до задания (так их
//! называет карта), фигуры — по постоянному `Id`. Прежнее значение каждой правки запоминается.

use super::{Deck, TRUE};
use crate::com::{Com, ComError, Val};
use crate::drive::deck_undo::{
    Change, Prop, Snapshot, Value, copy_deck, find_shape, lossy, mark, order, preceding, read,
    theme_of, write,
};
use crate::drive::{Obj, Res, Session, rgb};
use crate::ops::{Align, Edit};

fn missing(what: &str) -> ComError {
    ComError::Failed(what.to_owned())
}

/// Новый текст фигуры с абзацами. Карта показывает разрывы строк как « / », и мозг пишет их так
/// же: если в прежнем тексте были строки, это они, а не косая черта.
fn broken_like(old: &Value, text: &str) -> String {
    let lines = matches!(old, Value::Str(old)
        if old.trim().contains(['\r', '\n', '\u{b}']) && !old.contains(" / "));
    if lines && !text.contains('\n') {
        text.replace(" / ", "\r")
    } else {
        text.replace('\n', "\r")
    }
}

impl<O: Clone> Deck<O> {
    /// Постоянный номер слайда, названного номером из карты.
    pub(super) fn original(&self, number: u16) -> Res<i32> {
        usize::from(number)
            .checked_sub(1)
            .and_then(|i| self.originals.get(i))
            .copied()
            .ok_or_else(|| missing("такого слайда в презентации нет"))
    }

    /// Номер дальше последнего прежнего — слайд, добавленный этим же заданием. С копиями слайдов
    /// вперемешку номер двусмыслен.
    fn added_page(&self, number: u16) -> Option<usize> {
        let page = usize::from(number).checked_sub(self.originals.len() + 1)?;
        (self.copies.is_empty() && page < self.pages.len()).then_some(page)
    }

    pub(super) fn by_id<C: Com<Obj = O>>(&self, s: &Session<'_, C>, id: i32) -> Res<Obj<C>> {
        let slides = s.obj(&self.document, "Slides", &[])?;
        s.obj(&slides, "FindBySlideID", &[Val::Int(id)])
    }

    pub(super) fn index_of<C: Com<Obj = O>>(s: &Session<'_, C>, slide: &O) -> Res<i32> {
        #[allow(clippy::cast_possible_truncation)]
        let index = s.number(slide, "SlideIndex")? as i32;
        Ok(index)
    }

    /// Копия всей презентации до первой правки готового; не вышла — не править.
    pub(super) fn copy_first<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>) -> Res<()> {
        if self.copy.is_none() {
            let slides = s.obj(&self.document, "Slides", &[])?;
            let order = order(s, &slides)?;
            let path = copy_deck(s, &self.document)?;
            self.copy = Some(Snapshot { path, order });
        }
        Ok(())
    }

    /// Свои слайды: при сравнении порядка они не в счёт.
    pub(super) fn own<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Vec<i32> {
        #[allow(clippy::cast_possible_truncation)]
        self.slides()
            .iter()
            .filter_map(|slide| s.number(slide, "SlideID").ok().map(|id| id as i32))
            .collect()
    }

    /// Дальше фигуры, таблицы и диаграммы кладутся на этот готовый слайд.
    pub(super) fn on_slide<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, number: u16) -> Res<()> {
        if let Some(page) = self.added_page(number) {
            // На только что добавленном уже стоим: имена его фигур ещё нужны.
            if self.slide.is_none() || self.foreign.is_some() || page != self.at_page {
                let slide = self.pages[page].slide.clone();
                // Слайд мог исчезнуть: прежний, возможно хозяйский, текущим не остаётся.
                self.slide = None;
                self.shapes.clear();
                self.unseen = Some(Self::index_of(s, &slide)?);
                self.at_page = page;
                self.foreign = None;
                self.slide = Some(slide);
            }
            return Ok(());
        }
        self.slide = None;
        self.shapes.clear();
        let id = self.original(number)?;
        let slide = self.by_id(s, id)?;
        self.copy_first(s)?;
        self.unseen = Some(Self::index_of(s, &slide)?);
        self.slide = Some(slide);
        self.foreign = Some(id);
        Ok(())
    }

    /// Следующий новый слайд встанет после названного; 0 — в начало.
    pub(super) fn after_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
    ) -> Res<()> {
        self.after = Some(if number == 0 {
            0
        } else {
            let slide = self.by_id(s, self.original(number)?)?;
            Self::index_of(s, &slide)?
        });
        Ok(())
    }

    pub(super) fn move_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
        to: u16,
    ) -> Res<()> {
        let id = self.original(number)?;
        let slide = self.by_id(s, id)?;
        self.copy_first(s)?;
        let own = self.own(s);
        let slides = s.obj(&self.document, "Slides", &[])?;
        let was = preceding(s, &slides, id, &own)?;
        s.call(&slide, "MoveTo", &[Val::Int(i32::from(to))])?;
        self.journal.push(Change::Moved {
            slide: id,
            was,
            now: preceding(s, &slides, id, &own)?,
        });
        self.unseen = Some(Self::index_of(s, &slide)?);
        Ok(())
    }

    /// Копия слайда сразу за ним.
    pub(super) fn copy_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
    ) -> Res<()> {
        let slide = self.by_id(s, self.original(number)?)?;
        let range = s.obj(&slide, "Duplicate", &[])?;
        let copy = s.obj(&range, "Item", &[Val::Int(1)])?;
        self.unseen = Some(Self::index_of(s, &copy)?);
        self.copies.push(copy);
        Ok(())
    }

    fn set<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        target: &Obj<C>,
        (slide, shape, cell): (i32, i32, Option<(i32, i32)>),
        prop: Prop,
        value: &Value,
    ) -> Res<()> {
        // Не прочиталось прежнее — не меняем: вернуть было бы нечем.
        let old = read(s, target, prop)?;
        let theme = theme_of(s, target, prop);
        let lossy = lossy(s, target, prop);
        write(s, target, prop, value)?;
        let new = read(s, target, prop).unwrap_or_else(|_| value.clone());
        self.journal.push(Change::Value {
            slide,
            shape,
            cell,
            prop,
            old,
            new,
            theme,
            lossy,
        });
        Ok(())
    }

    pub(super) fn edit<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, spec: &Edit) -> Res<()> {
        let id = self.original(spec.slide)?;
        let slide = self.by_id(s, id)?;
        let shape = find_shape(s, &slide, spec.shape)?;
        let cell = spec
            .row
            .zip(spec.column)
            .map(|(r, c)| (i32::from(r), i32::from(c)));
        let target = match cell {
            Some((r, c)) => {
                let table = s.obj(&shape, "Table", &[])?;
                let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                s.obj(&cell, "Shape", &[])?
            }
            None => shape,
        };
        let at = (id, spec.shape, cell);
        self.copy_first(s)?;
        // Ссылки внутри текста заново не соберутся.
        if spec.text.is_some()
            && let Ok(links) = s.obj(&slide, "Hyperlinks", &[])
            && s.number(&links, "Count").is_ok_and(|n| n > 0.0)
        {
            self.journal.push(Change::Lossy { slide: id });
        }
        let flag = |on: bool| Value::Int(if on { TRUE } else { 0 });
        if let Some(text) = &spec.text {
            let old = read(s, &target, Prop::Text)?;
            let new = Value::Str(broken_like(&old, text));
            self.set(s, &target, at, Prop::Text, &new)?;
        }
        if let Some(size) = spec.size {
            self.set(s, &target, at, Prop::Size, &Value::Num(size))?;
        }
        if let Some(bold) = spec.bold {
            self.set(s, &target, at, Prop::Bold, &flag(bold))?;
        }
        if let Some(color) = &spec.color {
            self.set(s, &target, at, Prop::Color, &Value::Int(rgb(color)))?;
        }
        if let Some(align) = spec.align {
            let value = match align {
                Align::Center => 2,
                Align::Right => 3,
                _ => 1,
            };
            self.set(s, &target, at, Prop::Align, &Value::Int(value))?;
        }
        if let Some(color) = &spec.fill {
            // Заливки могло не быть: сначала включить, вернуть — в обратном порядке.
            self.set(s, &target, at, Prop::Filled, &flag(true))?;
            self.set(s, &target, at, Prop::Fill, &Value::Int(rgb(color)))?;
        }
        for (prop, value, scale) in [
            (Prop::Left, spec.x, self.scale.0),
            (Prop::Top, spec.y, self.scale.1),
            (Prop::Width, spec.w, self.scale.0),
            (Prop::Height, spec.h, self.scale.1),
        ] {
            if let Some(value) = value {
                self.set(s, &target, at, prop, &Value::Num(value * scale))?;
            }
        }
        self.unseen = Some(Self::index_of(s, &slide)?);
        Ok(())
    }

    /// Группа на готовом слайде: вернуть значит убрать её.
    pub(super) fn note_group<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, group: &O) {
        let Some(slide) = self.foreign else { return };
        #[allow(clippy::cast_possible_truncation)]
        if let (Ok(id), Ok(mark)) = (s.number(group, "Id"), mark(s, group)) {
            self.journal.push(Change::Added {
                slide,
                shape: id as i32,
                mark,
            });
        }
    }

    /// Фигуры, добавленные на готовый слайд с тех пор, как их было `before`.
    pub(super) fn note_added<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, before: i32) {
        let Some(slide) = self.foreign else { return };
        let Ok(shapes) = self.shapes(s) else { return };
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&shapes, "Count").map_or(0, |n| n as i32);
        for i in before + 1..=count {
            let added = s.obj(&shapes, "Item", &[Val::Int(i)]).and_then(|shape| {
                #[allow(clippy::cast_possible_truncation)]
                let id = s.number(&shape, "Id")? as i32;
                Ok((id, mark(s, &shape)?))
            });
            if let Ok((shape, mark)) = added {
                self.journal.push(Change::Added { slide, shape, mark });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_shown_with_slashes_stay_lines() {
        let was = |t: &str| Value::Str(t.to_owned());
        assert_eq!(broken_like(&was("раз\rдва"), "три / два"), "три\rдва");
        assert_eq!(
            broken_like(&was("день / ночь"), "ночь / день"),
            "ночь / день"
        );
        assert_eq!(broken_like(&was("раз"), "а\nб"), "а\rб");
    }
}
