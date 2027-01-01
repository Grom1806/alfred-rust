//! Алгоритм «свернуть / развернуть / переключиться»: найти окно, не трогать лишнего, дать
//! команду, дождаться и проверить заново по наблюдению.
//!
//! Окон нет: сворачивать нечего (`AlreadyDone`), а чтобы развернуть или перейти, программу
//! запускаем. Живёт ли она в трее, снаружи надёжно не узнать, а повторный запуск покажет её окно
//! (программа, которая не следит за своей копией, откроет вторую);
//! закрытую хозяин тоже хочет увидеть, раз зовёт.

use std::time::Duration;

use crate::journal::not_logged;
use alfred_desktop::{Desktop, DesktopError};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, Evidence, FailReason, Proof, WindowCmd, WindowRef,
    WindowState,
};

use crate::open_app::{fail, launch};
use crate::stood_back;
use crate::{CancelToken, Clock, Detail, Executor, IntentLog};

/// Окно за это время не послушалось: команду повторяем, один раз. Программа, которая ещё
/// открывается, ставит своё окно сама и первую команду теряет.
pub(crate) const AGAIN_AFTER: Duration = Duration::from_millis(700);

/// Какая из трёх команд окну.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmd {
    Minimize,
    Maximize,
    Focus,
}

impl Cmd {
    const fn window_cmd(self) -> WindowCmd {
        match self {
            Self::Minimize => WindowCmd::Minimize,
            Self::Maximize => WindowCmd::Maximize,
            Self::Focus => WindowCmd::Focus,
        }
    }

    /// Нужно ли, чтобы окно уже было: свернуть то, чего нет, незачем, а остальное без окна не сделать.
    const fn needs_window(self) -> bool {
        !matches!(self, Self::Minimize)
    }

    /// Только одно окно за раз: «развернуть» и «перейти» берут то, с которым хозяин работал последним.
    const fn single(self) -> bool {
        !matches!(self, Self::Minimize)
    }

    /// Выполняется ли команда в этом состоянии. `front` — окно впереди (только для `Focus`).
    const fn holds(self, state: &WindowState, front: bool) -> bool {
        match self {
            Self::Minimize => state.minimized,
            Self::Maximize => state.maximized && !state.minimized,
            Self::Focus => front && !state.minimized,
        }
    }
}

/// Смотрит на окно заново: `Some` с доказательством, если команда уже выполнена; `None`, если нет.
pub(crate) fn holds_now<D: Desktop>(
    desktop: &D,
    app: &AppId,
    cmd: Cmd,
    window: WindowRef,
) -> Result<Option<Evidence>, DesktopError> {
    let observed = desktop.observe(window)?;
    if observed.app != *app {
        return Err(DesktopError::WindowGone);
    }
    let front = match cmd {
        Cmd::Focus => desktop.foreground()? == Some(window),
        Cmd::Minimize | Cmd::Maximize => false,
    };
    Ok(cmd.holds(&observed, front).then_some(Evidence {
        window,
        observed,
        proof: Proof::Observed,
    }))
}

/// Выполнить `MinimizeApp`, `MaximizeApp` или `FocusApp`.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    cmd: Cmd,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return ActionOutcome::Cancelled {
            before_start: true,
            observed: None,
        };
    }
    let fp = req.kind.fingerprint();
    // Свежий успех того же намерения, если он всё ещё верен: ничего не делаем второй раз.
    if let Some(window) = ex.fresh_window(&fp)
        && let Ok(Some(evidence)) = holds_now(&ex.desktop, app, cmd, window)
    {
        return ActionOutcome::AlreadyDone { evidence };
    }
    let mut windows = match ex.desktop.find_app(app) {
        Ok(w) => w,
        Err(e) => return fail(&e),
    };
    if windows.is_empty() {
        return if cmd.needs_window() {
            let outcome = launch_first(ex, req, app, cmd, cancel);
            if let ActionOutcome::Done { evidence } = &outcome {
                ex.remember(fp, evidence.clone());
            }
            outcome
        } else {
            ActionOutcome::AlreadyDone {
                evidence: Evidence::absent(app.clone()),
            }
        };
    }
    if cmd.single() {
        windows = by_recent(&ex.desktop, &windows);
        windows.truncate(1);
    }
    // Окна, которым команда ещё нужна; у остальных состояние уже верное.
    let mut todo = Vec::new();
    let mut first_ok = None;
    for &window in &windows {
        match holds_now(&ex.desktop, app, cmd, window) {
            Ok(Some(evidence)) => {
                first_ok.get_or_insert(evidence);
            }
            Ok(None) => todo.push(window),
            // Окно исчезло между поиском и наблюдением: команда ему не нужна.
            Err(DesktopError::WindowGone) => {}
            Err(e) => return fail(&e),
        }
    }
    if todo.is_empty() {
        return first_ok.map_or(ActionOutcome::Failed(FailReason::NotRunning), |evidence| {
            ActionOutcome::AlreadyDone { evidence }
        });
    }

    // Намерение пишем до команды: сбой после этой строки оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let was = stood_back::places(&ex.desktop, &todo);
    let outcome = command_and_wait(ex, app, cmd, &todo, first_ok.as_ref(), cancel);
    ex.log.finish(req.id, &outcome);
    if cmd != Cmd::Focus {
        stood_back::remember(ex, was, &outcome);
    }
    if let ActionOutcome::Done { evidence } = &outcome {
        ex.remember(fp, evidence.clone());
        if cmd.single() {
            count_windows(ex, app);
        }
    }
    outcome
}

/// Окон нет: запустить программу и дать команду окну, которое она показала.
fn launch_first<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    cmd: Cmd,
    cancel: &CancelToken,
) -> ActionOutcome {
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = match launch(ex, app, &[], cancel) {
        ActionOutcome::Done { evidence } => {
            command_and_wait(ex, app, cmd, &[evidence.window], None, cancel)
        }
        other => other,
    };
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Окон у программы несколько: ответ скажет, что взято последнее.
pub(crate) fn count_windows<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
) {
    if let Ok(all) = ex.desktop.find_app(app)
        && all.len() > 1
    {
        ex.put_detail(Detail::Windows(all.len()));
    }
}

/// Окна от недавнего к давнему: сначала то, что впереди, дальше в порядке системы (она отдаёт их
/// сверху вниз). Уточнить, какое из двух окон нужно, хозяину нечем: он ждёт последнее.
pub(crate) fn by_recent<D: Desktop>(desktop: &D, windows: &[WindowRef]) -> Vec<WindowRef> {
    let front = desktop.foreground().ok().flatten();
    let mut sorted = windows.to_vec();
    sorted.sort_by_key(|w| Some(*w) != front);
    sorted
}

/// Вывести это окно вперёд и дождаться. Намерение записывает вызывающий.
pub(crate) fn bring<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    window: WindowRef,
    cancel: &CancelToken,
) -> ActionOutcome {
    command_and_wait(ex, app, Cmd::Focus, &[window], None, cancel)
}

/// Сверка после сбоя: ничего не делает. Состояние уже верное — `AlreadyDone`, иначе неизвестно.
pub(crate) fn reconcile<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    cmd: Cmd,
) -> ActionOutcome {
    let Ok(windows) = ex.desktop.find_app(app) else {
        return ActionOutcome::Unknown;
    };
    if windows.is_empty() {
        return if cmd.needs_window() {
            ActionOutcome::Unknown
        } else {
            ActionOutcome::AlreadyDone {
                evidence: Evidence::absent(app.clone()),
            }
        };
    }
    let mut first = None;
    for window in windows {
        match holds_now(&ex.desktop, app, cmd, window) {
            Ok(Some(evidence)) => {
                first.get_or_insert(evidence);
            }
            _ => return ActionOutcome::Unknown,
        }
    }
    first.map_or(ActionOutcome::Unknown, |evidence| {
        ActionOutcome::AlreadyDone { evidence }
    })
}

/// Дать команду окнам и дождаться, что она выполнена. Отказ одного окна не держит остальные.
pub(crate) fn command_and_wait<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    cmd: Cmd,
    todo: &[WindowRef],
    already: Option<&Evidence>,
    cancel: &CancelToken,
) -> ActionOutcome {
    let give = |windows: &[WindowRef]| {
        let mut refused = None;
        for &window in windows {
            if cancel.is_cancelled() {
                break;
            }
            match ex.desktop.set_state(window, cmd.window_cmd()) {
                Ok(()) | Err(DesktopError::WindowGone) => {}
                Err(e) => refused = Some(e),
            }
        }
        refused
    };
    give(todo);
    let start = ex.clock.now();
    let deadline = start.saturating_add(ex.cfg.act_timeout);
    let again_at = start.saturating_add(AGAIN_AFTER);
    // Чем окна ответили на второй раз; `None`: его ещё не было.
    let mut second: Option<Option<DesktopError>> = None;
    loop {
        if cancel.is_cancelled() {
            return cancelled_after_start();
        }
        let mut evidence = already.cloned();
        let mut left = Vec::new();
        for &window in todo {
            match holds_now(&ex.desktop, app, cmd, window) {
                Ok(Some(e)) => {
                    evidence.get_or_insert(e);
                }
                Ok(None) => left.push(window),
                // Закрытое окно сворачивать незачем.
                Err(DesktopError::WindowGone) if cmd == Cmd::Minimize => {}
                Err(e) => return fail(&e),
            }
        }
        if left.is_empty() {
            return evidence.map_or_else(
                || ActionOutcome::AlreadyDone {
                    evidence: Evidence::absent(app.clone()),
                },
                |evidence| ActionOutcome::Done { evidence },
            );
        }
        let now = ex.clock.now();
        match &second {
            Some(Some(e)) => return fail(e),
            None if now >= again_at => second = Some(give(&left)),
            _ => {}
        }
        if now >= deadline {
            return ActionOutcome::Failed(FailReason::Timeout);
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Отмена после первой команды: что именно успело измениться, не утверждаем.
const fn cancelled_after_start() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: false,
        observed: None,
    }
}
