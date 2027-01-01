//! В игру ввода нет: ни текста, ни клавиш, ни щелчка по надписи. Игра закрывает весь экран без
//! рамки и ничего о себе не называет. Так же, во весь экран, стоят видео, показ слайдов и
//! редактор, и клавиши им нужны («пауза», выход из полного экрана), поэтому закрыто только окно
//! программы, о которой не известно ничего.

use alfred_intent::AppCatalog;

use super::typing::{BLIND, TERMINAL_EXES};
use super::{
    ActionOutcome, Clock, Desktop, Executor, FailReason, IntentLog, UiQuery, UiRole, WindowRef,
    same_program,
};
use crate::app_cmd::books;
use crate::sight_press::FEW_CONTROLS;

/// Отказ, когда окно впереди похоже на игру.
pub const GAME: &str = "окно во весь экран похоже на игру, туда ничего не ввожу";

/// Почему в это окно ничего не ввести. `None`: можно. Окну с рамкой и развёрнутому проверка
/// стоит одного вопроса к Windows.
pub(crate) fn game_refusal<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Option<&'static str> {
    match ex.desktop.fills_screen(window) {
        Ok(false) => None,
        Ok(true) => (!known(ex, window) && !speaks(ex, window)).then_some(GAME),
        Err(_) => Some(BLIND),
    }
}

/// То же для шага, который шлёт клавиши или щёлкает: готовый отказ.
pub(crate) fn vet_game<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Result<(), ActionOutcome> {
    match game_refusal(ex, window) {
        None => Ok(()),
        Some(why) => Err(ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: why.to_owned(),
        })),
    }
}

/// Знакомая ли это программа: браузер, консоль, с пакетом команд или из своего каталога.
fn known<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, window: WindowRef) -> bool {
    let exe = ex.desktop.window_exe(window).ok().flatten();
    let by_file = exe.is_some_and(|exe| {
        alfred_domain::is_browser(&exe)
            || TERMINAL_EXES.contains(&exe.to_lowercase().as_str())
            || books(ex).by_exe(&exe).is_some()
    });
    by_file
        || ex
            .desktop
            .observe(window)
            .is_ok_and(|w| AppCatalog::builtin().ids().any(|id| *id == w.app))
}

/// Называет ли программа, из чего она состоит: фокус стоит внутри окна, или у неё видны свои
/// кнопки. Показ слайдов сам молчит, но за ним стоит окно редактора.
fn speaks<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, window: WindowRef) -> bool {
    let Some(hands) = ex.hands.as_deref() else {
        return false;
    };
    if matches!(hands.focused_element(), Ok(Some(f)) if f.role != UiRole::Other) {
        return true;
    }
    let shows = |w: WindowRef| {
        hands
            .find(w, &UiQuery::new("", None))
            .is_ok_and(|all| all.iter().filter(|e| e.role.is_control()).count() >= FEW_CONTROLS)
    };
    shows(window)
        || ex.desktop.process_windows(window.pid).is_ok_and(|all| {
            all.into_iter()
                .any(|w| w != window && same_program(&ex.desktop, window, w) && shows(w))
        })
}
