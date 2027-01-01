//! Курсор в поле: мозг щёлкает по полю на снимке, чтобы потом в нём напечатать.
//!
//! Щелчок по тексту снял бы выделение или увёл курсор, поэтому поле берёт фокус, а его текст не
//! трогается. Мышью щёлкаем только в однострочное поле, которое фокус не принимает. Лист документа
//! фокус тоже берёт, а курсор в нём остаётся, где был: дальше его двигают клавиши.

use alfred_desktop::{Desktop, DesktopError, UiElement, UiHands, UiOp, UiQuery, UiRect, UiRole};
use alfred_domain::{ActionOutcome, ActionRequest, FailReason, Proof, WindowRef};

use crate::hands::{done, vet_game};
use crate::look_press::pressable;
use crate::open_app::fail;
use crate::ui_ops::{CLICK_POLLS, LINE_MAX_PX, clickable, focus_on};
use crate::{CancelToken, Clock, Executor, IntentLog};

fn is_field(el: &UiElement) -> bool {
    matches!(el.role, UiRole::Edit | UiRole::Document)
}

const fn inside(r: UiRect, at: (i32, i32)) -> bool {
    at.0 >= r.left && at.0 < r.right && at.1 >= r.top && at.1 < r.bottom
}

fn size(el: &UiElement) -> i64 {
    el.rect.map_or(i64::MAX, |r| {
        i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
    })
}

fn under(elements: &[UiElement], point: (i32, i32)) -> impl Iterator<Item = &UiElement> {
    elements
        .iter()
        .filter(move |e| e.rect.is_some_and(|r| inside(r, point)))
}

/// Поле под точкой, самое маленькое из них.
fn field_at(elements: &[UiElement], point: (i32, i32)) -> Option<&UiElement> {
    under(elements, point)
        .filter(|e| is_field(e))
        .min_by_key(|e| size(e))
}

/// Кнопка поверх поля («Очистить» в строке поиска): щёлкнули по ней, а не по полю.
fn button_over(elements: &[UiElement], point: (i32, i32)) -> Option<&UiElement> {
    let field = size(field_at(elements, point)?);
    under(elements, point)
        .filter(|e| !is_field(e) && e.enabled && e.patterns.intersects(pressable()))
        .find(|e| size(e) < field)
}

/// Под точкой кнопка с именем, а под ней поле. Нажимать её можно только саму, без мыши.
pub(crate) fn on_button(elements: &[UiElement], point: (i32, i32)) -> bool {
    button_over(elements, point).is_some_and(|b| !b.name.trim().is_empty())
}

/// Поставить курсор в поле под точкой снимка. `None`: поля там нет, ничего не тронуто.
pub(crate) fn at_point<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    (point, elements): ((i32, i32), &[UiElement]),
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let field = field_at(elements, point).filter(|f| f.enabled)?;
    if button_over(elements, point).is_some() {
        return None;
    }
    // Поле внутри листа («Страница 1» в документе): мышь увела бы курсор самого документа.
    let on_page = elements.iter().any(|e| {
        e.role == UiRole::Document && e.rect.is_some_and(|r| inside(r, point)) && e != field
    });
    put(ex, req, hands, window, (field, !on_page), cancel)
}

/// Поставить курсор в поле, которое мозг видел в списке экрана под номером `n`: на снимке у полей
/// ярлыков нет. `None`: под этим номером не поле, ничего не тронуто.
pub(crate) fn at_number<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    n: u16,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let ids = ex.screen_ids(window);
    let id = ids.get(usize::from(n).checked_sub(1)?)?;
    let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
    let field = elements.iter().find(|e| e.runtime_id == *id)?;
    if !is_field(field) || !field.enabled {
        return None;
    }
    put(ex, req, hands, window, (field, false), cancel)
}

/// `mouse`: поле, которое фокус не принимает, можно щёлкнуть.
fn put<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    (field, mouse): (&UiElement, bool),
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    if cancel.is_cancelled() || ex.log.begin(req).is_err() {
        return None;
    }
    let outcome = focus(ex, hands, window, (field, mouse), cancel);
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

fn focus<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    (field, mouse): (&UiElement, bool),
    cancel: &CancelToken,
) -> ActionOutcome {
    let there = || {
        focus_on(hands, field)
            || field.rect.is_some_and(|r| hands.input_focused_within(r))
            || field.role == UiRole::Document
                && matches!(hands.focused_element(), Ok(Some(f)) if f.role == UiRole::Document)
    };
    let set = || done(&ex.desktop, window, Proof::Focused);
    if there() {
        return set();
    }
    match hands.act(window, field, &UiOp::Focus, ex.cfg.press_deadline) {
        Ok(_) => {}
        Err(DesktopError::UiUnsupported) if mouse && one_line(field) => {
            if let Err(refusal) = vet_game(ex, window) {
                return refusal;
            }
            if let Err(e) = hands.click_field(window, field, &|| cancel.is_cancelled()) {
                return fail(&e);
            }
        }
        Err(DesktopError::UiUnsupported) => return ActionOutcome::Failed(FailReason::NotFound),
        Err(e) => return fail(&e),
    }
    for _ in 0..CLICK_POLLS {
        if there() {
            return set();
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
    ActionOutcome::Unknown
}

/// Однострочное поле: щелчок в его середину ничего не выделит и не сдвинет.
fn one_line(el: &UiElement) -> bool {
    clickable(el) && el.rect.is_some_and(|r| r.bottom - r.top <= LINE_MAX_PX)
}
