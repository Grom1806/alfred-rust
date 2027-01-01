//! Переключить, выбрать, раскрыть.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, DesktopError, EXPAND,
    ElementState, Executor, ExpandState, IntentLog, SELECT, TOGGLE, UiElement, UiHands, UiOp,
    WindowRef, act_and_verify, already, fail, invoked, logged, prepare, press_by_keys, refuse, vet,
};

pub(super) fn toggle<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: &str,
    on: Option<bool>,
    cancel: &CancelToken,
) -> ActionOutcome {
    let (hands, window, el) = match prepare(ex, app, name, TOGGLE, cancel) {
        Ok(x) => x,
        Err(o) => return o,
    };
    if let Err(o) = vet(req, &el) {
        return o;
    }
    let before = hands.read(window, &el, ex.cfg.press_deadline).ok();
    let was_on = before
        .as_ref()
        .and_then(|b| b.toggle)
        .map(alfred_desktop::ToggleState::is_on);
    // «Проценты» и «Пиксели» зовутся переключателем, но не включаются, а выбираются один из
    // нескольких (Paint, проба 24.12: размер холста лёг в проценты).
    let chosen = before.as_ref().and_then(|b| b.selected);
    if on.is_some() && (on == was_on || on == chosen && was_on.is_none()) {
        return already(&ex.desktop, window);
    }
    let target = on.or_else(|| was_on.map(|w| !w));
    logged(ex, req, || {
        let ok = move |st: &ElementState| match (st.toggle, target) {
            (Some(t), Some(want)) => t.is_on() == want,
            // Прежнее состояние неизвестно: хотя бы изменилось.
            (Some(t), None) => Some(t.is_on()) != was_on,
            (None, _) => false,
        };
        match act_and_verify(ex, hands, window, &el, &UiOp::Toggle(on), &ok) {
            Ok(o) => o,
            Err(DesktopError::UiUnsupported) if chosen.is_some() && on != Some(false) => {
                choose(ex, hands, window, &el)
            }
            // Нет образца переключателя: обычное нажатие, если просили перевернуть.
            Err(DesktopError::UiUnsupported) if on.is_none() => {
                match hands.act(window, &el, &UiOp::Invoke, ex.cfg.press_deadline) {
                    Ok(a) => invoked(&ex.desktop, window, Ok(a.outcome)),
                    Err(DesktopError::UiUnsupported) => press_by_keys(ex, hands, window, &el),
                    Err(e) => fail(&e),
                }
            }
            Err(DesktopError::UiUnsupported) => refuse("элемент не переключается"),
            Err(e) => fail(&e),
        }
    })
}

pub(super) fn select<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let (hands, window, el) = match prepare(ex, app, name, SELECT, cancel) {
        Ok(x) => x,
        Err(o) => return o,
    };
    if let Err(o) = vet(req, &el) {
        return o;
    }
    match hands.read(window, &el, ex.cfg.press_deadline) {
        Ok(b) if b.selected == Some(true) => return already(&ex.desktop, window),
        Err(e @ DesktopError::UiBusy) => return fail(&e),
        _ => {}
    }
    logged(ex, req, || choose(ex, hands, window, &el))
}

/// Выбрать элемент из нескольких и убедиться, что выбран он.
fn choose<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
) -> ActionOutcome {
    let ok = |st: &ElementState| st.selected == Some(true);
    match act_and_verify(ex, hands, window, el, &UiOp::Select, &ok) {
        Ok(o) => o,
        // Вкладка или пункт без образца выбора: обычное нажатие.
        Err(DesktopError::UiUnsupported) => {
            match hands.act(window, el, &UiOp::Invoke, ex.cfg.press_deadline) {
                Ok(a) => invoked(&ex.desktop, window, Ok(a.outcome)),
                Err(DesktopError::UiUnsupported) => press_by_keys(ex, hands, window, el),
                Err(e) => fail(&e),
            }
        }
        Err(e) => fail(&e),
    }
}

pub(super) fn expand<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: &str,
    open: bool,
    cancel: &CancelToken,
) -> ActionOutcome {
    let (hands, window, el) = match prepare(ex, app, name, EXPAND, cancel) {
        Ok(x) => x,
        Err(o) => return o,
    };
    if let Err(o) = vet(req, &el) {
        return o;
    }
    let state_ok = move |st: &ElementState| match st.expanded {
        Some(ExpandState::Expanded) => open,
        Some(ExpandState::Collapsed) => !open,
        _ => false,
    };
    if let Ok(b) = hands.read(window, &el, ex.cfg.press_deadline) {
        if b.expanded == Some(ExpandState::Leaf) {
            return refuse("раскрывать нечего");
        }
        if state_ok(&b) {
            return already(&ex.desktop, window);
        }
    }
    logged(ex, req, || {
        match act_and_verify(ex, hands, window, &el, &UiOp::Expand(open), &state_ok) {
            Ok(o) => o,
            Err(DesktopError::UiUnsupported) => refuse("элемент не раскрывается"),
            Err(e) => fail(&e),
        }
    })
}
