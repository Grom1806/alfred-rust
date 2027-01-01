//! Руки внутри программ: нажать элемент, напечатать текст, пройти по меню.
//!
//! Как и всё остальное, сначала намерение в журнал, потом действие. Тексты хозяина сюда
//! приходят строками только для вызова рук и в журнал не пишутся (журнал видит `Target`).
//! Крепкого доказательства «нажалось» у этих действий нет, поэтому итог несёт [`Proof`]:
//! вызов вернулся в срок, ушёл в фон, открыл диалог; текст прочитан из поля или лишь набран.

use crate::journal::not_logged;
use std::time::Duration;

use alfred_desktop::{
    Desktop, DesktopError, InvokeOutcome, Patterns, UiElement, UiHands, UiOp, UiQuery, UiRole, Via,
    normalize,
};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, Evidence, FailReason, LaunchRef, Proof, Reversibility,
    WindowRef, WindowState, found_risk,
};

use crate::open_app::fail;
use crate::ui_ops;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Какие элементы можно «нажать» словом «нажми».
pub(crate) const PRESSABLE: &[UiRole] = &[
    UiRole::Button,
    UiRole::MenuItem,
    UiRole::Hyperlink,
    UiRole::Tab,
    UiRole::CheckBox,
    UiRole::ListItem,
];

pub(crate) const fn cancelled_before() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: true,
        observed: None,
    }
}

pub(crate) const fn cancelled_after() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: false,
        observed: None,
    }
}

pub(crate) fn no_hands() -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: "руки внутри программ не подключены".to_owned(),
    })
}

/// Окно для действия: окно программы или, если программа не названа, окно дела (`aim`).
pub(crate) fn resolve_window<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: Option<&AppId>,
) -> Result<WindowRef, ActionOutcome> {
    let Some(app) = app else {
        return ex.aimed();
    };
    let front = ex.desktop.foreground().map_err(|e| fail(&e))?;
    let windows = ex.desktop.find_app(app).map_err(|e| fail(&e))?;
    match windows.as_slice() {
        [] => Err(ActionOutcome::Failed(FailReason::NotRunning)),
        [one] => Ok(*one),
        many => front
            .filter(|f| many.contains(f))
            .ok_or(ActionOutcome::Ambiguous {
                candidates: many.len(),
            }),
    }
}

/// Рамка, в которой живут окна всех программ Магазина: процесс у них общий.
const FRAME_HOST: &str = "applicationframehost.exe";

/// Окна одной программы. Обычно это один процесс, и имя не спрашиваем: у диалогов слабо знакомых
/// программ оно бывает другим. В общей рамке Магазина процесс ничего не говорит («Параметры» и
/// Калькулятор), там решает имя, а неузнанное окно своим не считается.
pub(crate) fn same_program<D: Desktop>(desktop: &D, ours: WindowRef, other: WindowRef) -> bool {
    if ours.pid != other.pid {
        return false;
    }
    let exe = desktop.window_exe(other).ok().flatten();
    if exe.as_deref() != Some(FRAME_HOST) {
        return true;
    }
    let app = |w| {
        let state = desktop.observe(w).ok()?;
        (state.app.as_str() != "unknown").then_some(state.app)
    };
    app(ours).is_some_and(|ours| app(other) == Some(ours))
}

/// Чего ждём после шага: того же окна или нового, которое он открыл.
pub(crate) struct Waiting {
    pub(crate) began: WindowRef,
    /// Окна программы до ожидания: среди них документы хозяина.
    known: Option<Vec<WindowRef>>,
}

impl Waiting {
    pub(crate) fn new<D: Desktop, C: Clock, L: IntentLog>(
        ex: &Executor<D, C, L>,
        began: WindowRef,
    ) -> Self {
        let known = ex.desktop.windows_of(LaunchRef { pid: began.pid });
        Self {
            began,
            known: known.ok(),
        }
    }

    /// Окно, в котором искать сейчас. Хозяин переключился в другую программу или в другой свой
    /// документ: одноимённая кнопка там не та, о которой просили, и ответ «не найдено».
    pub(crate) fn window<D: Desktop, C: Clock, L: IntentLog>(
        &self,
        ex: &Executor<D, C, L>,
        app: Option<&AppId>,
    ) -> Result<WindowRef, ActionOutcome> {
        let now = resolve_window(ex, app)?;
        let new = self.known.as_ref().is_some_and(|k| !k.contains(&now))
            && same_program(&ex.desktop, self.began, now);
        if now == self.began || new {
            Ok(now)
        } else {
            Err(ActionOutcome::Failed(FailReason::NotFound))
        }
    }
}

/// Один элемент из найденных: только годные, только доступные, при нескольких побеждает
/// точное совпадение имени («Сохранить» против «Сохранить как»).
fn pick(
    query: &UiQuery,
    found: Vec<UiElement>,
    roles: &[UiRole],
) -> Result<UiElement, ActionOutcome> {
    pick_by(query, found, |e| roles.contains(&e.role))
}

/// То же, но «годность» элемента решает вызывающий (по виду, по образцам и так далее).
pub(crate) fn pick_by(
    query: &UiQuery,
    found: Vec<UiElement>,
    fits: impl Fn(&UiElement) -> bool,
) -> Result<UiElement, ActionOutcome> {
    let mut fit: Vec<UiElement> = found.into_iter().filter(|e| fits(e)).collect();
    if fit.is_empty() {
        return Err(ActionOutcome::Failed(FailReason::NotFound));
    }
    fit.retain(|e| e.enabled);
    if fit.is_empty() {
        return Err(ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: alfred_desktop::SWITCHED_OFF.to_owned(),
        }));
    }
    if fit.len() > 1 {
        let exact: Vec<usize> = fit
            .iter()
            .enumerate()
            .filter(|(_, e)| *normalize(&e.name) == *query.name)
            .map(|(i, _)| i)
            .collect();
        if let [only] = exact.as_slice() {
            return Ok(fit.swap_remove(*only));
        }
        return Err(ActionOutcome::Ambiguous {
            candidates: fit.len(),
        });
    }
    fit.pop().ok_or(ActionOutcome::Failed(FailReason::NotFound))
}

/// Нажать. Выпадающий список нажатием раскрывается: другого нажатия у него часто и нет.
fn press_or_open(
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    deadline: Duration,
) -> Result<InvokeOutcome, DesktopError> {
    if el.role == UiRole::ComboBox {
        match hands.act(window, el, &UiOp::Expand(true), deadline) {
            Err(DesktopError::UiUnsupported) => {}
            r => return r.map(|a| a.outcome),
        }
    }
    hands.invoke(window, el, deadline)
}

/// Доказательство: окно осмотрено заново; если его уже нет (нажатие закрыло окно) — «окна нет».
pub(crate) fn done<D: Desktop>(desktop: &D, window: WindowRef, proof: Proof) -> ActionOutcome {
    let observed = match desktop.observe(window) {
        Ok(state) => state,
        Err(_) => match AppId::new("unknown") {
            Some(app) => WindowState::gone(app),
            None => return ActionOutcome::Unknown,
        },
    };
    ActionOutcome::Done {
        evidence: Evidence {
            window,
            observed,
            proof,
        },
    }
}

/// Итог вызова над элементом по ответу рук.
pub(crate) fn invoked<D: Desktop>(
    desktop: &D,
    window: WindowRef,
    r: Result<InvokeOutcome, DesktopError>,
) -> ActionOutcome {
    match r {
        Ok(InvokeOutcome::Done) => done(desktop, window, Proof::Invoked),
        Ok(InvokeOutcome::DialogOpened { .. }) => done(desktop, window, Proof::DialogOpened),
        Ok(InvokeOutcome::TimedOut) => done(desktop, window, Proof::Dispatched),
        Err(DesktopError::ElementGone) => ActionOutcome::Failed(FailReason::NotFound),
        Err(e) => fail(&e),
    }
}

/// Нажать элемент и прочитать его состояние заново: перевернувшийся переключатель, выбор или
/// раскрытость доказывают нажатие дёшево, без снимка экрана. Нет состояния — прежнее `Invoked`.
pub(crate) fn invoke_proved<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
) -> ActionOutcome {
    // Читать состояние есть смысл только у того, что переключается, выбирается или
    // раскрывается: у простой кнопки это два лишних обращения к программе.
    let stateful = el.patterns == Patterns::ALL
        || el.patterns.intersects(
            Patterns::TOGGLE
                .with(Patterns::SELECT)
                .with(Patterns::EXPAND),
        );
    let before = match stateful.then(|| hands.read(window, el, ex.cfg.press_deadline)) {
        // Программа занята (незаконченный ввод): говорим сразу, а не ждём ещё и нажатие.
        Some(Err(e @ DesktopError::UiBusy)) => return fail(&e),
        read => read.and_then(Result::ok),
    };
    let page = link::Before::of(ex, hands, window, el);
    ex.pressed.pressing(&el.name);
    let r = press_or_open(hands, window, el, ex.cfg.press_deadline);
    let pressed = matches!(r, Ok(InvokeOutcome::Done));
    let outcome = match r {
        // Ни одного образца нажатия: фокус на элемент и `Enter`, если окно уже впереди.
        Err(DesktopError::UiUnsupported) => ui_ops::press_by_keys(ex, hands, window, el),
        r => invoked(&ex.desktop, window, r),
    };
    if pressed
        && let Some(b) = before
        && let Ok(a) = hands.read(window, el, ex.cfg.press_deadline)
        && (a.toggle != b.toggle || a.selected != b.selected || a.expanded != b.expanded)
    {
        return done(&ex.desktop, window, Proof::StateRead);
    }
    if pressed && page.is_some_and(|p| p.led(ex, hands, window)) {
        return done(&ex.desktop, window, Proof::StateRead);
    }
    outcome
}

mod clean_sheet;
mod game;
mod link;
mod menu;
mod press;
mod same_label;
#[cfg(test)]
mod tests;
mod typing;
mod unseen;

pub(crate) use self::clean_sheet::{Paper, clean_sheet};
pub use self::game::GAME;
use self::game::game_refusal;
pub(crate) use self::game::vet_game;
pub(crate) use self::menu::menu;
pub(crate) use self::press::press;
pub(crate) use self::same_label::seen_not_wider;
pub(crate) use self::typing::{
    MOVED, Seen, asks, asks_in, command_refusal, exe_refusal, read_back, type_into, type_text,
    typing_refusal,
};
pub use self::unseen::SENT_BEFORE;
pub(crate) use self::unseen::Unseen;
