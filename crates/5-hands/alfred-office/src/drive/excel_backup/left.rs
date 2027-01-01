//! Недоделанное и таблица прошлого дела: дописывание под тот же возврат.

use super::super::{Com, ComError, Res, Session};
use super::{Added, Undo, find_book, named_sheet, print, state};
use crate::ops::{App, Op};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Операции прошлого дела, которые не выполнились: только в памяти, для «доделай».
static LEFT: Mutex<Option<(u64, Vec<Op>)>> = Mutex::new(None);

fn left() -> MutexGuard<'static, Option<(u64, Vec<Op>)>> {
    LEFT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(in crate::drive) fn current() -> Option<u64> {
    state().1.as_ref().map(|b| b.id)
}

/// Номер копии последнего дела, если это была таблица.
#[must_use]
pub fn table_id() -> Option<u64> {
    let state = state();
    let last = state.1.as_ref()?;
    (!matches!(last.undo, Undo::Deck(_))).then_some(last.id)
}

/// Запомнить недоделанное за делом, которое сейчас под «верни как было».
pub(in crate::drive) fn keep_left(ops: Vec<Op>) {
    let id = current();
    let mut left = left();
    // Дописывание того же дела (починка по сверке) не теряет прежний остаток.
    match (left.as_mut(), id) {
        (Some((kept, old)), Some(id)) if *kept == id => old.extend(ops),
        _ => *left = id.filter(|_| !ops.is_empty()).map(|id| (id, ops)),
    }
}

/// Забрать недоделанное последнего дела с таблицей (один раз).
#[must_use]
pub fn take_left() -> Vec<Op> {
    let saved = left().take();
    saved
        .filter(|(id, _)| Some(*id) == current())
        .map_or_else(Vec::new, |(_, ops)| ops)
}

/// Есть ли что дописать.
#[must_use]
pub fn has_left() -> bool {
    let id = left().as_ref().map(|(id, _)| *id);
    id.is_some() && id == current()
}

/// Хозяин попросил другое: недоделанное больше не нужно.
pub fn forget_left() {
    *left() = None;
}

/// Таблица прошлого дела для дописывания.
pub(in crate::drive) struct Target<O> {
    pub(in crate::drive) app: O,
    pub(in crate::drive) book: O,
    pub(in crate::drive) sheet: O,
    pub(in crate::drive) id: u64,
    /// Это таблица хозяина, а не своя новая книга.
    pub(in crate::drive) owner: bool,
}

/// То же, что [`target`], и вывести этот лист вперёд.
pub(in crate::drive) fn target<C: Com>(s: &Session<'_, C>) -> Res<Target<C::Obj>> {
    let found = locate(s)?;
    s.call(&found.book, "Activate", &[])?;
    s.call(&found.sheet, "Activate", &[])?;
    Ok(found)
}

/// Найти ту же книгу и лист и убедиться, что после Альфреда их не меняли.
pub(in crate::drive) fn locate<C: Com>(s: &Session<'_, C>) -> Res<Target<C::Obj>> {
    let no = || ComError::Failed("доделать нечего или таблицу уже меняли".to_owned());
    let backup = state().1.clone().ok_or_else(no)?;
    let (name, tab) = backup.undo.place().ok_or_else(no)?;
    let owner = matches!(backup.undo, Undo::Table { .. });
    let app = s.com.attach(App::Excel.prog_id())?;
    let books = s.obj(&app, "Workbooks", &[])?;
    let book = find_book(s, &books, name).ok_or_else(no)?;
    let sheet = named_sheet(s, &book, tab)?;
    if print(s, &sheet)? != backup.after {
        return Err(no());
    }
    Ok(Target {
        app,
        book,
        sheet,
        id: backup.id,
        owner,
    })
}

/// Дописано: то же «верни как было» теперь сверяется с новым видом листа.
pub(in crate::drive) fn update<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    id: u64,
    more: &Added,
) -> Res<()> {
    let after = print(s, sheet)?;
    let mut state = state();
    if let Some(backup) = state.1.as_mut().filter(|b| b.id == id) {
        backup.after = after;
        if let Undo::Table { added, .. } = &mut backup.undo {
            added.merge(more);
        }
    }
    Ok(())
}
