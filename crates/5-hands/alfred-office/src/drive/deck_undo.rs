//! «Верни как было» для презентации. Убирается только наше и нетронутое: новую презентацию
//! закрываем без сохранения, лишь если в ней ничего не менялось, в открытой хозяином удаляем
//! только свои слайды, которые он не правил. Отмены программы из объектной модели не видно,
//! поэтому правки узнаются по отпечатку слайда.

use super::{Com, Res, Session, Val};

mod print;
mod restore;
mod shape;
mod types;
pub(super) use print::intact;
use print::{has, optional, print, stamp};
pub(super) use restore::{copy_deck, preceding, restore};
pub(super) use shape::{find_shape, lossy, mark, read, theme_of, write};
use types::color_path;
pub(super) use types::{Built, Change, Prop, Snapshot, Value};

/// Постоянные номера слайдов по порядку.
pub(super) fn order<C: Com>(s: &Session<'_, C>, slides: &C::Obj) -> Res<Vec<i32>> {
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(slides, "Count")? as i32;
    (1..=count.min(500))
        .map(|i| {
            let slide = s.obj(slides, "Item", &[Val::Int(i)])?;
            #[allow(clippy::cast_possible_truncation)]
            let id = s.number(&slide, "SlideID")? as i32;
            Ok(id)
        })
        .collect()
}

/// Запомнить построенное и изменённое. `None` — вернуть нечего или отпечаток не снялся.
pub(super) fn take<C: Com>(
    s: &Session<'_, C>,
    presentation: &C::Obj,
    created: bool,
    slides: &[C::Obj],
    mut changes: Vec<Change>,
    copy: Option<Snapshot>,
) -> Option<Built> {
    // Не снявшийся отпечаток — слайд сочтут изменённым и оставят, но журнал удалений цел.
    let slides: Vec<(i32, u64)> = slides
        .iter()
        .filter_map(|slide| {
            #[allow(clippy::cast_possible_truncation)]
            let id = s.number(slide, "SlideID").ok()? as i32;
            Some((id, print(s, slide).unwrap_or_default()))
        })
        .collect();
    // Свой слайд удаляется целиком: его правки возвращать незачем.
    changes.retain(|c| !slides.iter().any(|own| own.0 == c.slide()));
    stamp(s, presentation, &mut changes);
    let name = s.text(presentation, "FullName").ok()?;
    (!slides.is_empty() || !changes.is_empty()).then_some(Built {
        name,
        created,
        slides,
        changes,
        copy,
        returned: Vec::new(),
        texts: Vec::new(),
    })
}

/// Доделка того же дела: одно «верни как было» на оба захода. Нетронутые хозяином свои слайды
/// получают новый отпечаток — их только что правил сам Альфред.
pub(super) fn merge<C: Com>(
    s: &Session<'_, C>,
    presentation: &C::Obj,
    mut first: Built,
    then: Option<Built>,
    intact: &[i32],
) -> Built {
    if let Ok(slides) = s.obj(presentation, "Slides", &[]) {
        for (id, print_) in &mut first.slides {
            if intact.contains(id)
                && let Ok(now) = s
                    .obj(&slides, "FindBySlideID", &[Val::Int(*id)])
                    .and_then(|slide| print(s, &slide))
            {
                *print_ = now;
            }
        }
    }
    let Some(then) = then else { return first };
    if then.name != first.name {
        return then;
    }
    let own = |id: i32| first.slides.iter().any(|o| o.0 == id);
    let changes: Vec<Change> = then
        .changes
        .into_iter()
        .filter(|c| !own(c.slide()))
        .collect();
    // Прежний отпечаток слайда без фигур устарел: его только что правил сам Альфред.
    stamp(s, presentation, &mut first.changes);
    for change in changes {
        let again = matches!(change, Change::Reshaped { slide, .. }
            if first.changes.iter().any(
                |c| matches!(c, Change::Reshaped { slide: one, .. } if *one == slide)));
        if !again {
            first.changes.push(change);
        }
    }
    first.copy = first.copy.or(then.copy);
    first.slides.extend(then.slides);
    first.texts.extend(then.texts);
    first
}
