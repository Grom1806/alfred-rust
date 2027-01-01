//! «Верни как было» для таблицы хозяина.
//!
//! Правки через объектную модель стирают в Excel отмену, поэтому до первой правки книга
//! сохраняется копией (`SaveCopyAs`, файл хозяина не трогается) в свою папку. Копия
//! одна: следующее дело или выход из Альфреда её удаляют. Возврат не затирает поздние правки
//! хозяина: лист, изменившийся после Альфреда, не перезаписывается.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{Com, ComError, Res, Session, deck_undo};

mod files;
mod left;
mod print;
mod restore;
mod types;
pub(crate) use files::copy_extension;
#[cfg(test)]
pub(super) use files::lock_path;
pub(crate) use files::own_keepsakes;
pub(super) use files::{folder, keepsake};
pub use files::{forget, forget_keepsakes, sweep};
use files::{hold_lock, own_prefix, put_aside};
pub(super) use left::{Target, current, keep_left, locate, target, update};
pub use left::{forget_left, has_left, table_id, take_left};
pub(super) use print::{area, mark, mix, print};
use print::{cell, formulas, number_formats, referenced};
use restore::MAX_PRINTED;
pub(crate) use restore::find_book;
pub(super) use restore::named_sheet;
pub use restore::{restore, restore_trace};
pub(super) use types::{Added, Area, Kept, Pending, Step};
use types::{Backup, Undo};

/// Почему вернуть не вышло. Текст идёт хозяину.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RestoreError {
    /// Копии уже нет.
    #[error("копия таблицы уже удалена")]
    Gone,
    /// Книгу закрыли или лист переименовали.
    #[error("этой таблицы сейчас нет среди открытых")]
    NoBook,
    /// Лист меняли после Альфреда.
    #[error("таблицу меняли после меня, не перезаписываю")]
    Changed,
    /// Программа не ответила.
    #[error("не вышло вернуть таблицу, копия осталась")]
    Failed,
    /// Презентацию закрыли или сохранили под другим именем.
    #[error("этой презентации сейчас нет среди открытых")]
    NoDeck,
    /// Слайды меняли после Альфреда.
    #[error("презентацию меняли после меня, не трогаю")]
    DeckChanged,
    /// Часть слайдов правили, и они остались.
    #[error("убрал не всё: слайды, которые вы меняли, остались")]
    SomeKept,
    /// Вернулось всё, кроме сложного оформления.
    #[error("вернул не всё: оформление внутри надписей или заливки могло остаться новым")]
    Partly,
    /// Вернулось всё, кроме снятого отбора.
    #[error("вернул всё, кроме отбора строк: поставьте его заново")]
    Unfiltered,
    /// Копию листа меняли после Альфреда, она осталась.
    #[error("таблицу вернул, а копию листа вы меняли, она осталась")]
    CopyKept,
}

static STATE: Mutex<(u64, Option<Backup>)> = Mutex::new((0, None));

fn state() -> MutexGuard<'static, (u64, Option<Backup>)> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Снята ли копия под нынешнее дело (её ещё не забрали в «верни как было»).
#[must_use]
pub fn has_fresh() -> bool {
    state().1.as_ref().is_some_and(|b| !b.offered)
}

/// Просили всё на одну страницу, а таблица длинная: вписана только по ширине.
#[must_use]
pub fn width_only() -> bool {
    state().1.as_ref().is_some_and(|b| {
        !b.offered && matches!(&b.undo, Undo::Table { added, .. } if added.width_only)
    })
}

/// Имя нового листа в нынешнем деле было занято, и лист назван иначе.
#[must_use]
pub fn other_name() -> bool {
    state().1.as_ref().is_some_and(|b| {
        !b.offered && matches!(&b.undo, Undo::Table { added, .. } if added.other_name)
    })
}

/// Книга нынешнего дела открыта только для чтения: сохранить её можно лишь под другим именем.
#[must_use]
pub fn read_only() -> bool {
    state().1.as_ref().is_some_and(|b| {
        !b.offered && matches!(&b.undo, Undo::Table { added, .. } if added.read_only)
    })
}

/// Номер только что снятой копии: по нему ход заводит свой «верни как было». Отдаётся один раз.
#[must_use]
pub fn take_fresh() -> Option<u64> {
    let mut state = state();
    let backup = state.1.as_mut().filter(|b| !b.offered)?;
    backup.offered = true;
    Some(backup.id)
}

/// Листы, которые сделало последнее дело, и их метки.
pub(super) fn made_sheets() -> Vec<(String, u64)> {
    match state().1.as_ref().map(|b| &b.undo) {
        Some(Undo::Table { added, .. }) => added.copies.clone(),
        _ => Vec::new(),
    }
}

/// Что показать файлом после дела: правленый лист, единственный новый или всю книгу, если новых
/// листов несколько.
pub(crate) fn job_sheets<C: Com>(s: &Session<'_, C>, book: &C::Obj) -> Res<C::Obj> {
    let target = locate(s)?;
    // Снимок этого дела мог не лечь, и запомнено прошлое: его лист лёг бы в файл под именем этой книги.
    if s.text(&target.book, "FullName")? != s.text(book, "FullName")? {
        return Err(ComError::Failed("запомнена другая книга".to_owned()));
    }
    let made = made_sheets();
    match made.as_slice() {
        [] => Ok(target.sheet),
        [(name, _)] => named_sheet(s, book, name),
        _ => Ok(book.clone()),
    }
}

/// Сохранить копию книги до первой правки. Не вышло — лист не трогаем.
pub(super) fn save<C: Com>(s: &Session<'_, C>, book: &C::Obj, sheet: &C::Obj) -> Res<Pending> {
    let full = s.text(book, "FullName")?;
    let name = s.text(sheet, "Name")?;
    let before = area(s, sheet)?;
    forget();
    let folder = folder();
    std::fs::create_dir_all(&folder).map_err(|_| ComError::Failed("нет папки копии".to_owned()))?;
    hold_lock();
    let extension = copy_extension(s, book);
    // Имя своё: две книги с одним именем Excel вместе не открывает.
    let path = folder.join(format!("{}{extension}", own_prefix()));
    s.save_copy(book, &path.to_string_lossy())?;
    Ok(Pending {
        path,
        book: full,
        sheet: name,
        formats: number_formats(s, sheet, before)?,
        before,
    })
}

/// Работа сделана: запомнить, каким лист остался.
pub(super) fn keep<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    taken: Pending,
    added: Added,
) -> Res<()> {
    let after = print(s, sheet)?;
    remember(Undo::Table { taken, added }, after);
    Ok(())
}

/// Задание построило таблицу в своей новой книге.
pub(super) fn keep_new<C: Com>(s: &Session<'_, C>, book: &C::Obj, sheet: &C::Obj) -> Res<()> {
    let undo = Undo::NewBook {
        book: s.text(book, "FullName")?,
        sheet: s.text(sheet, "Name")?,
        sheets: s.number(&s.obj(book, "Worksheets", &[])?, "Count")?,
    };
    let after = print(s, sheet)?;
    forget();
    remember(undo, after);
    Ok(())
}

fn remember(undo: Undo, after: u64) {
    let mut state = state();
    state.0 += 1;
    let id = state.0;
    state.1 = Some(Backup {
        id,
        offered: false,
        undo,
        after,
    });
}

/// Задание построило слайды.
pub(super) fn keep_deck(built: deck_undo::Built) {
    forget();
    remember(Undo::Deck(built), 0);
}

/// Построенное, если прошлым делом была презентация.
pub(super) fn deck() -> Option<deck_undo::Built> {
    match &state().1.as_ref()?.undo {
        Undo::Deck(built) => Some(built.clone()),
        _ => None,
    }
}

/// Тексты слайдов, если прошлым делом была презентация.
pub(super) fn deck_texts() -> Option<Vec<String>> {
    match &state().1.as_ref()?.undo {
        Undo::Deck(built) => Some(built.texts.clone()),
        _ => None,
    }
}
