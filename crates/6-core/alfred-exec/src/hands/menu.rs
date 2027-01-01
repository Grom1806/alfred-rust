//! Пройти по меню по пути.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, Executor, FailReason,
    IntentLog, InvokeOutcome, UiElement, UiHands, UiQuery, UiRole, WindowRef, cancelled_after,
    cancelled_before, fail, invoked, no_hands, not_logged, pick, resolve_window, ui_ops,
};

/// Пункты пути: через `>` или запятую, без пустых.
pub(super) fn steps(path: &str) -> Vec<&str> {
    path.split(['>', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Ждёт пункт меню: после нажатия предыдущего меню раскрывается не мгновенно.
pub(super) fn wait_item<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    name: &str,
) -> Result<UiElement, ActionOutcome> {
    let query = UiQuery::new(name, Some(UiRole::MenuItem));
    ex.wait_look(window, || {
        let found = match hands.find(window, &query) {
            Ok(f) => f,
            Err(e) => return Some(Err(fail(&e))),
        };
        match pick(&query, found, &[UiRole::MenuItem]) {
            Err(ActionOutcome::Failed(FailReason::NotFound)) => None,
            other => Some(other),
        }
    })
    .unwrap_or(Err(ActionOutcome::Failed(FailReason::NotFound)))
}

/// Выполнить `MenuSelect`.
pub(crate) fn menu<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    path: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let steps = steps(path);
    if steps.is_empty() {
        return ActionOutcome::Failed(FailReason::NotFound);
    }
    let window = match resolve_window(ex, app) {
        Ok(w) => w,
        Err(o) => return o,
    };
    // Первый пункт ищем до записи намерения: не нашли — ничего не сделано и записывать нечего.
    let mut el = match wait_item(ex, hands, window, steps[0]) {
        Ok(el) => el,
        Err(o) => return o,
    };
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let last = steps.len() - 1;
    let mut outcome = ActionOutcome::Unknown;
    for (i, name) in steps.iter().enumerate() {
        if i > 0 {
            if cancel.is_cancelled() {
                outcome = cancelled_after();
                break;
            }
            el = match wait_item(ex, hands, window, name) {
                Ok(el) => el,
                Err(o) => {
                    outcome = o;
                    break;
                }
            };
        }
        if let Err(o) = ui_ops::vet(req, &el) {
            outcome = o;
            break;
        }
        ex.pressed.pressing(&el.name);
        let r = hands.invoke(window, &el, ex.cfg.press_deadline);
        outcome = match r {
            // Не последний пункт: меню должно было раскрыться, а вместо этого вызов завис
            // или открылся диалог. Дальше не идём: следующего пункта не будет. Нажатие уже ушло,
            // поэтому «не вышло» неправда: дело сделали бы второй раз.
            Ok(InvokeOutcome::TimedOut) if i < last => ActionOutcome::Unknown,
            Ok(InvokeOutcome::DialogOpened { .. }) if i < last => {
                ActionOutcome::Failed(FailReason::WaitingForOwner)
            }
            other => invoked(&ex.desktop, window, other),
        };
        if !outcome.is_success() {
            break;
        }
    }
    ex.log.finish(req.id, &outcome);
    outcome
}
