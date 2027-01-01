//! Проверка итога: состояние читается заново, ожидание, нажатие клавишами.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, DesktopError, ElementState,
    Executor, IntentLog, InvokeOutcome, Proof, UiElement, UiHands, UiOp, Want, WindowRef,
    cancelled_before, done, fail, locate, no_hands, not_logged, refuse, resolve_window,
};

/// Ждёт, пока состояние элемента станет таким, как нужно. Первый ответ действия часто уже
/// верный: тогда лишнего чтения нет.
pub(super) enum Verified {
    Yes,
    No,
    /// Прочитать нельзя (элемент исчез вместе с окном или диалогом).
    Unknown,
}

pub(super) fn verify<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    first: &ElementState,
    ok: &dyn Fn(&ElementState) -> bool,
) -> Verified {
    if ok(first) {
        return Verified::Yes;
    }
    // Многие программы применяют переключение не сразу: ждём с запасом, а занятое окно
    // ещё дольше, до общего предела. Поспешное «не вышло» хозяин повторит и вернёт всё назад.
    let start = ex.clock.now();
    let calm = start.saturating_add(ex.cfg.verify_wait * 3);
    let cap = start.saturating_add(ex.cfg.verify_wait * 10);
    loop {
        match hands.read(window, el, ex.cfg.press_deadline) {
            Ok(st) if ok(&st) => return Verified::Yes,
            Ok(_) => {}
            Err(_) => return Verified::Unknown,
        }
        let now = ex.clock.now();
        if now >= cap || (now >= calm && !busy(&ex.desktop, window)) {
            return Verified::No;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Окно отвечает медленно или не отвечает вовсе: оно ещё может применить действие.
pub(crate) fn busy<D: Desktop>(desktop: &D, window: WindowRef) -> bool {
    desktop
        .responsiveness(window)
        .is_ok_and(|r| r.hung || r.latency_ms >= BUSY_MS)
}

/// С какой задержки ответа окно считается занятым.
pub(super) const BUSY_MS: u64 = 100;

/// Итог по проверке: `Yes` — крепкое доказательство, `No` — состояние так и не поменялось
/// («не уверен», а не «ошибка»: программа могла ещё не применить, и повтор вернул бы назад),
/// `Unknown` — вызов прошёл, но прочитать нечем (слабое доказательство).
pub(super) fn verdict<D: Desktop>(
    desktop: &D,
    window: WindowRef,
    acted: InvokeOutcome,
    v: &Verified,
) -> ActionOutcome {
    match (acted, v) {
        (InvokeOutcome::TimedOut, _) => done(desktop, window, Proof::Dispatched),
        (InvokeOutcome::DialogOpened { .. }, _) => done(desktop, window, Proof::DialogOpened),
        (InvokeOutcome::Done, Verified::Yes) => done(desktop, window, Proof::StateRead),
        (InvokeOutcome::Done, Verified::Unknown) => done(desktop, window, Proof::Invoked),
        (InvokeOutcome::Done, Verified::No) => ActionOutcome::Unknown,
    }
}

/// Нажатие клавишей для элемента без образцов: фокус на элемент и `Enter`. Только если окно уже
/// впереди (клавиши идут в окно впереди) и руки умеют клавиши.
pub(crate) fn press_by_keys<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
) -> ActionOutcome {
    if !hands.can_send_keys("enter") || ex.desktop.foreground().ok().flatten() != Some(window) {
        return refuse("у элемента нет нужного действия");
    }
    let focus = hands.act(window, el, &UiOp::Focus, ex.cfg.press_deadline);
    if let Err(e) = focus {
        return fail(&e);
    }
    match hands.send_keys(window, "enter") {
        Ok(()) => done(&ex.desktop, window, Proof::KeysSent),
        Err(e) => fail(&e),
    }
}

/// Общая часть: руки, окно, элемент. Отмена и ошибки возвращаются готовым итогом.
pub(super) fn prepare<'a, D: Desktop, C: Clock, L: IntentLog>(
    ex: &'a Executor<D, C, L>,
    app: Option<&AppId>,
    name: &str,
    want: Want,
    cancel: &CancelToken,
) -> Result<(&'a dyn UiHands, WindowRef, UiElement), ActionOutcome> {
    if cancel.is_cancelled() {
        return Err(cancelled_before());
    }
    let hands = ex.hands.as_deref().ok_or_else(no_hands)?;
    let window = resolve_window(ex, app)?;
    let el = locate(ex, hands, app, window, name, want, true)?;
    if cancel.is_cancelled() {
        return Err(cancelled_before());
    }
    Ok((hands, window, el))
}

/// Выполнить действие над элементом: `op`, затем чтение состояния и проверка `ok`.
/// `Unsupported` от рук отдаётся вызывающему, чтобы он выбрал запасной путь.
pub(super) fn act_and_verify<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    op: &UiOp,
    ok: &dyn Fn(&ElementState) -> bool,
) -> Result<ActionOutcome, DesktopError> {
    let acted = hands.act(window, el, op, ex.cfg.press_deadline)?;
    let v = if acted.outcome == InvokeOutcome::Done {
        verify(ex, hands, window, el, &acted.state, ok)
    } else {
        Verified::Unknown
    };
    Ok(verdict(&ex.desktop, window, acted.outcome, &v))
}

/// Записать итог в журнал вокруг действия, меняющего состояние.
pub(super) fn logged<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    call: impl FnOnce() -> ActionOutcome,
) -> ActionOutcome {
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = call();
    ex.log.finish(req.id, &outcome);
    outcome
}
