//! Отпечаток слайда: по нему видно, правил ли его хозяин.

use super::super::excel_backup::mix;
use super::super::{Com, Res, Session, Val};
use super::{Built, Change};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Отпечатки слайдов, с которых убраны фигуры: какими дело их оставило.
pub(super) fn stamp<C: Com>(s: &Session<'_, C>, presentation: &C::Obj, changes: &mut [Change]) {
    let Ok(slides) = s.obj(presentation, "Slides", &[]) else {
        return;
    };
    for change in changes {
        if let Change::Reshaped { slide, print: kept } = change
            && let Ok(now) = s
                .obj(&slides, "FindBySlideID", &[Val::Int(*slide)])
                .and_then(|one| print(s, &one))
        {
            *kept = now;
        }
    }
}

/// Свои слайды прошлого захода, которые хозяин с тех пор не трогал.
pub(in crate::drive) fn intact<C: Com>(
    s: &Session<'_, C>,
    presentation: &C::Obj,
    built: &Built,
) -> Vec<i32> {
    let Ok(slides) = s.obj(presentation, "Slides", &[]) else {
        return Vec::new();
    };
    built
        .slides
        .iter()
        .filter(|(id, before)| {
            s.obj(&slides, "FindBySlideID", &[Val::Int(*id)])
                .and_then(|slide| print(s, &slide))
                .is_ok_and(|now| now == *before)
        })
        .map(|own| own.0)
        .collect()
}

/// Свойство, которого у этой фигуры может не быть: тогда в отпечаток идёт пустота.
pub(super) fn optional<C: Com>(
    s: &Session<'_, C>,
    obj: &C::Obj,
    path: &[&str],
    name: &str,
    hash: &mut DefaultHasher,
) {
    let value = s.path(obj, path).and_then(|o| s.call(&o, name, &[]));
    mix(hash, &value.unwrap_or(Val::Empty));
}

pub(super) fn has<C: Com>(s: &Session<'_, C>, shape: &C::Obj, name: &str) -> bool {
    matches!(s.call(shape, name, &[]), Ok(Val::Int(-1) | Val::Bool(true)))
}

fn letters<C: Com>(s: &Session<'_, C>, shape: &C::Obj, hash: &mut DefaultHasher) {
    let range = ["TextFrame", "TextRange"];
    optional(s, shape, &range, "Text", hash);
    let font = ["TextFrame", "TextRange", "Font"];
    optional(s, shape, &font, "Size", hash);
    optional(
        s,
        shape,
        &["TextFrame", "TextRange", "Font", "Color"],
        "RGB",
        hash,
    );
    optional(s, shape, &["Fill", "ForeColor"], "RGB", hash);
}

/// Отпечаток слайда: фигуры, их места, тексты и цвета, анимации, переход, заметки. Правки внутри
/// диаграммы он не видит.
pub(super) fn print<C: Com>(s: &Session<'_, C>, slide: &C::Obj) -> Res<u64> {
    let mut hash = DefaultHasher::new();
    let shapes = s.obj(slide, "Shapes", &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(&shapes, "Count")? as i32;
    count.hash(&mut hash);
    for i in 1..=count {
        let shape = s.obj(&shapes, "Item", &[Val::Int(i)])?;
        for name in ["Left", "Top", "Width", "Height"] {
            s.number(&shape, name)?.to_bits().hash(&mut hash);
        }
        optional(s, &shape, &[], "Rotation", &mut hash);
        optional(s, &shape, &[], "HasChart", &mut hash);
        if has(s, &shape, "HasTextFrame") {
            letters(s, &shape, &mut hash);
        }
        if has(s, &shape, "HasTable") {
            let table = s.obj(&shape, "Table", &[])?;
            #[allow(clippy::cast_possible_truncation)]
            let (rows, columns) = (
                s.number(&s.obj(&table, "Rows", &[])?, "Count")? as i32,
                s.number(&s.obj(&table, "Columns", &[])?, "Count")? as i32,
            );
            for r in 1..=rows {
                for c in 1..=columns {
                    let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                    letters(s, &s.obj(&cell, "Shape", &[])?, &mut hash);
                }
            }
        }
    }
    optional(
        s,
        slide,
        &["Background", "Fill", "ForeColor"],
        "RGB",
        &mut hash,
    );
    let sequence = ["TimeLine", "MainSequence"];
    optional(s, slide, &sequence, "Count", &mut hash);
    let transition = ["SlideShowTransition"];
    optional(s, slide, &transition, "EntryEffect", &mut hash);
    let notes = s
        .path(slide, &["NotesPage", "Shapes"])
        .and_then(|shapes| s.item(&shapes, "Placeholders", 2));
    if let Ok(notes) = notes {
        optional(s, &notes, &["TextFrame", "TextRange"], "Text", &mut hash);
    }
    Ok(hash.finish())
}
