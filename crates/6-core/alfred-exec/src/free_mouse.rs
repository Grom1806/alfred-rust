//! Свободная мышь: последняя ступень, которая годится в любой программе.
//!
//! Значок без имени, холст, фигура, дорожка, край панели: ни UI Automation, ни карта о них не знают, и
//! `click x y` там отказывал. Здесь мозг видит снимок, называет точку и что в ней, а руки делают то
//! же, что сделал бы человек: щелчок, двойной, правая, протяжка, колесо. Имени у места нет, поэтому
//! проверяется то, что проверить можно:
//! - окно дела впереди и его разрешено снимать: личные программы, почта и банки сюда не попадают;
//! - в точке то же, что было на снимке мозга;
//! - слова мозга, подпись рядом и имена под точкой не опаснее того, на что согласился хозяин, а
//!   вопрос программы отвечается по тем же правилам, что и кнопкой;
//! - после шага окно изменилось. Щелчку это не обязательно: клетка могла быть уже выбрана, а курсор
//!   уже стоять в поле, поэтому дело идёт дальше, а мозгу сказано, что перемены нет. Протяжка,
//!   двойной и правая без следа это неясный итог, и мозг смотрит снова.

use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
use alfred_desktop::UiRect;
use alfred_desktop::{Desktop, MouseJob, UiElement, UiHands, UiQuery, WindowEyes, WindowFrame};
use alfred_domain::{
    ActionOutcome, ActionRequest, FailReason, Held, MouseAct, MouseDo, Proof, SheetPoint, WindowRef,
};

use crate::hands::{cancelled_before, done, no_hands, vet_game};
use crate::journal::not_logged;
use crate::look_press::{LookPoint, element_at, press_at, screen_point, vet_under};
use crate::numbered::place_of;
use crate::open_app::fail;
use crate::picture_act::ours;
use crate::sight_press::{Found, on_sheet};
use crate::ui_ops::{READ, locate};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Мозг ещё не видел окна: называть точку не по чему.
pub(crate) const NO_PICTURE: &str = "свежего снимка окна нет, сначала `look image`";
/// Впереди другое окно или его снимать нельзя.
pub(crate) const OTHER_WINDOW: &str = "впереди уже не то окно, что на снимке, посмотрите снова";
/// Мозг назвал номер, которого на снимке не было.
pub(crate) const NO_MARK: &str = "такого номера на снимке нет, посмотрите на него ещё раз";
/// Пока мозг думал, в этом месте стало другое.
pub(crate) const CHANGED: &str = "место на окне уже не такое, как на снимке, посмотрите снова";
/// Колесо повернули, а окно не сдвинулось.
pub(crate) const NOT_MOVED: &str = "повернул колесо, но ничего не сдвинулось: край или не то место";

/// Сколько ждём ответа окна: открытая вкладка или диалог приходят не сразу.
const REACT: Duration = Duration::from_millis(900);
/// После щелчка: у него перемены может и не быть.
const REACT_CLICK: Duration = Duration::from_millis(600);
/// Половина сверяемого места, точек экрана.
const PATCH: i32 = 14;
/// Место ровное, если яркость гуляет меньше.
const FLAT: f32 = 4.0;
/// Рисунок тот же: подсветка и выделение меняют цвет, а не форму значка.
const ALIKE: f32 = 0.6;
/// Кнопка не больше этого: у холста и таблицы место внутри важнее самого элемента.
const BUTTON: (i32, i32) = (260, 90);

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Яркость квадрата вокруг точки экрана; за краем кадра ничего нет.
fn patch(frame: &WindowFrame, (x, y): (i32, i32)) -> Vec<f32> {
    let r = frame.rect;
    let mut out = Vec::new();
    for py in (y - PATCH).max(r.top)..(y + PATCH).min(r.bottom) {
        for px in (x - PATCH).max(r.left)..(x + PATCH).min(r.right) {
            let at = |v: i32| usize::try_from(v).unwrap_or(0);
            let i = (at(py - r.top) * frame.width + at(px - r.left)) * 4;
            if let Some([b, g, r, ..]) = frame.bgrx.get(i..i + 4) {
                out.push(0.114 * f32::from(*b) + 0.587 * f32::from(*g) + 0.299 * f32::from(*r));
            }
        }
    }
    out
}

/// Тот же ли рисунок: ровное остаётся ровным, а форма прежней, хоть бы и другим цветом.
#[allow(clippy::cast_precision_loss)]
fn alike(a: &[f32], b: &[f32]) -> bool {
    if a.is_empty() || a.len() != b.len() {
        return false;
    }
    let n = a.len() as f32;
    let mean = |v: &[f32]| v.iter().sum::<f32>() / n;
    let (ma, mb) = (mean(a), mean(b));
    let spread = |v: &[f32], m: f32| (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / n).sqrt();
    let (sa, sb) = (spread(a, ma), spread(b, mb));
    if sa < FLAT || sb < FLAT {
        return sa < FLAT * 2.0 && sb < FLAT * 2.0;
    }
    let both = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb));
    (both.sum::<f32>() / n / (sa * sb)).abs() >= ALIKE
}

/// Нажимаемое под точкой размером с кнопку: её программа нажмёт сама, без мыши хозяина.
fn a_button(elements: &[UiElement], point: (i32, i32)) -> bool {
    let size = element_at(elements, point).and_then(|e| e.rect);
    size.is_some_and(|r| r.right - r.left <= BUTTON.0 && r.bottom - r.top <= BUTTON.1)
}

/// Протяжка, которая кончается там же, где началась, или на той же кнопке: для программы это щелчок.
fn stays(elements: &[UiElement], path: &[(i32, i32)]) -> bool {
    let (Some(&a), Some(&b)) = (path.first(), path.last()) else {
        return false;
    };
    let near = (a.0 - b.0).abs() <= PATCH && (a.1 - b.1).abs() <= PATCH;
    let same = || {
        let id = |p| element_at(elements, p).map(|e| &e.runtime_id);
        a_button(elements, a) && id(a) == id(b)
    };
    near || same()
}

/// Куда идёт мышь.
struct Way {
    window: WindowRef,
    /// Точки экрана.
    path: Vec<(i32, i32)>,
    /// Снимок, по которому их назвал мозг; место с именем назвала сама программа.
    seen: Option<Arc<WindowFrame>>,
}

/// Окно и точки: по снимку мозга или по имени элемента.
fn way<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    act: &MouseAct,
) -> Result<Way, ActionOutcome> {
    if act.path.is_empty() && act.mark.is_none() {
        let window = ex.aimed()?;
        if !ours(ex, window) {
            return Err(refuse(OTHER_WINDOW));
        }
        let el = locate(ex, hands, None, window, act.what.as_str(), READ, true)?;
        let rect = el.rect.filter(|r| !r.is_empty());
        let r = rect.ok_or(ActionOutcome::Failed(FailReason::NotFound))?;
        let middle = (
            i32::midpoint(r.left, r.right),
            i32::midpoint(r.top, r.bottom),
        );
        return Ok(Way {
            window,
            path: vec![middle],
            seen: None,
        });
    }
    let shot = ex.seen_shot().ok_or_else(|| refuse(NO_PICTURE))?;
    if !ours(ex, shot.window) {
        return Err(refuse(OTHER_WINDOW));
    }
    // Точки названы по снимку: меню поверх окна могло с тех пор закрыться и сузить кадр.
    let on_screen = |p: &SheetPoint| screen_point(shot.frame.rect, LookPoint { x: p.x, y: p.y });
    let path: Option<Vec<(i32, i32)>> = match act.mark {
        Some(n) => {
            let place = place_of(&shot.marks, n).ok_or_else(|| refuse(NO_MARK))?;
            Some(vec![place])
        }
        None => act.path.iter().map(on_screen).collect(),
    };
    Ok(Way {
        window: shot.window,
        path: path.ok_or_else(|| refuse(CHANGED))?,
        seen: Some(shot.frame),
    })
}

pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    act: &MouseAct,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let (Some(hands), Some(eyes)) = (ex.hands.as_deref(), ex.eyes.as_deref()) else {
        return no_hands();
    };
    let Way { window, path, seen } = match way(ex, hands, act) {
        Ok(way) => way,
        Err(refusal) => return refusal,
    };
    let (Some(now), Some(&start)) = (eyes.frame(window), path.first()) else {
        return refuse(OTHER_WINDOW);
    };
    if let Some(seen) = &seen {
        let same = || alike(&patch(seen, start), &patch(&now, start));
        // Рисуя подряд, мозг ведёт линию от только что нарисованного: там место и должно измениться.
        let drawn_over = act.act == MouseDo::Drag && now.rect == seen.rect;
        if !act.act.only_looks() && !drawn_over && !same() {
            return refuse(CHANGED);
        }
    }
    if !act.act.only_looks() {
        // Программа без дерева элементов молчит или отвечает ошибкой: имён под точкой просто нет.
        let elements = hands
            .find(window, &UiQuery::new("", None))
            .unwrap_or_default();
        let stroke = act.act == MouseDo::Drag && !stays(&elements, &path);
        if stroke || on_sheet(start, &now, &elements) {
            // Слова на листе это работа хозяина, а не подписи кнопок.
            if let Err(refusal) = vet_under(req, &elements, start) {
                return refusal;
            }
        } else {
            let found = Found::at(now.clone(), start, elements);
            if let Err(refusal) = found.read(ex, req, hands, window) {
                return refusal;
            }
            if act.act == MouseDo::Click
                && act.held == Held::default()
                && a_button(&found.elements, start)
                && let Some(pressed) = press_at(ex, req, hands, window, start, &found.elements)
            {
                return pressed;
            }
        }
    }
    if let Err(refusal) = vet_game(ex, window) {
        return refusal;
    }
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let job = MouseJob {
        act: act.act,
        held: act.held,
        path: &path,
    };
    let outcome = match hands.mouse(window, &job, &|| cancel.is_cancelled()) {
        Ok(()) => reacted(ex, eyes, window, &now, act.act),
        Err(_) if cancel.is_cancelled() => ActionOutcome::Cancelled {
            before_start: false,
            observed: None,
        },
        Err(e) => fail(&e),
    };
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Дождаться, что окно отозвалось: на нём что-то изменилось или впереди встало другое окно той же
/// программы. Курсор к этому времени уже ушёл, поэтому подсветка под ним за ответ не сойдёт.
fn reacted<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    eyes: &dyn WindowEyes,
    window: WindowRef,
    before: &WindowFrame,
    act: MouseDo,
) -> ActionOutcome {
    let app = |w| ex.desktop.observe(w).ok().map(|s| s.app);
    let patience = if act == MouseDo::Click {
        REACT_CLICK
    } else {
        REACT
    };
    let until = ex.clock.now().saturating_add(patience);
    loop {
        ex.clock.sleep(ex.cfg.poll_every);
        let front = ex.desktop.foreground().ok().flatten();
        if let Some(front) = front.filter(|f| *f != window) {
            // Чужое окно ничего не доказывает: к нему мог перейти сам хозяин.
            return if app(front).is_some() && app(front) == app(window) {
                done(&ex.desktop, window, Proof::DialogOpened)
            } else {
                ActionOutcome::Unknown
            };
        }
        if !ex.picture_allowed(window) {
            return ActionOutcome::Unknown;
        }
        if eyes.frame(window).is_some_and(|now| !now.is_still(before)) {
            return done(&ex.desktop, window, Proof::StateRead);
        }
        if ex.clock.now() >= until {
            return match act {
                MouseDo::Click | MouseDo::Hover => done(&ex.desktop, window, Proof::Dispatched),
                MouseDo::Wheel(_) | MouseDo::Sideways(_) => refuse(NOT_MOVED),
                _ => ActionOutcome::Unknown,
            };
        }
    }
}

/// Место элемента, которого программа не назвала, вокруг точки: для подписи рядом.
#[cfg(test)]
const fn around(point: (i32, i32), half: i32) -> UiRect {
    UiRect {
        left: point.0 - half,
        top: point.1 - half,
        right: point.0 + half,
        bottom: point.1 + half,
    }
}

#[cfg(test)]
mod tests;
