//! «Верни как было» о самом окне: где и каким оно стояло, пока его не свернули, не развернули и не
//! переставили.

use alfred_desktop::{Desktop, DesktopError, Standing};
use alfred_domain::{ActionOutcome, Evidence, FailReason, Proof, WindowRef};

use crate::open_app::fail;
use crate::settings::UndoEntry;
use crate::{Clock, Executor, IntentLog};

/// Окна и их прежние места.
pub(crate) type Places = Vec<(WindowRef, Standing)>;

/// Как окна стоят сейчас, до дела. Закрытое и нечитаемое не в счёт.
pub(crate) fn places<D: Desktop>(desktop: &D, windows: &[WindowRef]) -> Places {
    let place = |w: &WindowRef| Some((*w, desktop.standing(*w)?));
    windows.iter().filter_map(place).collect()
}

/// Дело кончилось: запомнить прежние места. Не удалось оно: только тех окон, что всё же сдвинулись.
pub(crate) fn remember<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    mut was: Places,
    outcome: &ActionOutcome,
) {
    let sure = matches!(outcome, ActionOutcome::Done { .. });
    was.retain(|(w, place)| (ex.desktop.standing(*w)).is_some_and(|now| sure || now != *place));
    if !was.is_empty() {
        ex.undo.push(UndoEntry::Windows(was));
    }
}

/// Поставить окна на прежние места. Закрытое с тех пор окно остальных не держит.
pub(crate) fn put_back<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    places: &Places,
) -> ActionOutcome {
    let mut back = None;
    for (window, was) in places {
        match ex.desktop.stand_back(*window, was) {
            Ok(()) => back = Some(*window),
            Err(DesktopError::WindowGone) => {}
            Err(e) => return fail(&e),
        }
    }
    let Some(window) = back else {
        return ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: "этого окна уже нет".to_owned(),
        });
    };
    match ex.desktop.observe(window) {
        Ok(observed) => ActionOutcome::Done {
            evidence: Evidence {
                window,
                observed,
                proof: Proof::Observed,
            },
        },
        Err(e) => fail(&e),
    }
}
