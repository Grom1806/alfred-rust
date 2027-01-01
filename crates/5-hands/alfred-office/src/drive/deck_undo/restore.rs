//! Убрать построенное и вернуть изменённое.

use super::super::excel_backup::{RestoreError, find_book, keepsake};
use super::super::{Com, ComError, Res, Session, Val};
use super::{Built, Change, Snapshot, color_path, find_shape, mark, print, read, write};
use crate::ops::App;

/// Ближайший чужой для задания слайд перед `id`; 0 — `id` первый.
pub(in crate::drive) fn preceding<C: Com>(
    s: &Session<'_, C>,
    slides: &C::Obj,
    id: i32,
    own: &[i32],
) -> Res<i32> {
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(slides, "Count")? as i32;
    let mut before = 0;
    for i in 1..=count.min(500) {
        let slide = s.obj(slides, "Item", &[Val::Int(i)])?;
        #[allow(clippy::cast_possible_truncation)]
        let one = s.number(&slide, "SlideID")? as i32;
        if one == id {
            return Ok(before);
        }
        if !own.contains(&one) {
            before = one;
        }
    }
    Err(ComError::Failed("слайда нет".to_owned()))
}

/// Поставить слайд обратно за `was`.
fn move_back<C: Com>(s: &Session<'_, C>, slides: &C::Obj, slide: &C::Obj, was: i32) -> Res<()> {
    let to = if was == 0 {
        1.0
    } else {
        let anchor = s.obj(slides, "FindBySlideID", &[Val::Int(was)])?;
        let anchor = s.number(&anchor, "SlideIndex")?;
        // Стоя выше опорного, слайд при переносе освобождает место над ним.
        if anchor < s.number(slide, "SlideIndex")? {
            anchor + 1.0
        } else {
            anchor
        }
    };
    #[allow(clippy::cast_possible_truncation)]
    let to = to as i32;
    s.call(slide, "MoveTo", &[Val::Int(to)]).map(|_| ())
}

/// Вставить слайд из копии после `after`-го; возвращает его новый постоянный номер.
fn bring_back<C: Com>(
    s: &Session<'_, C>,
    slides: &C::Obj,
    copy: Option<&Snapshot>,
    id: i32,
    after: i32,
) -> Res<i32> {
    let copy = copy.ok_or_else(|| ComError::Failed("нет копии".to_owned()))?;
    let at = copy
        .order
        .iter()
        .position(|one| *one == id)
        .and_then(|i| i32::try_from(i + 1).ok())
        .ok_or_else(|| ComError::Failed("слайда нет в копии".to_owned()))?;
    let args = [
        Val::Str(copy.path.clone()),
        Val::Int(after),
        Val::Int(at),
        Val::Int(at),
    ];
    s.call(slides, "InsertFromFile", &args)?;
    // Вставка уже случилась: не прочитавшийся номер не повод вставить ещё раз.
    #[allow(clippy::cast_possible_truncation)]
    let new = s
        .obj(slides, "Item", &[Val::Int(after + 1)])
        .and_then(|slide| s.number(&slide, "SlideID"))
        .map_or(0, |n| n as i32);
    Ok(new)
}

/// Свой фон вернувшегося слайда.
fn paint<C: Com>(s: &Session<'_, C>, slide: &C::Obj, color: i32) -> Res<()> {
    s.put(slide, "FollowMasterBackground", Val::Int(0))?;
    let fill = s.path(slide, &["Background", "Fill"])?;
    s.call(&fill, "Solid", &[])?;
    s.set(&fill, &["ForeColor"], "RGB", Val::Int(color))
}

/// Номер слайда с учётом того, что вернувшиеся из копии получили новые.
fn now_of(renamed: &[(i32, i32)], id: i32) -> i32 {
    renamed.iter().rev().find(|r| r.0 == id).map_or(id, |r| r.1)
}

/// Что сделать с удалением или убранными фигурами.
fn restore_whole<C: Com>(
    s: &Session<'_, C>,
    slides: &C::Obj,
    change: &Change,
    renamed: &mut Vec<(i32, i32)>,
    copy: Option<&Snapshot>,
) -> Res<bool> {
    let id = change.slide();
    let find = |id: i32| s.obj(slides, "FindBySlideID", &[Val::Int(id)]);
    let number = |slide: &C::Obj, name: &str| {
        #[allow(clippy::cast_possible_truncation)]
        s.number(slide, name).map(|n| n as i32)
    };
    if let Change::Deleted { was, color, .. } = change {
        // Хозяин уже вернул его сам.
        if find(id).is_ok() {
            return Ok(false);
        }
        let after = if *was == 0 {
            0
        } else {
            match find(now_of(renamed, *was)) {
                Ok(anchor) => number(&anchor, "SlideIndex")?,
                Err(_) => number(slides, "Count")?,
            }
        };
        let new = bring_back(s, slides, copy, id, after)?;
        renamed.push((id, new));
        // Не покрасилось — слайд всё равно вернулся, ответ и так «частично».
        if let Some(color) = color {
            let _ = find(new).and_then(|slide| paint(s, &slide, *color));
        }
    } else if renamed.iter().any(|r| r.0 == id) {
        // Прошлый раз копия встала, а прежний слайд не убрался.
        if let Ok(old) = find(id) {
            s.delete_own_slide(&old)?;
        }
    } else {
        let old = find(id)?;
        let after = number(&old, "SlideIndex")?;
        let new = bring_back(s, slides, copy, id, after)?;
        renamed.push((id, new));
        s.delete_own_slide(&old)?;
    }
    Ok(true)
}

/// Вернуть правки в обратном порядке. Второе число — сколько не тронуто, потому что после нас
/// это меняли. Ошибка — удалённое из копии не вернулось.
fn revert<C: Com>(
    s: &Session<'_, C>,
    slides: &C::Obj,
    built: &mut Built,
    own: &[i32],
) -> Result<(usize, usize), RestoreError> {
    let (mut done, mut kept) = (0, 0);
    let find = |id: i32| s.obj(slides, "FindBySlideID", &[Val::Int(id)]);
    let changes = built.changes.clone();
    let deleted: Vec<i32> = changes
        .iter()
        .filter(|c| matches!(c, Change::Deleted { .. }))
        .map(Change::slide)
        .collect();
    // Слайды, которые вернутся из копии целиком: их прежние правки по отдельности не нужны.
    // Судим до первого возврата, пока слайды такие, какими их оставило дело.
    let mut whole = deleted.clone();
    whole.extend(built.returned.iter().map(|r| r.0));
    whole.extend(changes.iter().filter_map(|change| {
        match change {
            Change::Reshaped { slide, print: was } => find(*slide)
                .and_then(|one| print(s, &one))
                .is_ok_and(|now| now == *was)
                .then_some(*slide),
            _ => None,
        }
    }));
    for (at, change) in changes.iter().enumerate().rev() {
        // Разобранное уходит из записи: повторный «верни» начнёт с того, на чём встал.
        built.changes.truncate(at + 1);
        let id = change.slide();
        match change {
            // Удалённый позже вернётся целиком и без этого.
            Change::Reshaped { .. } if deleted.contains(&id) => continue,
            Change::Reshaped { .. } if !whole.contains(&id) => {
                kept += 1;
                continue;
            }
            Change::Deleted { .. } | Change::Reshaped { .. } => {
                if restore_whole(s, slides, change, &mut built.returned, built.copy.as_ref())
                    .map_err(|_| RestoreError::Failed)?
                {
                    done += 1;
                }
                continue;
            }
            Change::Lossy { .. } => continue,
            Change::Value { .. } | Change::Added { .. } if whole.contains(&id) => continue,
            _ => {}
        }
        let Ok(slide) = find(now_of(&built.returned, id)) else {
            continue;
        };
        let back = match change {
            Change::Value {
                shape,
                cell,
                prop,
                old,
                new,
                theme,
                ..
            } => find_shape(s, &slide, *shape)
                .and_then(|shape| match cell {
                    Some((r, c)) => {
                        let table = s.obj(&shape, "Table", &[])?;
                        let cell = s.obj(&table, "Cell", &[Val::Int(*r), Val::Int(*c)])?;
                        s.obj(&cell, "Shape", &[])
                    }
                    None => Ok(shape),
                })
                .and_then(|target| {
                    if !read(s, &target, *prop)?.same(new) {
                        return Ok(false);
                    }
                    match color_path(*prop).filter(|_| *theme > 0) {
                        Some(path) => s
                            .set(&target, path, "ObjectThemeColor", Val::Int(*theme))
                            .map(|()| true),
                        None => write(s, &target, *prop, old).map(|()| true),
                    }
                }),
            Change::Moved { was, now, .. } => {
                preceding(s, slides, now_of(&built.returned, id), own).and_then(|before| {
                    if before != now_of(&built.returned, *now) {
                        return Ok(false);
                    }
                    move_back(s, slides, &slide, now_of(&built.returned, *was)).map(|()| true)
                })
            }
            Change::Added {
                shape, mark: was, ..
            } => match find_shape(s, &slide, *shape) {
                // Хозяин уже убрал сам.
                Err(_) => continue,
                Ok(shape) => mark(s, &shape).and_then(|now| {
                    if now != *was {
                        return Ok(false);
                    }
                    s.delete_own_shape(&shape).map(|()| true)
                }),
            },
            Change::Deleted { .. } | Change::Reshaped { .. } | Change::Lossy { .. } => continue,
        };
        if back.unwrap_or(false) {
            done += 1;
        } else {
            kept += 1;
        }
    }
    built.changes.clear();
    Ok((done, kept))
}

/// Убрать построенное.
pub(in crate::drive) fn restore<C: Com>(com: &C, built: &mut Built) -> Result<bool, RestoreError> {
    let s = Session { com };
    let app = com
        .attach(App::PowerPoint.prog_id())
        .map_err(|_| RestoreError::NoDeck)?;
    let decks = s
        .obj(&app, "Presentations", &[])
        .map_err(|_| RestoreError::Failed)?;
    // Сохранённую хозяином под другим именем не найти, и она останется.
    let deck = find_book(&s, &decks, &built.name).ok_or(RestoreError::NoDeck)?;
    let slides = s
        .obj(&deck, "Slides", &[])
        .map_err(|_| RestoreError::Failed)?;
    let mine: Vec<(Option<C::Obj>, bool)> = built
        .slides
        .iter()
        .map(|(id, before)| {
            let slide = s.obj(&slides, "FindBySlideID", &[Val::Int(*id)]).ok();
            let same = slide
                .as_ref()
                .is_some_and(|one| print(&s, one).is_ok_and(|now| now == *before));
            (slide, same)
        })
        .collect();
    if built.created {
        let count = s
            .number(&slides, "Count")
            .map_err(|_| RestoreError::Failed)?;
        #[allow(clippy::cast_precision_loss)]
        let untouched =
            mine.iter().all(|m| m.1) && count.to_bits() == (mine.len() as f64).to_bits();
        if !untouched {
            return Err(RestoreError::DeckChanged);
        }
        keep_copy(&s, &deck)?;
        return s
            .discard(App::PowerPoint, &deck)
            .map(|()| true)
            .map_err(|_| RestoreError::Failed);
    }
    // Заметки и анимацию хозяина отпечаток не видит: копия до первого удаления.
    let copied = !built.changes.is_empty() || mine.iter().any(|m| m.1);
    if copied {
        keep_copy(&s, &deck)?;
    }
    let own: Vec<i32> = built.slides.iter().map(|o| o.0).collect();
    let (mut removed, mut kept) = revert(&s, &slides, built, &own)?;
    for (slide, same) in mine {
        match slide {
            Some(slide) if same => {
                s.delete_own_slide(&slide)
                    .map_err(|_| RestoreError::Failed)?;
                removed += 1;
            }
            Some(_) => kept += 1,
            // Хозяин уже удалил его сам.
            None => {}
        }
    }
    match (removed, kept) {
        (_, 0) => Ok(copied),
        (0, _) => Err(RestoreError::DeckChanged),
        _ => Err(RestoreError::SomeKept),
    }
}

/// Копия всей презентации в папку отмены; не вышла — ничего не убирать.
fn keep_copy<C: Com>(s: &Session<'_, C>, deck: &C::Obj) -> Result<(), RestoreError> {
    copy_deck(s, deck)
        .map(|_| ())
        .map_err(|_| RestoreError::Failed)
}

/// Копия презентации; возвращает её путь. Формат называется прямо: иначе программа пишет тот,
/// что выбран в ней по умолчанию, и файл с чужим расширением потом не открывается.
pub(in crate::drive) fn copy_deck<C: Com>(s: &Session<'_, C>, deck: &C::Obj) -> Res<String> {
    let macros = s
        .text(deck, "FullName")
        .is_ok_and(|name| name.to_lowercase().ends_with(".pptm"));
    // ppSaveAsOpenXMLPresentation = 24, с макросами = 25.
    let (extension, format) = if macros { ("pptm", 25) } else { ("pptx", 24) };
    let path = keepsake(extension)?;
    s.save_deck_copy(deck, &path, format)?;
    Ok(path)
}
