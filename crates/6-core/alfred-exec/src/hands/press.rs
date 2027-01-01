//! Нажать элемент: по сочетанию, по частям пути, по пути меню.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, Executor, FailReason,
    IntentLog, Patterns, Proof, UiElement, UiHands, UiOp, UiQuery, UiRole, Via, Waiting, WindowRef,
    cancelled_after, cancelled_before, done, fail, found_risk, invoke_proved, invoked, no_hands,
    normalize, not_logged, pick_by, resolve_window, ui_ops,
};

/// Нажатие горячей клавишей из карты программы. `None` — этого пути нет, нажимать по-обычному:
/// карты нет, клавиши у узла нет, руки их не умеют или окно не впереди.
///
/// Фокус не меняем (его меняет только явное «переключись на …»): клавиши идут в окно впереди,
/// поэтому, если нужное окно не впереди, путь отдаётся нажатию через UI Automation, которому
/// фокус не нужен.
pub(super) fn press_by_shortcut<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    app: Option<&AppId>,
    window: WindowRef,
    target: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let maps = ex.maps.as_ref()?;
    let owner_app = match app {
        Some(a) => a.clone(),
        None => ex.desktop.observe(window).ok()?.app,
    };
    let chord = maps.shortcut(&owner_app, target, ex.clock.now())?;
    if !hands.can_send_keys(&chord) || ex.desktop.foreground().ok().flatten() != Some(window) {
        return None;
    }
    if let Err(o) = crate::question::vet(ex, req, hands, window, target) {
        return Some(o);
    }
    if cancel.is_cancelled() {
        return Some(cancelled_before());
    }
    if let Err(e) = ex.log.begin(req) {
        return Some(not_logged(&e));
    }
    let outcome = match hands.send_keys(window, &chord) {
        Ok(()) => done(&ex.desktop, window, Proof::KeysSent),
        Err(e) => fail(&e),
    };
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

/// Нажать по пути из подписей: вкладка выбирается, список раскрывается, последний нажимается.
/// Подпись, которую нажать нельзя (группа ленты), пропускается.
pub(super) fn press_segments<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    app: Option<&AppId>,
    window: WindowRef,
    target: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let parts: Vec<&str> = target.split(" > ").map(str::trim).collect();
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let mut outcome = ActionOutcome::Failed(FailReason::NotFound);
    let mut pressed = false;
    for (i, part) in parts.iter().enumerate() {
        if cancel.is_cancelled() {
            outcome = cancelled_after();
            break;
        }
        let last = i + 1 == parts.len();
        // «Шрифт» посреди пути это группа ленты, а не список шрифтов в ней: раскрывать его незачем.
        let want = if last {
            ui_ops::PRESS
        } else {
            ui_ops::Want {
                named: None,
                ..ui_ops::PRESS
            }
        };
        // Раскрытое прошлым шагом появляется не сразу.
        let deadline = ex.clock.now().saturating_add(ex.cfg.menu_wait);
        // Пока ждём, ищется только по имени: поиск по звучанию перебирает все элементы окна,
        // и на каждом шаге ожидания это дороже самого ожидания. Он идёт в начале и в конце.
        let mut sounds_like = true;
        let found = loop {
            let again = ex.clock.now() < deadline;
            match ui_ops::locate(ex, hands, app, window, part, want, sounds_like) {
                Err(ActionOutcome::Failed(FailReason::NotFound)) if last && again => {
                    ex.clock.sleep(ex.cfg.poll_every);
                    sounds_like = ex.clock.now() >= deadline;
                }
                other => break other,
            }
        };
        let el = match found {
            Ok(el) => el,
            Err(ActionOutcome::Failed(FailReason::NotFound)) if !last => continue,
            Err(o) => {
                outcome = o;
                break;
            }
        };
        let allowed = ui_ops::vet_name(req, &el)
            .and_then(|()| crate::question::vet(ex, req, hands, window, &el.name))
            .and_then(|()| crate::key::vet_print(ex, req, &el));
        if let Err(o) = allowed {
            outcome = o;
            break;
        }
        let step = if last {
            invoke_proved(ex, hands, window, &el)
        } else {
            let op = if el.role == UiRole::Tab {
                Some(UiOp::Select)
            } else if el.patterns != Patterns::ALL && el.patterns.intersects(Patterns::EXPAND) {
                Some(UiOp::Expand(true))
            } else {
                None
            };
            let done_step = match &op {
                Some(op) => hands
                    .act(window, &el, op, ex.cfg.press_deadline)
                    .map(|_| ()),
                None => hands.invoke(window, &el, ex.cfg.press_deadline).map(|_| ()),
            };
            match done_step {
                Ok(()) => {
                    pressed |= op.is_none();
                    continue;
                }
                Err(e) => fail(&e),
            }
        };
        outcome = step;
        break;
    }
    // Кнопка посреди пути уже нажата: «не нашёл» повторило бы весь путь и нажало её снова.
    if pressed && outcome == ActionOutcome::Failed(FailReason::NotFound) {
        outcome = ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: "начал, но следующего шага в окне не нашёл".to_owned(),
        });
    }
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Что сказать, когда окно прочитано не целиком и нужного не нашлось.
pub(crate) const PARTIAL: &str =
    "окно слишком большое, прочитал не всё: такой кнопки не нашёл, но она может быть";

/// «Не нашёл» честно: если окно прочитано не целиком, это не значит, что кнопки нет.
pub(super) fn not_found(hands: &dyn UiHands, window: WindowRef) -> ActionOutcome {
    ActionOutcome::Failed(if hands.partial(window) {
        FailReason::LaunchFailed {
            detail: PARTIAL.to_owned(),
        }
    } else {
        FailReason::NotFound
    })
}

/// Выполнить `Press`.
pub(crate) fn press<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    target: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let mut window = match resolve_window(ex, app) {
        Ok(w) => w,
        Err(o) => return o,
    };
    // Путь по ленте «Вставка > Фигуры > Прямоугольник»: по шагам, названия групп пропускаются.
    if target.contains(" > ") {
        return press_segments(ex, req, hands, app, window, target, cancel);
    }
    // Самый быстрый путь: у кнопки в карте программы есть горячая клавиша.
    if let Some(done) = press_by_shortcut(ex, req, hands, app, window, target, cancel) {
        return done;
    }
    // Прямо по `AutomationId` из карты, затем по подстроке, затем нечётко (см. `ui_ops::locate`).
    // Пункта нет в окне, но карта знает, где он спрятан (меню, вкладка): идём по её пути.
    let look = |w, by_sound| ui_ops::locate(ex, hands, app, w, target, ui_ops::PRESS, by_sound);
    let not_there = |o: &ActionOutcome| *o == ActionOutcome::Failed(FailReason::NotFound);
    // До поиска: окно, открывшееся, пока он идёт, уже новое.
    let waiting = Waiting::new(ex, window);
    let named = |o| match o {
        Err(o) if not_there(&o) => super::same_label::find(ex, req, hands, window, target).ok_or(o),
        found => found,
    };
    let el = match named(look(window, true)) {
        Ok(el) => el,
        Err(o) if not_there(&o) => {
            if let Some(o) = press_by_path(ex, req, hands, app, window, target, cancel) {
                return o;
            }
            // Диалог и вкладка, которую программа показывает только к месту (диаграмма, таблица),
            // появляются не сразу: ждём их, как пункт раскрытого меню. Поиск по звучанию
            // перебирает всё окно, поэтому он только в начале и в конце ожидания.
            // Мозг видел это окно, и ничего с тех пор не делалось: ждать нечего, он посмотрит сам.
            let seen = if ex.aim.nothing_new() {
                Some(Err(o))
            } else {
                ex.wait_more(window, || {
                    if cancel.is_cancelled() {
                        return Some(Err(cancelled_before()));
                    }
                    match waiting
                        .window(ex, app)
                        .and_then(|w| Ok((w, look(w, false)?)))
                    {
                        Err(o) if not_there(&o) => None,
                        other => Some(other),
                    }
                })
            };
            let last = || {
                let w = waiting.window(ex, app)?;
                Ok((w, look(w, true)?))
            };
            match seen.unwrap_or_else(last) {
                Ok((now, el)) => {
                    window = now;
                    el
                }
                Err(o) if not_there(&o) => {
                    // В игре по снимку не жмём, и мозг на него зря не смотрит.
                    let allowed = crate::question::vet(ex, req, hands, window, target)
                        .and_then(|()| super::vet_game(ex, window));
                    if let Err(o) = allowed {
                        return o;
                    }
                    // Лестница без мыши: надпись на снимке и элемент под ней, затем картинка и
                    // элемент под её точкой, и только если элемента нет, мышь по надписи.
                    let found = crate::sight_press::locate(ex, req, hands, window, target, cancel);
                    let by_label = found.as_ref().and_then(|f| {
                        crate::look_press::press_at(ex, req, hands, window, f.point, &f.elements)
                    });
                    return by_label
                        .or_else(|| {
                            crate::look_press::press(ex, req, hands, window, target, cancel)
                        })
                        .or_else(|| {
                            found.as_ref().and_then(|f| {
                                crate::sight_press::mouse(ex, req, hands, window, f, cancel)
                            })
                        })
                        .inspect(|_| ex.sighted.store(true, std::sync::atomic::Ordering::Relaxed))
                        .unwrap_or_else(|| not_found(hands, window));
                }
                Err(o) => return o,
            }
        }
        Err(o) => return o,
    };
    let allowed = ui_ops::vet_name(req, &el)
        .and_then(|()| super::same_label::not_wider(target, &el.name))
        .and_then(|()| crate::question::vet(ex, req, hands, window, &el.name));
    if let Err(o) = allowed {
        return o;
    }
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if let Err(o) = crate::key::vet_print(ex, req, &el) {
        return o;
    }
    // Намерение пишем до нажатия: сбой после этой строки оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = invoke_proved(ex, hands, window, &el);
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Найти шаг пути в окне: по `AutomationId`, иначе по имени и виду; ждёт, пока раскрытое
/// меню или вкладка покажет пункт.
pub(super) fn wait_step<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    step: &crate::map_cache::Step,
) -> Result<UiElement, ActionOutcome> {
    let query = UiQuery::new(&step.name, Some(step.role));
    let mut last = Err(ActionOutcome::Failed(FailReason::NotFound));
    let found = ex.wait_look(window, || {
        if let Some(id) = step.auto_id.as_deref()
            && let Ok(Some(el)) = hands.find_by_id(window, id)
            && el.enabled
            && normalize(&el.name) == *query.name
        {
            return Some(Ok(el));
        }
        let found = match hands.find(window, &query) {
            Ok(f) => f,
            Err(e) => return Some(Err(fail(&e))),
        };
        match pick_by(&query, found, |e| e.role == step.role) {
            Err(ActionOutcome::Failed(FailReason::NotFound)) => {
                last = Err(ActionOutcome::Failed(FailReason::NotFound));
                None
            }
            other => Some(other),
        }
    });
    found.unwrap_or(last)
}

/// Нажатие по пути из карты программы: раскрыть меню или выбрать вкладку (образцами, без
/// `Invoke`), затем нажать сам пункт. Сначала горячая клавиша пункта, если она известна.
/// `None` — карта пути не знает (или он неоднозначен): обычное «не найдено».
pub(super) fn press_by_path<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    app: Option<&AppId>,
    window: WindowRef,
    target: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let maps = ex.maps.as_ref()?;
    let owner_app = match app {
        Some(a) => a.clone(),
        None => ex.desktop.observe(window).ok()?.app,
    };
    let path = maps.path(&owner_app, target, ex.clock.now())?;
    let (last, ancestors) = path.steps.split_last()?;
    // Путь найден по похожему имени: сверяем до первого раскрытия и до горячей клавиши.
    if found_risk(&last.name, false) > req.kind.reversibility() {
        return Some(ui_ops::risky());
    }
    if cancel.is_cancelled() {
        return Some(cancelled_before());
    }
    if let Err(e) = ex.log.begin(req) {
        return Some(not_logged(&e));
    }
    // Горячая клавиша быстрее любого пути, но только окну впереди.
    if let Some(chord) = path.shortcut.as_deref()
        && hands.can_send_keys(chord)
        && ex.desktop.foreground().ok().flatten() == Some(window)
        && hands.send_keys(window, chord).is_ok()
    {
        let outcome = done(&ex.desktop, window, Proof::KeysSent);
        ex.log.finish(req.id, &outcome);
        return Some(outcome);
    }
    // Раскрытое по дороге: на неудаче сворачиваем обратно, чтобы не оставить меню открытым.
    let mut opened: Vec<UiElement> = Vec::new();
    let mut outcome = ActionOutcome::Unknown;
    let mut failed = false;
    let mut chain = ancestors.iter().chain(std::iter::once(last)).peekable();
    while let Some(step) = chain.next() {
        if cancel.is_cancelled() {
            outcome = cancelled_after();
            failed = true;
            break;
        }
        let el = match wait_step(ex, hands, window, step) {
            Ok(el) => el,
            Err(o) => {
                outcome = o;
                failed = true;
                break;
            }
        };
        let Some(next) = chain.peek() else {
            ex.pressed.pressing(&el.name);
            outcome = invoked(
                &ex.desktop,
                window,
                hands.invoke(window, &el, ex.cfg.press_deadline),
            );
            failed = !outcome.is_success();
            break;
        };
        let op = match next.via {
            Via::Expand => Some(UiOp::Expand(true)),
            Via::Select => Some(UiOp::Select),
            Via::Direct => None,
        };
        let Some(op) = op else { continue };
        match hands.act(window, &el, &op, ex.cfg.press_deadline) {
            Ok(_) if op == UiOp::Select => {}
            Ok(_) => opened.push(el),
            Err(e) => {
                outcome = fail(&e);
                failed = true;
                break;
            }
        }
    }
    if failed {
        for el in opened.iter().rev() {
            let _ = hands.act(window, el, &UiOp::Expand(false), ex.cfg.press_deadline);
        }
    }
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}
