//! Универсальные руки: переключить, выбрать, раскрыть, записать значение, прочитать, прокрутить.
//! Работают в любом окне, где программа отдаёт дерево UI Automation (браузеры, редакторы кода,
//! видеоредакторы), и не зависят от того, какие образцы у какого элемента есть: нужный выбирается
//! по самому элементу, а когда образца нет, остаётся клавиатура (только если окно уже впереди).
//!
//! Правила:
//! - итог не «вызов прошёл», а «состояние прочитано заново и совпало» ([`Proof::StateRead`]);
//! - уже так, как просили, значит `AlreadyDone`, и ничего не нажимается;
//! - прочитанное из программы чужой текст: он уходит в [`Detail::Page`] (только для голоса),
//!   в журнал и в мозг не попадает.

use crate::journal::not_logged;
use alfred_desktop::{
    Desktop, DesktopError, ElementState, ExpandState, InvokeOutcome, Patterns, UiElement, UiHands,
    UiOp, UiQuery, UiRole, normalize,
};
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Proof, RISKY_FOUND, Reversibility,
    WebScroll, WindowRef, command_risk, found_risk,
};
use alfred_fuzzy::Matcher;
use alfred_lessons::concept::{Lexicon, known};

use crate::hands::{
    Seen, Waiting, cancelled_before, done, invoked, no_hands, pick_by, read_back, resolve_window,
};
use crate::open_app::fail;
use crate::services::Detail;
use crate::{CancelToken, Clock, Executor, IntentLog};

mod cell;
mod locate;
mod mine;
mod ops;
mod read;

pub(crate) use read::scroll_key;
mod value;
mod verify;

pub(crate) use self::cell::{Cell, here};
pub(crate) use self::locate::{PRESS, READ, Want, locate, print_vet, risky, vet, vet_name};
pub(crate) use self::mine::mine_instead;
pub(crate) use self::value::{CLICK_POLLS, LINE_MAX_PX, clickable, focus_on};
pub(crate) use self::verify::{busy, press_by_keys};
use self::{
    locate::{EXPAND, READ_CHARS, SCROLL, SELECT, TEXTLIKE, TOGGLE, VALUE, already, refuse},
    ops::{expand, select, toggle},
    read::{read_value, scroll},
    value::set_value,
    verify::{Verified, act_and_verify, logged, prepare, verdict, verify},
};

/// Список элементов окна одного вида (вкладки, пункты списка): имена и доступность, без нажатий.
/// Имена чужие (названия вкладок и писем), поэтому наружу выходят только вызывающему коду,
/// который сам решает, что показать.
///
/// # Errors
/// Ошибка рук: окна нет, руки недоступны.
pub fn list_elements(
    hands: &dyn UiHands,
    window: WindowRef,
    role: UiRole,
) -> Result<Vec<UiElement>, DesktopError> {
    hands.find(window, &UiQuery::new("", Some(role)))
}

/// Контекстное меню элемента: фокус на нём и `Shift+F10`. У меню нет образца UI Automation,
/// поэтому только клавиатура и только в окне, которое уже впереди.
///
/// # Errors
/// [`DesktopError::Refused`], если окно не впереди или руки не умеют клавиши; иначе ошибка рук.
pub fn open_context_menu<D: Desktop>(
    desktop: &D,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    deadline: std::time::Duration,
) -> Result<(), DesktopError> {
    if !hands.can_send_keys("shift+f10") || desktop.foreground().ok().flatten() != Some(window) {
        return Err(DesktopError::Refused("окно не впереди"));
    }
    hands.act(window, el, &UiOp::Focus, deadline)?;
    hands.send_keys(window, "shift+f10")
}

/// Выполнить одно из универсальных действий над элементом.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    // Подробность прошлого действия к этому не относится.
    drop(ex.take_detail());
    match &req.kind {
        ActionKind::Toggle { app, target, on } => {
            toggle(ex, req, app.as_ref(), target.as_str(), *on, cancel)
        }
        ActionKind::Select { app, target } => {
            select(ex, req, app.as_ref(), target.as_str(), cancel)
        }
        ActionKind::Expand { app, target, open } => {
            expand(ex, req, app.as_ref(), target.as_str(), *open, cancel)
        }
        ActionKind::SetValue { app, spec } => set_value(
            ex,
            req,
            app.as_ref(),
            spec.target.as_str(),
            spec.text.as_str(),
            cancel,
        ),
        ActionKind::ReadValue { app, target } => {
            read_value(ex, req, app.as_ref(), target.as_str(), cancel)
        }
        ActionKind::Scroll { app, target, dir } => scroll(
            ex,
            req,
            app.as_ref(),
            target.as_ref().map(alfred_domain::Target::as_str),
            *dir,
            cancel,
        ),
        _ => ActionOutcome::Unknown,
    }
}
