//! Удаление слайда и фигуры по прямой просьбе и замена слайда готовым макетом. Удаляется только
//! то, что можно вернуть: копия всей презентации снята раньше.

use super::{Deck, TRUE};
use crate::com::{Com, ComError, Val};
use crate::drive::deck_undo::{Change, find_shape, preceding};
use crate::drive::{Res, Session};

fn no(why: &str) -> ComError {
    ComError::Failed(why.to_owned())
}

/// Слова для сравнения: без знаков и окончаний.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .into_iter()
}

/// Есть ли слово на новом слайде. Числа и короткие слова — только целиком; у длинных при
/// переносе в заголовок или пункт может измениться окончание.
fn carried(word: &str, kept: &[String]) -> bool {
    if word.chars().count() <= 4 || word.chars().any(char::is_numeric) {
        return kept.iter().any(|k| k == word);
    }
    let stem: String = word.chars().take(5).collect();
    kept.iter().any(|k| k.starts_with(&stem))
}

impl<O: Clone> Deck<O> {
    fn may_delete(&self) -> Res<()> {
        if self.may_delete {
            Ok(())
        } else {
            Err(no("удалять без прямой просьбы нельзя"))
        }
    }

    pub(super) fn delete_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
    ) -> Res<()> {
        self.may_delete()?;
        self.remove(s, number)
    }

    /// Копия, запись для возврата и только потом удаление.
    fn remove<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, number: u16) -> Res<()> {
        let id = self.original(number)?;
        let slide = self.by_id(s, id)?;
        self.copy_first(s)?;
        let slides = s.obj(&self.document, "Slides", &[])?;
        let own = self.own(s);
        let was = preceding(s, &slides, id, &own)?;
        // Свой фон слайда вставка из файла не всегда переносит.
        let mut color = None;
        let mut plain = true;
        if !matches!(
            s.call(&slide, "FollowMasterBackground", &[]),
            Ok(Val::Int(-1) | Val::Bool(true))
        ) && let Ok(fill) = s.path(&slide, &["Background", "Fill"])
        {
            // msoFillSolid = 1.
            plain = s.number(&fill, "Type").is_ok_and(|t| t < 1.5);
            #[allow(clippy::cast_possible_truncation)]
            {
                color = s
                    .obj(&fill, "ForeColor", &[])
                    .and_then(|c| s.number(&c, "RGB"))
                    .ok()
                    .map(|c| c as i32);
            }
        }
        // Запись до удаления: COM может ответить ошибкой уже после того, как удалил. На
        // оставшийся слайд возврат ничего не делает.
        self.journal.push(Change::Deleted {
            slide: id,
            was,
            color,
        });
        if !plain {
            self.journal.push(Change::Lossy { slide: id });
        }
        s.delete_asked(&slide)?;
        if self.foreign == Some(id) {
            self.foreign = None;
            self.slide = None;
        }
        Ok(())
    }

    /// Возврат поставит этот слайд целиком из копии.
    pub(super) fn note_reshaped(&mut self, id: i32) {
        if !self
            .journal
            .iter()
            .any(|c| matches!(c, Change::Reshaped { slide, .. } if *slide == id))
        {
            self.journal.push(Change::Reshaped {
                slide: id,
                print: 0,
            });
        }
    }

    pub(super) fn delete_shape<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
        shape: i32,
    ) -> Res<()> {
        self.may_delete()?;
        let id = self.original(number)?;
        let slide = self.by_id(s, id)?;
        let shape = find_shape(s, &slide, shape)?;
        self.copy_first(s)?;
        // Вернуть фигуру с прежним видом можно только вместе со слайдом.
        self.note_reshaped(id);
        s.delete_asked(&shape)?;
        self.unseen = Some(Self::index_of(s, &slide)?);
        Ok(())
    }

    /// Всё написанное на слайде. Ошибка — на нём есть то, что словами не переложить.
    fn said_on<C: Com<Obj = O>>(s: &Session<'_, C>, slide: &O) -> Res<String> {
        let other = || no("на слайде не только слова: прежний слайд оставил");
        let mut said = String::new();
        let shapes = s.obj(slide, "Shapes", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&shapes, "Count")? as i32;
        for i in 1..=count.min(200) {
            let shape = s.obj(&shapes, "Item", &[Val::Int(i)])?;
            let is = |name: &str| {
                matches!(
                    s.call(&shape, name, &[]),
                    Ok(Val::Int(TRUE) | Val::Bool(true))
                )
            };
            if is("HasChart") {
                return Err(other());
            }
            if is("HasTable") {
                let table = s.obj(&shape, "Table", &[])?;
                let rows = s.number(&s.obj(&table, "Rows", &[])?, "Count")?;
                let columns = s.number(&s.obj(&table, "Columns", &[])?, "Count")?;
                #[allow(clippy::cast_possible_truncation)]
                for r in 1..=rows as i32 {
                    for c in 1..=columns as i32 {
                        let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                        let range = s.path(&cell, &["Shape", "TextFrame", "TextRange"])?;
                        said.push_str(&s.text(&range, "Text")?);
                        said.push(' ');
                    }
                }
                continue;
            }
            // msoAutoShape 1, msoLine 9, msoPlaceholder 14, msoTextBox 17: прочее — картинки,
            // группы, схемы, звук.
            #[allow(clippy::cast_possible_truncation)]
            let kind = s.number(&shape, "Type")? as i32;
            if !matches!(kind, 1 | 9 | 14 | 17) {
                return Err(other());
            }
            // Картинка или схема внутри заполнителя: msoAutoShape 1 и msoTextBox 17 — слова.
            if kind == 14 {
                let inside =
                    s.number(&s.obj(&shape, "PlaceholderFormat", &[])?, "ContainedType")?;
                #[allow(clippy::cast_possible_truncation)]
                if !matches!(inside as i32, 1 | 17) {
                    return Err(other());
                }
            }
            if is("HasTextFrame") {
                let range = s.path(&shape, &["TextFrame", "TextRange"])?;
                said.push_str(&s.text(&range, "Text")?);
                said.push(' ');
            } else if kind == 14 {
                return Err(other());
            }
        }
        Ok(said)
    }

    /// Прежний слайд убирается, только если все его слова есть на новом.
    pub(super) fn replace_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        number: u16,
    ) -> Res<()> {
        let old = self.by_id(s, self.original(number)?)?;
        let new = self
            .pages
            .last()
            .map(|p| p.slide.clone())
            .ok_or_else(|| no("новый слайд не вышел: прежний оставил"))?;
        // Не прочиталось — не значит «нет»: тогда прежний слайд остаётся.
        let noted = !matches!(
            s.call(&old, "HasNotesPage", &[]),
            Ok(Val::Int(0) | Val::Bool(false))
        );
        if noted {
            let shapes = s.path(&old, &["NotesPage", "Shapes"])?;
            let page = s.item(&shapes, "Placeholders", 2)?;
            let range = s.path(&page, &["TextFrame", "TextRange"])?;
            if !s.text(&range, "Text")?.trim().is_empty() {
                return Err(no("на слайде заметки: прежний слайд оставил"));
            }
        }
        let sequence = s.path(&old, &["TimeLine", "MainSequence"])?;
        if s.number(&sequence, "Count")? > 0.0 {
            return Err(no("на слайде анимация: прежний слайд оставил"));
        }
        let kept: Vec<String> = words(&Self::said_on(s, &new)?).collect();
        if words(&Self::said_on(s, &old)?).any(|word| !carried(&word, &kept)) {
            return Err(no("не все слова перенеслись: прежний слайд оставил"));
        }
        self.remove(s, number)
    }
}
