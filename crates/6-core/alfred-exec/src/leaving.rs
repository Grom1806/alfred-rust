//! Выход: дело, которое нельзя бросить на полпути, держит процесс, пока не кончится. Ожидания
//! (окно не открылось, страница грузится) бросаются сразу.

use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_domain::ActionKind;

/// Начатые дела всех исполнителей процесса: разговор и долгие дела идут в своих потоках.
static STARTED: Gate = Gate::new();

/// Альфред закрывается: новых дел не начинать.
pub fn leave() {
    STARTED.lock().leaving = true;
}

/// Идёт ли дело, которое нельзя оборвать: файл хозяина ещё пишется или кнопка мыши ещё нажата.
pub fn unfinished() -> bool {
    STARTED.lock().held > 0
}

/// Начать дело. `None`: Альфред закрывается.
pub(crate) fn begin(kind: &ActionKind) -> Option<Started<'static>> {
    STARTED.begin(kind)
}

#[derive(Default)]
struct Count {
    held: usize,
    leaving: bool,
}

struct Gate(Mutex<Count>);

impl Gate {
    const fn new() -> Self {
        Self(Mutex::new(Count {
            held: 0,
            leaving: false,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Count> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, kind: &ActionKind) -> Option<Started<'_>> {
        let mut count = self.lock();
        if count.leaving {
            return None;
        }
        let holds = !only_waits(kind);
        count.held += usize::from(holds);
        Some(Started { gate: self, holds })
    }
}

/// Идущее дело; кончается вместе с этим значением.
pub(crate) struct Started<'a> {
    gate: &'a Gate,
    holds: bool,
}

impl Drop for Started<'_> {
    fn drop(&mut self) {
        self.gate.lock().held -= usize::from(self.holds);
    }
}

/// Дело только ждёт или читает: брошенное, оно ничего хозяину не портит.
const fn only_waits(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. }
            | ActionKind::CloseApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::LookImage
            | ActionKind::ReadValue { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::OpenResult { .. }
            | ActionKind::ReadPage
            | ActionKind::WebBack
            | ActionKind::WebScroll { .. }
            | ActionKind::UseBrowser { .. }
            | ActionKind::WebTab { .. }
            | ActionKind::FindOnPage { .. }
            | ActionKind::FindFile { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::AskFolder { .. }
            | ActionKind::FindPackage { .. }
            | ActionKind::FindInstalled { .. }
            | ActionKind::Recall { .. }
            | ActionKind::Wait { .. }
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use alfred_domain::AppId;

    #[test]
    fn a_begun_write_holds_the_exit_and_a_wait_for_a_window_does_not() {
        let gate = Gate::new();
        let app = AppId::new("notepad").unwrap();
        let open = gate.begin(&ActionKind::OpenApp { app });
        assert!(open.is_some());
        assert_eq!(gate.lock().held, 0);
        let write = gate.begin(&ActionKind::UndoLast);
        gate.lock().leaving = true;
        assert_eq!(gate.lock().held, 1);
        assert!(gate.begin(&ActionKind::UndoLast).is_none());
        drop(write);
        assert_eq!(gate.lock().held, 0);
    }
}
