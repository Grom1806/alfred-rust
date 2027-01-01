//! Окно впереди: свернуть, развернуть, вернуть размер, закрыть, прижать к краю, на другой экран.
//!
//! «Окно впереди» узнаётся у стола в момент действия, а не из фразы: хозяин говорит «сверни окно»,
//! не называя программу. Команда идёт одному этому окну, а не всем окнам его программы.
//! Рабочий стол и панель задач окнами для такой просьбы не считаются. Закрытие мягкое, как у
//! `CloseApp`: программа сама спросит про несохранённое, Альфред этот вопрос не нажимает.

use crate::close_app;
use crate::journal::not_logged;
use crate::open_app::fail;
use crate::stood_back::{self, Places};
use crate::window_cmd::AGAIN_AFTER;
use crate::{CancelToken, Clock, Executor, IntentLog};
use alfred_desktop::{Desktop, DesktopError, is_shell_surface};
use alfred_domain::{
    ActionOutcome, ActionRequest, Evidence, FailReason, FrontOp, Proof, WindowCmd, WindowRef,
    WindowState,
};

/// Второго окна для «поставь окна рядом» нет.
pub const ONLY_ONE: &str = "остальные окна закрыты или свёрнуты";
/// Из двух окон послушалось одно.
pub const HALF_BESIDE: &str = "одно окно поставил слева, а второе не послушалось";

/// Какой командой окну делается операция. `None` у закрытия: оно идёт своим путём.
const fn command(op: FrontOp) -> Option<WindowCmd> {
    match op {
        FrontOp::Minimize => Some(WindowCmd::Minimize),
        FrontOp::Maximize => Some(WindowCmd::Maximize),
        FrontOp::Restore => Some(WindowCmd::Restore),
        FrontOp::Left => Some(WindowCmd::SnapLeft),
        FrontOp::Right | FrontOp::Beside => Some(WindowCmd::SnapRight),
        FrontOp::OtherScreen => Some(WindowCmd::OtherScreen),
        FrontOp::MainScreen => Some(WindowCmd::MainScreen),
        FrontOp::SecondScreen => Some(WindowCmd::SecondScreen),
        FrontOp::Smaller => Some(WindowCmd::Shrink),
        FrontOp::Larger => Some(WindowCmd::Grow),
        FrontOp::Close => None,
    }
}

/// Верно ли уже то, чего хотят. Половину экрана и «другой экран» по состоянию окна не проверить: `false`.
const fn holds(op: FrontOp, state: &WindowState) -> bool {
    match op {
        FrontOp::Minimize => state.minimized,
        // Развёрнутому и расти некуда.
        FrontOp::Maximize | FrontOp::Larger => state.maximized && !state.minimized,
        FrontOp::Restore => !state.minimized && !state.maximized,
        FrontOp::MainScreen => matches!(state.second_screen, Some(false)),
        FrontOp::SecondScreen => matches!(state.second_screen, Some(true)),
        FrontOp::Close
        | FrontOp::Left
        | FrontOp::Right
        | FrontOp::OtherScreen
        | FrontOp::Smaller
        | FrontOp::Beside => false,
    }
}

/// Выполнить `FrontWindow`.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    op: FrontOp,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return ActionOutcome::Cancelled {
            before_start: true,
            observed: None,
        };
    }
    // Программа уже открыта, а впереди ещё прежнее окно: команда о новом, а не о нём.
    let window = match ex.just_opened() {
        Some(Ok(w)) => w,
        Some(Err(refused)) => return refused,
        None => match front(&ex.desktop) {
            Ok(Some(w)) => w,
            Ok(None) => return ActionOutcome::Failed(FailReason::NotFound),
            Err(e) => return fail(&e),
        },
    };
    let state = match ex.desktop.observe(window) {
        Ok(s) => s,
        Err(e) => return fail(&e),
    };
    if holds(op, &state) {
        return ActionOutcome::AlreadyDone {
            evidence: Evidence {
                window,
                observed: state,
                proof: Proof::Observed,
            },
        };
    }
    // Поверх окна диалог («Сохранить?»): закрытие ушло бы программе, а не диалогу.
    if op == FrontOp::Close && matches!(ex.desktop.front_dialog(), Ok(Some(_))) {
        return ActionOutcome::Failed(FailReason::WaitingForOwner);
    }
    // Намерение пишем до команды: сбой после этой строки оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let mut was = stood_back::places(&ex.desktop, &[window]);
    let outcome = match command(op) {
        None => close_app::close_windows(ex, req, &state.app, &[window], cancel),
        Some(cmd) => {
            match (op == FrontOp::Beside).then(|| stand_left(ex, window, &state, &mut was)) {
                Some(Err(_)) if cancel.is_cancelled() => stopped(),
                Some(Err(refused)) => refused,
                None => command_and_wait(ex, op, cmd, window, cancel),
                // Первое уже переставлено: «не удалось» было бы неправдой.
                Some(Ok(())) => match command_and_wait(ex, op, cmd, window, cancel) {
                    ActionOutcome::Failed(_) => ActionOutcome::Failed(FailReason::LaunchFailed {
                        detail: HALF_BESIDE.to_owned(),
                    }),
                    other => other,
                },
            }
        }
    };
    ex.log.finish(req.id, &outcome);
    if op != FrontOp::Close {
        stood_back::remember(ex, was, &outcome);
    }
    outcome
}

/// Окно впереди, если оно настоящее: не рабочий стол и не панель задач.
fn front<D: Desktop>(desktop: &D) -> Result<Option<WindowRef>, DesktopError> {
    let Some(window) = desktop.foreground()? else {
        return Ok(None);
    };
    let shell = desktop
        .window_class(window)?
        .is_some_and(|class| is_shell_surface(&class));
    Ok((!shell).then_some(window))
}

/// Поставить слева окно, что лежит сразу под `front`, на том же экране; его прежнее место уходит в `was`.
fn stand_left<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    front: WindowRef,
    state: &WindowState,
    was: &mut Places,
) -> Result<(), ActionOutcome> {
    let desktop = &ex.desktop;
    let below = desktop.stacked().map_err(|e| fail(&e))?;
    let mut below = below.into_iter().filter(|w| *w != front);
    // Игру и фильм во весь экран половиной не делают.
    let other = below
        .find(|w| !desktop.fills_screen(*w).unwrap_or(true))
        .ok_or_else(|| {
            ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: ONLY_ONE.to_owned(),
            })
        })?;
    was.extend(stood_back::places(desktop, &[other]));
    let there = desktop.observe(other).map_err(|e| fail(&e))?.second_screen;
    if let Some(second) = state.second_screen
        && there != Some(second)
    {
        let cmd = if second {
            WindowCmd::SecondScreen
        } else {
            WindowCmd::MainScreen
        };
        desktop.set_state(other, cmd).map_err(|e| fail(&e))?;
    }
    desktop
        .set_state(other, WindowCmd::SnapLeft)
        .map_err(|e| fail(&e))
}

/// Хозяин сказал «стоп», когда дело уже началось.
const fn stopped() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: false,
        observed: None,
    }
}

fn command_and_wait<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    op: FrontOp,
    cmd: WindowCmd,
    window: WindowRef,
    cancel: &CancelToken,
) -> ActionOutcome {
    // Второй раз только там, где повтор ничего не прибавит к первому.
    let mut spare = matches!(op, FrontOp::Minimize | FrontOp::Maximize | FrontOp::Restore);
    match ex.desktop.set_state(window, cmd) {
        Ok(()) => {}
        Err(DesktopError::WindowGone) => return ActionOutcome::Failed(FailReason::NotFound),
        // «Стоп», пока окно ждало точек: оно осталось на месте, и это не отказ программы.
        Err(_) if cancel.is_cancelled() => return stopped(),
        Err(_) if spare => {}
        Err(e) => return fail(&e),
    }
    let start = ex.clock.now();
    let deadline = start.saturating_add(ex.cfg.act_timeout);
    loop {
        if cancel.is_cancelled() {
            return stopped();
        }
        match ex.desktop.observe(window) {
            Ok(state) if holds(op, &state) => {
                return ActionOutcome::Done {
                    evidence: Evidence {
                        window,
                        observed: state,
                        proof: Proof::Observed,
                    },
                };
            }
            // Положение на экране не читается: принятая просьба и есть всё, что можно доказать.
            Ok(state)
                if matches!(
                    op,
                    FrontOp::Left
                        | FrontOp::Right
                        | FrontOp::OtherScreen
                        | FrontOp::Smaller
                        | FrontOp::Larger
                        | FrontOp::Beside
                ) =>
            {
                return ActionOutcome::Done {
                    evidence: Evidence {
                        window,
                        observed: state,
                        proof: Proof::Dispatched,
                    },
                };
            }
            Ok(_) => {}
            Err(e) => return fail(&e),
        }
        if spare && ex.clock.now() >= start.saturating_add(AGAIN_AFTER) {
            spare = false;
            if let Err(e) = ex.desktop.set_state(window, cmd) {
                return fail(&e);
            }
        }
        if ex.clock.now() >= deadline {
            return ActionOutcome::Failed(FailReason::Timeout);
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}
