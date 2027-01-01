//! Записать значение: клавиши, поле ввода, раздел с прокруткой, ввод с Enter.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, DesktopError, ElementState,
    Executor, ExpandState, FailReason, IntentLog, InvokeOutcome, Patterns, Proof, Reversibility,
    Seen, TEXTLIKE, UiElement, UiHands, UiOp, UiQuery, UiRole, VALUE, Verified, Waiting, WindowRef,
    command_risk, done, fail, logged, normalize, prepare, read_back, refuse, resolve_window,
    verdict, verify,
};
use alfred_desktop::one_break;

/// Действительно ли в фокусе именно элемент `el` (сверка по `runtime_id`). Не прочиталось —
/// `false`: лучше не набирать, чем стереть чужой документ. У программы, которая рисует поля сама,
/// номера нет или один у многих, и личность это место: там верим полю ввода в этой рамке (пароль
/// таким полем не считается).
pub(super) fn focus_is(hands: &dyn UiHands, el: &UiElement) -> bool {
    let here = || el.rect.is_some_and(|r| hands.input_focused_within(r));
    match hands.focused_runtime_id() {
        Ok(Some(id)) => id == el.runtime_id || el.runtime_id.starts_with(&id) && here(),
        Ok(None) => !el.numbered() && here(),
        Err(_) => false,
    }
}

/// Запись значения без образца: фокус, выделить всё, набрать. Только в окне впереди.
pub(super) fn set_value_by_keys<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    text: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if !hands.can_send_keys("ctrl+a") || ex.desktop.foreground().ok().flatten() != Some(window) {
        return refuse("поле не принимает значение");
    }
    if let Err(e) = hands.act(window, el, &UiOp::Focus, ex.cfg.press_deadline) {
        // Поле, которому фокус не ставится, берут щелчком: путь человека.
        if e == DesktopError::UiUnsupported && clickable(el) {
            return type_and_enter(ex, hands, window, el, text, cancel);
        }
        return fail(&e);
    }
    // Фокус не на нашем поле — «выделить всё» и набор стёрли бы чужой документ.
    if !focus_is(hands, el) {
        return refuse("фокус не на нужном поле");
    }
    if let Err(e) = hands.send_keys(window, "ctrl+a") {
        return fail(&e);
    }
    if let Some(why) = crate::hands::typing_refusal(ex, window, text, false) {
        return refuse(why);
    }
    if let Err(e) = crate::hands::type_into(ex, window, text) {
        return fail(&e);
    }
    match read_back(ex, text, cancel) {
        Seen::Present => done(&ex.desktop, window, Proof::ValueRead),
        Seen::Missing => ActionOutcome::Failed(FailReason::Timeout),
        Seen::Unreadable => done(&ex.desktop, window, Proof::Typed),
    }
}

/// Клавиша, закрепляющая значение поля: см. [`commit_field`]; `None` — поле её не требует.
pub(super) fn commit_key(el: &UiElement) -> Option<&'static str> {
    let one_line = el
        .rect
        .is_some_and(|r| !r.is_empty() && r.bottom - r.top <= LINE_MAX_PX);
    match el.role {
        UiRole::Number | UiRole::Other
            if el.patterns != Patterns::ALL && el.patterns.intersects(Patterns::VALUE) =>
        {
            Some("enter")
        }
        UiRole::Edit if one_line => Some("tab"),
        _ => None,
    }
}

/// Закрепить значение однострочного поля: счётчик ленты (число с образцом значения) берёт
/// `Enter`, поле панели (`Edit` не выше строки) и всякое поле диалога берёт `Tab`: он закрепляет
/// значение и не нажимает кнопку по умолчанию («Печать» после «Числа копий»). Многострочные поля и
/// документы не трогаются: в них
/// эти клавиши стали бы текстом. Только в окне впереди.
pub(super) fn commit_field<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
) {
    let Some(mut key) = commit_key(el) else {
        return;
    };
    if key == "enter" && crate::hands::asks(&ex.desktop, hands) {
        key = "tab";
    }
    if hands.can_send_keys(key)
        && ex.desktop.foreground().ok().flatten() == Some(window)
        && hands
            .act(window, el, &UiOp::Focus, ex.cfg.press_deadline)
            .is_ok()
    {
        let _ = hands.send_keys(window, key);
    }
}

/// Однострочное поле набором: фокус, выделить всё, набрать, `Tab`, прочитать заново. Единицы
/// программа может привести к своим («2 cm» станет `0.79"`): число сошлось с единицами — крепкое
/// доказательство, иначе слабое; вернулось прежнее значение — исход неясен. `None` — клавиши недоступны, пойдёт запись образцом.
pub(super) fn typed_field<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    text: &str,
) -> Option<ActionOutcome> {
    if !hands.can_send_keys("ctrl+a")
        || !hands.can_send_keys("tab")
        || ex.desktop.foreground().ok().flatten() != Some(window)
    {
        return None;
    }
    if let Err(e) = hands.act(window, el, &UiOp::Focus, ex.cfg.press_deadline) {
        // Фокус не ставится: пойдёт запись образцом, а без него щелчок в поле.
        return (e != DesktopError::UiUnsupported).then(|| fail(&e));
    }
    // Фокус не на нашем поле или не читается: ничего не набираем, пойдёт запись образцом.
    if !focus_is(hands, el) {
        return None;
    }
    let before = hands
        .read(window, el, ex.cfg.press_deadline)
        .ok()
        .and_then(|st| st.value);
    if let Err(e) = hands.send_keys(window, "ctrl+a") {
        return Some(fail(&e));
    }
    if let Some(why) = crate::hands::typing_refusal(ex, window, text, false) {
        return Some(refuse(why));
    }
    if let Err(e) = crate::hands::type_into(ex, window, text) {
        return Some(fail(&e));
    }
    if let Err(e) = hands.send_keys(window, "tab") {
        return Some(fail(&e));
    }
    let want = text.to_owned();
    let same = move |st: &ElementState| {
        st.value
            .as_deref()
            .is_some_and(|v| crate::resolve::same_value(v, &want))
    };
    let proof = match hands.read(window, el, ex.cfg.press_deadline) {
        Ok(st) if same(&st) => Proof::StateRead,
        // После `Tab` в поле прежнее значение: программа новое не приняла.
        Ok(st)
            if st.value == before
                && before
                    .as_deref()
                    .is_some_and(|v| crate::resolve::surely_differs(v, text)) =>
        {
            return Some(ActionOutcome::Unknown);
        }
        _ => Proof::Typed,
    };
    Some(done(&ex.desktop, window, proof))
}

/// Выше этого поле не однострочное, пикселей.
pub(crate) const LINE_MAX_PX: i32 = 40;

/// Годится ли элемент в заголовок раздела: кнопка или узел дерева, либо любой элемент, который
/// сам сообщает образец раскрытия.
pub(super) fn header_like(e: &UiElement) -> bool {
    matches!(e.role, UiRole::Button | UiRole::TreeItem)
        || (e.patterns != Patterns::ALL && e.patterns.intersects(Patterns::EXPAND))
}

/// Раскрыть свёрнутый раздел панели, в котором должно быть поле `name` («Horizontal position» в
/// разделе «Position»): заголовок, чьё имя — одно из слов подписи поля.
///
/// Заголовок выбирается по тому, что он свёрнут (образец раскрытия читается заново), а не по
/// месту последнего использованного элемента: после набора заголовка слайда опорой остаётся
/// сам слайд, и столбец панели с ней не совпадает. Опора лишь уточняет выбор среди нескольких
/// свёрнутых. Заголовок без читаемого состояния берётся по-старому: только в столбце опоры.
/// Кнопки с опасным словом никогда.
pub(super) fn reveal_section<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: Option<&AppId>,
    name: &str,
    cancel: &CancelToken,
) -> Option<()> {
    let hands = ex.hands.as_deref()?;
    let window = resolve_window(ex, app).ok()?;
    let full = normalize(name);
    if cancel.is_cancelled() || !full.contains(' ') {
        return None;
    }
    let anchor = ex.anchor.get();
    let column = |e: &UiElement| match (anchor, e.rect) {
        (Some(a), Some(r)) => r.left < a.right && r.right > a.left,
        _ => false,
    };
    for word in full.split(' ') {
        // Слово подписи может совпасть с кнопкой, которая стирает или отправляет.
        if command_risk(word) != Reversibility::Reversible {
            continue;
        }
        let found = hands.find(window, &UiQuery::new(word, None)).ok()?;
        // (свёрнут точно, элемент): состояние читается один раз на кандидата.
        let mut heads: Vec<(bool, UiElement)> = found
            .into_iter()
            .filter(|e| e.enabled && *normalize(&e.name) == *word && header_like(e))
            .filter_map(|e| {
                let st = hands.read(window, &e, ex.cfg.press_deadline).ok();
                match st.and_then(|s| s.expanded) {
                    Some(ExpandState::Collapsed) => Some((true, e)),
                    // Раскрытый или без раскрытия: поле не здесь.
                    Some(_) => None,
                    None => column(&e).then_some((false, e)),
                }
            })
            .collect();
        heads.sort_by_key(|(sure, e)| {
            let near = match (anchor, e.rect) {
                (Some(a), Some(r)) => crate::resolve::gap2(a, r),
                _ => 0,
            };
            (!*sure, !column(e), near, e.rect.map(|r| (r.top, r.left)))
        });
        if let Some((_, h)) = heads.into_iter().next() {
            let open = hands.act(window, &h, &UiOp::Expand(true), ex.cfg.press_deadline);
            return match open {
                // Срок вышел: раскрытие ещё идёт, второе нажатие закрыло бы раздел обратно.
                Ok(a) => {
                    matches!(a.outcome, InvokeOutcome::Done | InvokeOutcome::TimedOut).then_some(())
                }
                // Образца раскрытия нет: обычное нажатие, но только по кнопке или узлу дерева.
                Err(_) if matches!(h.role, UiRole::Button | UiRole::TreeItem) => hands
                    .invoke(window, &h, ex.cfg.press_deadline)
                    .ok()
                    .map(|_| ()),
                Err(_) => None,
            };
        }
    }
    None
}

/// Текст в контейнер без образца значения: фокус и набор (без «выделить всё»: оно выделило бы
/// соседние элементы макета). Только в окне впереди.
pub(super) fn type_into<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    (window, el): (WindowRef, &UiElement),
    text: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if ex.desktop.foreground().ok().flatten() != Some(window) {
        return refuse("поле не принимает значение");
    }
    // Действие по умолчанию контейнера (щелчок в него) переносит выбор на него; одного фокуса
    // мало: выбранным остаётся прежний элемент макета, и текст ушёл бы в него.
    let _ = hands.act(window, el, &UiOp::Invoke, ex.cfg.press_deadline);
    if let Err(e) = hands.act(window, el, &UiOp::Focus, ex.cfg.press_deadline) {
        return fail(&e);
    }
    if let Some(why) = crate::hands::typing_refusal(ex, window, text, false) {
        return refuse(why);
    }
    // Прежнее тут не выделяется: повтор лёг бы второй копией рядом с первой.
    if let Some(known) = ex.sent_before(req, window, text, cancel) {
        return known;
    }
    match crate::hands::type_into(ex, window, text) {
        Err(e) => fail(&e),
        Ok(()) => ex.sent(req, window, text, cancel),
    }
}

pub(super) fn set_value<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    name: &str,
    text: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if let Some(o) = super::mine_instead(ex, req, Some((app, name)), text, cancel) {
        return o;
    }
    if let Some(o) = super::cell::write(ex, req, app, (name, text), cancel) {
        return o;
    }
    // До поиска: пока он идёт, хозяин мог переключиться.
    let waiting = resolve_window(ex, app).ok().map(|w| Waiting::new(ex, w));
    let (hands, window, el) = match prepare(ex, app, name, VALUE, cancel) {
        Ok(x) => x,
        // Поле спрятано в свёрнутом разделе панели: раздел раскрывается, поле ищется заново.
        Err(ActionOutcome::Failed(FailReason::NotFound))
            if reveal_section(ex, app, name, cancel).is_some() =>
        {
            let deadline = ex.clock.now().saturating_add(ex.cfg.menu_wait);
            loop {
                match prepare(ex, app, name, VALUE, cancel) {
                    Err(ActionOutcome::Failed(FailReason::NotFound))
                        if ex.clock.now() < deadline =>
                    {
                        ex.clock.sleep(ex.cfg.poll_every);
                    }
                    Ok(x) => break x,
                    // Не «не найдено»: его повторили бы, и второе нажатие закрыло бы раздел.
                    Err(ActionOutcome::Failed(FailReason::NotFound)) => {
                        return ActionOutcome::Failed(FailReason::Timeout);
                    }
                    Err(o) => return o,
                }
            }
        }
        // Поля с образцом значения нет: контейнер текста с этим именем получает текст набором.
        Err(first @ ActionOutcome::Failed(FailReason::NotFound)) => {
            if let Ok((hands, window, el)) = prepare(ex, app, name, TEXTLIKE, cancel) {
                let place = (window, &el);
                return logged(ex, req, || type_into(ex, req, hands, place, text, cancel));
            }
            // Поля ещё нет: диалог открывается не сразу. Ждём и ищем уже в нём.
            let Some(waiting) = waiting.filter(|_| !ex.aim.nothing_new()) else {
                return first;
            };
            let seen = ex.wait_more(waiting.began, || {
                let there = waiting.window(ex, app);
                match there.and_then(|_| prepare(ex, app, name, VALUE, cancel)) {
                    Err(ActionOutcome::Failed(FailReason::NotFound)) => None,
                    other => Some(other),
                }
            });
            match seen {
                Some(Ok(x)) => x,
                Some(Err(o)) => return o,
                None => return first,
            }
        }
        Err(o) => return o,
    };
    logged(ex, req, || {
        // Поля Windows отдают перевод строки как `\r\n`, а Блокнот и Word как `\r`.
        let want = one_break(text);
        let ok = move |st: &ElementState| {
            st.value
                .as_deref()
                .is_some_and(|v| crate::resolve::same_value(&one_break(v), &want))
        };
        // Поле панели принимает записанное образцом значение, но не закрепляет его: набор
        // с клавиатуры и `Tab` идут тем же путём, что у человека.
        if el.role == UiRole::Edit
            && commit_key(&el).is_some()
            && let Some(o) = typed_field(ex, hands, window, &el, text)
        {
            return o;
        }
        match hands.act(
            window,
            &el,
            &UiOp::SetValue(text.into()),
            ex.cfg.press_deadline,
        ) {
            Ok(acted) => {
                // Счётчик на ленте или панели свойств принимает значение только по Enter.
                commit_field(ex, hands, window, &el);
                let v = match (acted.outcome, &acted.state.value) {
                    (InvokeOutcome::Done, Some(_)) => {
                        verify(ex, hands, window, &el, &acted.state, &ok)
                    }
                    _ => Verified::Unknown,
                };
                verdict(&ex.desktop, window, acted.outcome, &v)
            }
            Err(DesktopError::UiUnsupported) => {
                set_value_by_keys(ex, hands, window, &el, text, cancel)
            }
            Err(DesktopError::ValueRefused) => type_and_enter(ex, hands, window, &el, text, cancel),
            Err(e) => fail(&e),
        }
    })
}

/// Поле ввода с рамкой: в него можно щёлкнуть.
pub(crate) fn clickable(el: &UiElement) -> bool {
    matches!(el.role, UiRole::Edit | UiRole::ComboBox) && el.rect.is_some_and(|r| !r.is_empty())
}

/// Сколько раз ждём, пока фокус после щелчка дойдёт до поля.
pub(crate) const CLICK_POLLS: u32 = 5;

/// Фокус на самом поле `el`: по `runtime_id`, а у составного поля (список с полем ввода) фокус
/// берёт его внутреннее поле с той же подписью.
pub(crate) fn focus_on(hands: &dyn UiHands, el: &UiElement) -> bool {
    if focus_is(hands, el) {
        return true;
    }
    let name = normalize(&el.name);
    !name.is_empty()
        && hands.focused_element().ok().flatten().is_some_and(|f| {
            matches!(f.role, UiRole::Edit | UiRole::ComboBox) && normalize(&f.name) == name
        })
}

/// Поле, которое не принимает значение напрямую (адрес ячейки, строка поиска): путь человека —
/// фокус, выделить всё, набрать, `Enter`. Перед каждым шагом окно то же и фокус на этом поле.
/// `Enter` получает только поле со списком. Простое поле и всякое поле в диалоге берут `Tab`:
/// `Enter` отправил бы сообщение или нажал бы кнопку по умолчанию. Там, где `Enter`
/// отправляет или стал бы переводом строки, не набирается ничего.
pub(super) fn type_and_enter<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    text: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let tall = el.role == UiRole::Edit
        && el
            .rect
            .is_some_and(|r| !r.is_empty() && r.bottom - r.top > LINE_MAX_PX);
    if tall || el.role == UiRole::Document || text.contains(['\n', '\r']) {
        return fail(&DesktopError::ValueRefused);
    }
    let front = || ex.desktop.foreground().ok().flatten() == Some(window);
    if !hands.can_send_keys("ctrl+a") || !hands.can_send_keys("enter") || !front() {
        return fail(&DesktopError::ValueRefused);
    }
    // До набора: иначе отказ оставил бы набранное в поле переписки.
    if !crate::hands::asks(&ex.desktop, hands)
        && let Err(o) = crate::key::vet_enter(ex, hands, window)
    {
        return o;
    }
    // Рамка, в которую щёлкнули: внутренний элемент поля тоже считается нашим фокусом.
    let mut clicked = None;
    if let Err(e) = hands.act(window, el, &UiOp::Focus, ex.cfg.press_deadline) {
        if e != DesktopError::UiUnsupported || !clickable(el) {
            return fail(&e);
        }
        if let Err(e) = hands.click_field(window, el, &|| cancel.is_cancelled()) {
            return fail(&e);
        }
        clicked = el.rect;
        for _ in 0..CLICK_POLLS {
            if clicked.is_some_and(|r| hands.input_focused_within(r)) {
                break;
            }
            ex.clock.sleep(ex.cfg.poll_every);
        }
    }
    // Почему дальше нельзя: фокус ушёл (набор стёр бы чужое), пароль, консоль.
    let blocked = || {
        if cancel.is_cancelled() {
            Some("остановлено")
        } else if clicked.map_or_else(|| focus_on(hands, el), |r| hands.input_focused_within(r)) {
            crate::hands::typing_refusal(ex, window, text, false)
        } else {
            Some("фокус не на нужном поле")
        }
    };
    if let Some(why) = blocked() {
        return refuse(why);
    }
    if let Err(e) = hands.send_keys(window, "ctrl+a") {
        return fail(&e);
    }
    if let Some(why) = blocked() {
        return refuse(why);
    }
    if let Err(e) = crate::hands::type_into(ex, window, text) {
        return fail(&e);
    }
    if let Some(why) = blocked() {
        return refuse(why);
    }
    // Простое поле может оказаться строкой незнакомой переписки: ему, как и везде, `Tab`.
    let key = if el.role == UiRole::Edit || crate::hands::asks(&ex.desktop, hands) {
        "tab"
    } else if let Err(o) = crate::key::vet_enter(ex, hands, window) {
        return o;
    } else {
        "enter"
    };
    // Проверки читали окно: перед самой клавишей всё сверяется ещё раз.
    if let Some(why) = blocked() {
        return refuse(why);
    }
    if let Err(e) = hands.send_keys(window, key) {
        return fail(&e);
    }
    let want = text.to_owned();
    let ok = move |st: &ElementState| {
        st.value
            .as_deref()
            .is_some_and(|v| crate::resolve::same_value(v, &want))
    };
    // Значения у поля нет вовсе: прочитать нечем, это слабое доказательство, а не промах.
    let readable = hands
        .read(window, el, ex.cfg.press_deadline)
        .is_ok_and(|st| st.value.is_some());
    if !readable {
        return done(&ex.desktop, window, Proof::Typed);
    }
    match verify(ex, hands, window, el, &ElementState::default(), &ok) {
        Verified::Yes => done(&ex.desktop, window, Proof::StateRead),
        // Поле могло привести значение к своему виду или ещё применяет: не «ошибка».
        Verified::No => ActionOutcome::Unknown,
        Verified::Unknown => done(&ex.desktop, window, Proof::Typed),
    }
}
