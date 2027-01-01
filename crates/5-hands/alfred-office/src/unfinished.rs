//! Чего не хватает в последней таблице со стороны мозга: для «доделай». Только в памяти.
//!
//! Недоделанное привязано к копии своего дела (той, что под «верни как было»): дописывается
//! только та самая таблица, а не последняя, какая найдётся.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::drive::excel_backup::table_id;

/// Недоделанное одного дела.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfinished {
    /// Просьба хозяина.
    pub topic: String,
    /// Ответ мозга; оборванный: сколько успел написать.
    pub reply: String,
    /// Неверные операции, которые так и не исправлены.
    pub rejected: Vec<(usize, String)>,
    /// Ответ оборвался: остального мозг не прислал.
    pub cut: bool,
}

static SAVED: Mutex<Option<(u64, Unfinished)>> = Mutex::new(None);

fn saved() -> MutexGuard<'static, Option<(u64, Unfinished)>> {
    SAVED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Запомнить недоделанное за таблицей, которую сделало это дело. `before` — [`table_id`] до его
/// начала: если копия осталась прежней или её нет, дело до таблицы не дошло и дописывать нечего.
/// Звать, когда дело уже кончилось. `false` — не запомнено.
pub fn keep_unfinished(before: Option<u64>, what: Unfinished) -> bool {
    let id = table_id().filter(|id| Some(*id) != before);
    *saved() = id.map(|id| (id, what));
    id.is_some()
}

/// Забрать недоделанное (один раз), если с тех пор не было другого дела.
#[must_use]
pub fn take_unfinished() -> Option<Unfinished> {
    let (id, what) = saved().take()?;
    (table_id() == Some(id)).then_some(what)
}

/// Есть ли что доделывать.
#[must_use]
pub fn has_unfinished() -> bool {
    let id = saved().as_ref().map(|(id, _)| *id);
    id.is_some() && id == table_id()
}

/// Новая просьба: прежнее доделывать уже не будут.
pub fn forget_unfinished() {
    *saved() = None;
}
