//! Клавиша в окне впереди: ячейка, выделение, жирный, своё сочетание программы.
//!
//! Условия те же, что у набора текста. `Enter` сверх того может нажать кнопку или отправить
//! сообщение, поэтому перед ним окно проверяется, как подпись кнопки перед нажатием: похоже на
//! отправку, удаление или оплату — отказ, и хозяин называет кнопку сам. Пробел нажимает кнопку, на
//! которой стоит фокус.
//!
//! Свои сочетания программ ([`PlanKey::is_own`]) идут только в известную рабочую программу, которая
//! ни о чём не спрашивает. Что закрыто в какой программе, знает `alfred_app_maps::key_closed`.

use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, FailReason, Origin, PlanKey, Proof, Reversibility, TurnId,
    WindowRef, found_risk, submits,
};

use crate::hands::{
    asks, cancelled_before, done, exe_refusal, no_hands, resolve_window, typing_refusal,
};
use crate::journal::not_logged;
use crate::open_app::fail;
use crate::ui_ops::risky;
use crate::{CancelToken, Clock, Executor, IntentLog};

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Окно печати. Само по себе ничего не печатает, но следующий `Enter` там нажал бы «Печать».
const PRINT: &str = "ctrl+p";

fn lock(m: &Mutex<Option<TurnId>>) -> MutexGuard<'_, Option<TurnId>> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Печатает хозяин: мозг доводит до окна печати.
pub(crate) const PRINT_YOURSELF: &str = "кнопку «Печать» нажмите сами";

/// Сколько кнопок «Печать» мозг нажимает за просьбу: на ленте и в самом окне печати.
const PRINTS: usize = 2;

/// Чем в браузере заменить букву или своё сочетание: сайт понимает их по-своему.
const IN_BROWSER: &str = "в браузере такие клавиши не нажимаю: пауза и перемотка это set player, громкость set volume, вкладки tab switch, поиск на странице find_on_page, остальное press или click по имени";

/// `Ctrl+1`…`Ctrl+9`: в браузере только показывает вкладку по счёту.
fn shows_tab(key: PlanKey) -> bool {
    let digit = key.as_str().strip_prefix("ctrl+");
    digit.is_some_and(|d| d.len() == 1 && ("1"..="9").contains(&d))
}

/// Клавиша, которая в этом окне сделала бы не то, что обещает её имя.
fn not_here<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    key: PlanKey,
    turn: TurnId,
) -> Option<&'static str> {
    if key.as_str().ends_with("f5") {
        // В браузере это «обновить страницу»: набранное в форме пропало бы, поэтому только по
        // слову хозяина.
        let works = ex.desktop.observe(window).is_ok_and(|w| {
            alfred_app_maps::f5_shows_slides(w.app.as_str())
                || (ex.refresh && key.as_str() == "f5" && alfred_domain::is_browser(w.app.as_str()))
        });
        let works = works || own_place(ex, window).is_ok();
        if !works {
            return Some("здесь она делает другое");
        }
    }
    // Не узнать, чьё окно: набор ниже откажет сам.
    if let Ok(Some(exe)) = ex.desktop.window_exe(window)
        && let Some(why) = alfred_app_maps::key_closed(&exe, key.as_str())
    {
        return Some(why);
    }
    // Печатает хозяин: принтер, копии и бумага его.
    (key.is_enter() && *lock(&ex.printing) == Some(turn)).then_some(PRINT_YOURSELF)
}

/// Место для своих сочетаний программы: известная рабочая программа, не консоль. Ошибка: почему нет.
fn own_place<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Result<(), &'static str> {
    const COMMON_ONLY: &str = "в этой программе только общие клавиши, нажмите кнопку по имени";
    let app = ex.desktop.observe(window).ok().map(|w| w.app);
    let exe = ex.desktop.window_exe(window).ok().flatten();
    let works = |name: Option<&str>| name.is_some_and(alfred_app_maps::own_keys_fit);
    if !works(app.as_ref().map(AppId::as_str))
        || !works(exe.as_deref())
        || !matches!(ex.desktop.installed(window), Ok(true))
    {
        return Err(COMMON_ONLY);
    }
    // Консоль: `Ctrl+D` там закрывает работу хозяина.
    exe_refusal(exe.as_deref(), false, "", false).map_or(Ok(()), Err)
}

/// `Delete` и `Backspace` правят текст и ячейку. На выбранном файле, письме или ветке дерева те же
/// клавиши удаляют его.
fn delete_refusal(hands: &dyn UiHands) -> Result<Option<&'static str>, ActionOutcome> {
    let focus = hands.focused_element().map_err(|e| fail(&e))?;
    let text = focus.is_some_and(|f| matches!(f.role, UiRole::Edit | UiRole::Document));
    let there = text || hands.focused_is_cell().map_err(|e| fail(&e))?;
    Ok((!there).then_some("курсор не в тексте и не в ячейке: здесь она удалила бы что-то целиком"))
}

/// Стоит ли фокус на кнопке, которая отправляет, удаляет, печатает или платит.
fn on_risky_button(hands: &dyn UiHands) -> Result<bool, ActionOutcome> {
    let focus = hands.focused_element().map_err(|e| fail(&e))?;
    Ok(focus.is_some_and(|f| {
        matches!(
            f.role,
            UiRole::Button | UiRole::MenuItem | UiRole::Hyperlink
        ) && (found_risk(&f.name, false) != Reversibility::Reversible || prints(&f.name))
    }))
}

/// Отказы, которые зависят от самой клавиши.
fn vet<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    key: PlanKey,
    his_word: bool,
) -> Result<(), ActionOutcome> {
    if key.is_own() && crate::tab_close::is_browser(&ex.desktop, window) {
        // Пробел в браузере останавливает видео и листает страницу. По слову хозяина он там к месту:
        // на кнопке, которая отправляет или платит, откажет проверка ниже.
        if !(shows_tab(key) || key.is_space() && his_word) {
            return Err(refuse(IN_BROWSER));
        }
    } else if key.is_own() {
        own_place(ex, window).map_err(refuse)?;
        // В открытом меню буква выбирает пункт, не называя его: «Удалить» нажалось бы молча.
        let in_menu = |f: alfred_desktop::Focused| f.role == UiRole::MenuItem;
        if key.as_str().len() == 1
            && hands
                .focused_element()
                .is_ok_and(|f| f.is_some_and(in_menu))
        {
            return Err(refuse("открыто меню, нажмите пункт по имени"));
        }
    }
    if alfred_app_maps::deletes(key.as_str())
        && let Some(why) = delete_refusal(hands)?
    {
        return Err(refuse(why));
    }
    if key.is_enter() {
        return vet_enter(ex, hands, window);
    }
    if key.is_space() && on_risky_button(hands)? {
        return Err(risky());
    }
    Ok(())
}

/// Кнопка печати целым словом: «Предварительный просмотр печати» сюда не подходит.
pub(crate) fn prints(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    ["печать", "печатать", "напечатать", "print", "drucken"].contains(&name.as_str())
}

/// Просит ли хозяин напечатать на принтере. «Напечатай» это набор текста, а «как распечатать» вопрос.
///
/// Условие («если готово», «когда сохранишь») решает мозг, а «не» отказывает от печати, только если
/// стоит прямо перед ней: «распечатай договор, а не черновик» её просит.
fn asks_print(told: &str) -> bool {
    const PRINT: &[&str] = &["распечатай", "распечатайте", "drucke", "ausdrucken"];
    const PUT_OUT: &[&str] = &["отправь", "выведи", "пусти"];
    let said = words(told);
    let has = |list: &[&str]| said.iter().any(|w| list.contains(&&**w));
    let paper = has(PRINT)
        || has(PUT_OUT) && has(&["печать", "принтер"])
        || said.first().is_some_and(|w| w == "print");
    let denied = said.windows(2).any(|w| {
        ["не", "not", "nicht"].contains(&&*w[0]) && [PRINT, PUT_OUT].concat().contains(&&*w[1])
    });
    paper && !denied
}

/// Можно ли мозгу нажать эту кнопку. «Печать» только по слову хозяина и каждую один раз за просьбу:
/// вторая копия уже лишняя бумага. Кнопка на ленте и кнопка в окне печати это две разные.
pub(crate) fn vet_print<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    el: &UiElement,
) -> Result<(), ActionOutcome> {
    let Err(refused) = crate::ui_ops::print_vet(req, el) else {
        return Ok(());
    };
    if !ex.told.as_ref().is_some_and(|(told, _)| asks_print(told)) {
        return Err(refused);
    }
    let mut printed = ex.printed.lock().unwrap_or_else(PoisonError::into_inner);
    if printed.contains(&el.runtime_id) || printed.len() >= PRINTS {
        return Err(refuse("«Печать» уже нажата, вторую копию не печатаю"));
    }
    printed.push(el.runtime_id.clone());
    Ok(())
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Строка поиска или адреса, а не поле формы.
pub(crate) fn is_search(role: UiRole, name: &str) -> bool {
    const FIRST: &[&str] = &["поиск", "найти", "искать", "search", "suche", "suchen"];
    const BAR: &[&str] = &["строка поиска", "search bar", "suchleiste"];
    let low = name.to_lowercase();
    matches!(role, UiRole::Edit | UiRole::ComboBox)
        && (words(&low).first().is_some_and(|w| FIRST.contains(&&**w))
            || BAR.iter().any(|b| low.contains(b)))
}

/// Стоит ли курсор в строке поиска или адреса браузера и сказал ли хозяин сам всё, что в ней
/// набрано: слова с чужого экрана так никуда не уходят.
fn searches<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> bool {
    let Some((told, _)) = &ex.told else {
        return false;
    };
    let said = words(told);
    crate::tab_close::is_browser(&ex.desktop, window)
        && matches!(hands.focused_element(), Ok(Some(f)) if is_search(f.role, &f.name))
        && matches!(hands.focused_value(), Ok(Some(typed))
            if !typed.trim().is_empty() && words(&typed).iter().all(|w| said.contains(w)))
}

/// Хозяин выбрал «отправка: сам», попросил отправить или написать, и впереди переписка.
fn sends_itself<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    app: &str,
    exe: Option<&str>,
) -> bool {
    const SEND: &[&str] = &["отправ", "напиш", "ответь", "send", "reply"];
    let chat = |name: &str| {
        crate::screen::app_guards(Some(name)).is_some_and(|g| g == [alfred_domain::Guard::Chats])
    };
    ex.safety.of(alfred_domain::Guard::Send) == alfred_domain::Stand::Own
        && ex.told.as_ref().is_some_and(|(told, _)| {
            words(told)
                .iter()
                .any(|w| SEND.iter().any(|s| w.starts_with(s)))
        })
        && chat(app)
        && exe.is_some_and(chat)
        // Курсор в поле, а не на ссылке из письма.
        && matches!(hands.focused_element(), Ok(Some(f))
            if matches!(f.role, UiRole::Edit | UiRole::ComboBox | UiRole::Document))
}

/// Может ли `Enter` здесь отправить, удалить или оплатить.
pub(crate) fn vet_enter<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<(), ActionOutcome> {
    // Строка поиска в браузере: `Enter` ищет, а не отправляет.
    if searches(ex, hands, window) {
        return Ok(());
    }
    // Переписка, почта, браузер, банк, Проводник: там `Enter` отправляет или запускает.
    let app = ex.desktop.observe(window).map_err(|e| fail(&e))?.app;
    let exe = ex.desktop.window_exe(window).ok().flatten();
    if sends_itself(ex, hands, app.as_str(), exe.as_deref()) {
        return Ok(());
    }
    if alfred_app_maps::enter_sends(app.as_str())
        || exe.is_none_or(|e| alfred_app_maps::enter_sends(&e))
    {
        return Err(risky());
    }
    // Курсор в самом документе: там это новая строка, какие бы кнопки ни стояли вокруг.
    let focus = hands.focused_element().map_err(|e| fail(&e))?;
    if focus.is_some_and(|f| f.role == UiRole::Document) {
        return Ok(());
    }
    // Клетка таблицы: `Enter` закрепляет её, кнопок листа он не нажимает.
    if crate::ui_ops::here(hands).is_some() {
        return Ok(());
    }
    if on_risky_button(hands)? {
        return Err(risky());
    }
    // Кнопку по умолчанию программа не называет: в обычном окне хватает отправки или оплаты
    // («Удалить» на ленте от `Enter` не нажимается). Вопросы строже: `hands::question_refusal`.
    let buttons = hands
        .find(window, &UiQuery::new("", Some(UiRole::Button)))
        .map_err(|e| fail(&e))?;
    if buttons
        .iter()
        .any(|b| b.enabled && (submits(&b.name) || prints(&b.name)))
    {
        Err(risky())
    } else {
        Ok(())
    }
}

pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    key: PlanKey,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let window = match resolve_window(ex, None) {
        Ok(w) => w,
        Err(o) => return o,
    };
    if !hands.can_send_sequence(key.as_str()) {
        return no_hands();
    }
    let his_word = matches!(req.origin, Origin::Owner { .. });
    if let Err(o) = vet(ex, hands, window, key, his_word) {
        return o;
    }
    if let Some(why) = not_here(ex, window, key, req.turn) {
        return refuse(why);
    }
    // Последним, прямо перед клавишей: окно могло смениться, а фокус уйти в пароль. Для консоли
    // `Enter` это перевод строки, то есть запуск команды.
    let text = if key.is_enter() { "\n" } else { "" };
    if let Some(why) = typing_refusal(ex, window, text, his_word) {
        return refuse(why);
    }
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    if key.as_str() == PRINT {
        *lock(&ex.printing) = Some(req.turn);
    }
    // Самым последним: пока читали фокус и писали журнал, программа могла задать вопрос, а буква,
    // пробел или `Delete` в нём нажали бы кнопку. Окно вопроса владельцем называет то же окно.
    let outcome = if key.is_own() && asks(&ex.desktop, hands) {
        refuse("программа ждёт ответа на вопрос")
    } else {
        match hands.send_sequence(window, key.as_str()) {
            Ok(()) => done(&ex.desktop, window, Proof::KeysSent),
            Err(e) => fail(&e),
        }
    };
    let turned = alfred_app_maps::turns_document(key.as_str())
        || (shows_tab(key) && crate::tab_close::is_browser(&ex.desktop, window));
    if turned && outcome.is_success() {
        ex.aim.document_turned();
    }
    ex.log.finish(req.id, &outcome);
    outcome
}
