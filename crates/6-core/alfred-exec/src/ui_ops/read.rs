//! Прочитать значение и прокрутить.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, DesktopError, Detail,
    Executor, FailReason, IntentLog, Patterns, Proof, READ, READ_CHARS, SCROLL, UiOp, WebScroll,
    cancelled_before, done, fail, invoked, logged, no_hands, prepare, refuse, resolve_window,
};

pub(super) fn read_value<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let (hands, window, el) = match prepare(ex, app, name, READ, cancel) {
        Ok(x) => x,
        Err(o) => return o,
    };
    logged(ex, req, || {
        let state = match hands.read(window, &el, ex.cfg.press_deadline) {
            Ok(st) => st,
            Err(e) => return fail(&e),
        };
        // Значение поля, а у подписей и кнопок — их собственное имя.
        let text = state
            .value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(&el.name);
        let text: String = text.trim().chars().take(READ_CHARS).collect();
        if text.is_empty() {
            return ActionOutcome::Failed(FailReason::NotFound);
        }
        match crate::world::summary(&alfred_web::ForeignText::new(text)) {
            Some(s) => {
                ex.put_detail(Detail::Page(s));
                done(&ex.desktop, window, Proof::StateRead)
            }
            None => ActionOutcome::Failed(FailReason::NotFound),
        }
    })
}

/// Клавиша, которой окно прокручивается само.
pub(crate) const fn scroll_key(dir: WebScroll) -> &'static str {
    match dir {
        WebScroll::Up => "pageup",
        WebScroll::Down => "pagedown",
        WebScroll::Top => "ctrl+home",
        WebScroll::Bottom => "ctrl+end",
    }
}

pub(super) fn scroll<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: Option<&str>,
    dir: WebScroll,
    cancel: &CancelToken,
) -> ActionOutcome {
    if let Some(name) = name {
        let (hands, window, el) = match prepare(ex, app, name, SCROLL, cancel) {
            Ok(x) => x,
            Err(o) => return o,
        };
        return logged(ex, req, || {
            // Прокручиваемый контейнер крутится сам, иначе элемент показывается на экране.
            let op = if el.patterns.contains(Patterns::SCROLL) {
                UiOp::Scroll(dir)
            } else {
                UiOp::ScrollIntoView
            };
            match hands.act(window, &el, &op, ex.cfg.press_deadline) {
                Ok(a) => invoked(&ex.desktop, window, Ok(a.outcome)),
                Err(DesktopError::UiUnsupported) => refuse("элемент не прокручивается"),
                Err(e) => fail(&e),
            }
        });
    }
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let window = match resolve_window(ex, app) {
        Ok(w) => w,
        Err(o) => return o,
    };
    let key = scroll_key(dir);
    if !hands.can_send_keys(key) || ex.desktop.foreground().ok().flatten() != Some(window) {
        return refuse("окно не впереди");
    }
    if let Err(refusal) = crate::hands::vet_game(ex, window) {
        return refusal;
    }
    logged(ex, req, || match hands.send_keys(window, key) {
        Ok(()) => done(&ex.desktop, window, Proof::KeysSent),
        Err(e) => fail(&e),
    })
}
