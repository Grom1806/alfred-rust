//! Алгоритм «открыть программу»: найти, не запускать лишнего, запустить, дождаться, проверить.
//! Уже открытая программа выходит вперёд: «открой» значит «хочу видеть».

use crate::journal::not_logged;
use std::time::Duration;

use alfred_desktop::{DIALOG, Desktop, DesktopError, OwnerHand};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, Evidence, FailReason, Fingerprint, LaunchRef, Proof,
    WindowCmd, WindowRef,
};

use crate::{CancelToken, Clock, Executor, IntentLog, window_cmd};

/// Отказ, когда новое окно держит вопрос той же программы, открытой раньше: вопрос теперь впереди.
pub const ASKS_FIRST: &str = "она уже работает и ждёт ответа в своём окне";

/// Что нашлось до запуска.
enum Existing {
    /// Нужное окно уже есть.
    Satisfied(Evidence),
    /// Ошибка рабочего стола.
    Failed(ActionOutcome),
    /// Нужного нет; вот окна, уже стоявшие до запуска (чужие), их за результат не считаем.
    Missing(Vec<WindowRef>),
}

/// Выполнить `OpenApp`.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return ActionOutcome::Cancelled {
            before_start: true,
            observed: None,
        };
    }
    let fp = req.kind.fingerprint();
    if let Some(evidence) = still_there(ex, &fp, app) {
        return show(ex, req, evidence, cancel);
    }
    let before = match existing(&ex.desktop, app) {
        Existing::Satisfied(evidence) => return show(ex, req, evidence, cancel),
        Existing::Failed(outcome) => return outcome,
        Existing::Missing(before) => before,
    };

    // Намерение пишем до запуска: сбой после этой строки оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = launch(ex, app, &before, cancel);
    ex.log.finish(req.id, &outcome);
    if let ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence } = &outcome {
        ex.remember(fp, evidence.clone());
    }
    outcome
}

/// Запустить и дождаться окна. Без окна, но в трее: повторный запуск программа понимает как
/// «покажись».
///
/// Программа уже работала, и запуск лишь передал ей просьбу. Просьба пропадает, если программа как
/// раз закрывалась или не взяла её с первого раза: окна нет, а запущенный процесс давно вышел.
/// Тогда запускаем ещё раз, но только раз.
pub(crate) fn launch<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    before: &[WindowRef],
    cancel: &CancelToken,
) -> ActionOutcome {
    let mut stage = Stage {
        running: !ex.desktop.processes(app).is_empty(),
        again: false,
    };
    loop {
        let hand = ex.desktop.owner_hand();
        let waited = match ex.desktop.open_app(app) {
            Ok(launch) => wait_for_window(ex, app, (launch, hand), before, stage, cancel),
            Err(e) => return fail(&e),
        };
        match waited {
            Waited::Over(outcome) => return outcome,
            Waited::Lost { running } => {
                eprintln!("(просьба открыться пропала, запускаю ещё раз)");
                stage = Stage {
                    running,
                    again: true,
                };
            }
        }
    }
}

/// Что было перед запуском.
#[derive(Clone, Copy)]
struct Stage {
    /// Программа уже работала.
    running: bool,
    /// Это второй запуск.
    again: bool,
}

/// Чем кончилось ожидание окна.
enum Waited {
    Over(ActionOutcome),
    /// Просьба до программы не дошла; `running`: программа работает и сейчас.
    Lost {
        running: bool,
    },
}

/// Как часто смотреть, работает ли ещё программа, которой передали просьбу.
const RECHECK: Duration = Duration::from_millis(500);

/// Следит за просьбой, переданной уже работавшей программе.
struct Handed {
    look_at: Duration,
    /// С этого времени её молчание значит, что просьба пропала.
    silent_at: Duration,
    /// Прошлый взгляд её уже не нашёл: одному не верим, она могла перезапускаться.
    gone: bool,
}

impl Handed {
    /// Пропала ли просьба. Программу, у которой есть хоть одно окно, второй раз не просим: она
    /// могла просто долго открывать новое, и их стало бы два.
    fn lost<D: Desktop, C: Clock, L: IntentLog>(
        &mut self,
        ex: &Executor<D, C, L>,
        app: &AppId,
        launch: LaunchRef,
    ) -> Option<Waited> {
        let now = ex.clock.now();
        if now < self.look_at {
            return None;
        }
        self.look_at = now.saturating_add(RECHECK);
        if ex.desktop.launch_alive(launch) != Some(false) {
            return None;
        }
        let pids = ex.desktop.processes(app);
        if pids.is_empty() {
            let twice = std::mem::replace(&mut self.gone, true);
            return twice.then_some(Waited::Lost { running: false });
        }
        self.gone = false;
        let bare = |pid| matches!(ex.desktop.windows_of(LaunchRef { pid }), Ok(w) if w.is_empty());
        (now >= self.silent_at && pids.into_iter().all(bare))
            .then_some(Waited::Lost { running: true })
    }
}

/// Программа уже открыта: показать её окно, если оно не впереди. Windows не дала вывести его
/// вперёд: программа всё равно открыта, и лишнего не говорим.
fn show<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    evidence: Evidence,
    cancel: &CancelToken,
) -> ActionOutcome {
    let front = ex.desktop.foreground().ok().flatten() == Some(evidence.window);
    if front && !evidence.observed.minimized {
        return ActionOutcome::AlreadyDone { evidence };
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    // Имя окна, а не просьбы: безымянное своё окно узнаётся по нему же.
    let app = evidence.observed.app.clone();
    let outcome = match window_cmd::bring(ex, &app, evidence.window, cancel) {
        ActionOutcome::Failed(_) => ActionOutcome::AlreadyDone { evidence },
        ActionOutcome::Done { mut evidence } => {
            evidence.proof = Proof::Shown;
            window_cmd::count_windows(ex, &app);
            ActionOutcome::Done { evidence }
        }
        other => other,
    };
    ex.log.finish(req.id, &outcome);
    if let ActionOutcome::Done { evidence } = &outcome {
        ex.remember(req.kind.fingerprint(), evidence.clone());
    }
    outcome
}

/// Свежий успех того же намерения, если его окно всё ещё принадлежит нужной программе.
fn still_there<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    fp: &Fingerprint,
    app: &AppId,
) -> Option<Evidence> {
    let window = ex.fresh_window(fp)?;
    let observed = ex.desktop.observe(window).ok()?;
    // Окно свежего запуска могло остаться без имени: второй раз программу не запускаем.
    (observed.app == *app || unnamed(&observed.app)).then_some(Evidence {
        window,
        observed,
        proof: Proof::Observed,
    })
}

/// Сверка после сбоя: ничего не запускает. Окно нужной программы есть — уже сделано.
pub(crate) fn reconcile<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
) -> ActionOutcome {
    match existing(&ex.desktop, app) {
        Existing::Satisfied(evidence) => ActionOutcome::AlreadyDone { evidence },
        _ => ActionOutcome::Unknown,
    }
}

fn existing<D: Desktop>(desktop: &D, app: &AppId) -> Existing {
    let windows = match desktop.find_app(app) {
        Ok(w) => w,
        Err(e) => return Existing::Failed(fail(&e)),
    };
    for window in window_cmd::by_recent(desktop, &windows) {
        match desktop.observe(window) {
            Ok(observed) if observed.app == *app => {
                return Existing::Satisfied(Evidence {
                    window,
                    observed,
                    proof: Proof::Observed,
                });
            }
            // Окно сменило владельца или исчезло: оно чужое.
            Ok(_) | Err(DesktopError::WindowGone) => {}
            Err(e) => return Existing::Failed(fail(&e)),
        }
    }
    Existing::Missing(windows)
}

/// Дождаться окна. `hand`: рука хозяина перед запуском.
fn wait_for_window<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    (launch, hand): (LaunchRef, Option<OwnerHand>),
    before: &[WindowRef],
    stage: Stage,
    cancel: &CancelToken,
) -> Waited {
    let start = ex.clock.now();
    let deadline = start.saturating_add(ex.cfg.window_timeout);
    let limit = start.saturating_add(ex.cfg.launch_limit);
    // Второй раз работающей программе хватает обычного срока.
    let handoff = start.saturating_add(if stage.again && stage.running {
        ex.cfg.window_timeout
    } else {
        ex.cfg.handoff_limit
    });
    let mut handed = (stage.running && !stage.again).then_some(Handed {
        look_at: start.saturating_add(RECHECK),
        silent_at: deadline,
        gone: false,
    });
    // Окно, о котором ещё не ясно, оно ли это, и время, когда оно появилось.
    let mut unsure: Option<(WindowRef, Duration)> = None;
    let mut ask_at = start.saturating_add(ASK_AFTER);
    loop {
        if cancel.is_cancelled() {
            return Waited::Over(cancelled_after_start(&ex.desktop, app));
        }
        match poll(&ex.desktop, app, launch, before) {
            Ok(Polled::Ours(evidence)) => return Waited::Over(ActionOutcome::Done { evidence }),
            Ok(Polled::Other { got, window }) => {
                return Waited::Over(last_look(&ex.desktop, app).unwrap_or_else(|| {
                    let seen = describe(&ex.desktop, window);
                    ActionOutcome::Failed(FailReason::WrongTarget { got, seen })
                }));
            }
            Ok(Polled::Unsure(evidence)) => {
                let now = ex.clock.now();
                match unsure {
                    Some((window, since)) if window == evidence.window => {
                        if now.saturating_sub(since) >= UNSURE_WAIT {
                            return Waited::Over(ActionOutcome::Done { evidence });
                        }
                    }
                    _ => {
                        if evidence.proof == Proof::Observed {
                            eprintln!(
                                "(окно запущенной программы не названо: {})",
                                describe(&ex.desktop, evidence.window)
                            );
                        }
                        unsure = Some((evidence.window, now));
                    }
                }
            }
            Ok(Polled::Nothing) if ex.clock.now() >= ask_at => {
                if let Some(window) = held_by_question(ex, launch, hand) {
                    ex.aim.asked(app, window);
                    let detail = ASKS_FIRST.to_owned();
                    let why = FailReason::LaunchFailed { detail };
                    return Waited::Over(ActionOutcome::Failed(why));
                }
                ask_at = ex.clock.now().saturating_add(ASK_AFTER);
            }
            Ok(Polled::Nothing) => {
                let lost = handed.as_mut().and_then(|h| h.lost(ex, app, launch));
                if let Some(lost) = lost {
                    return lost;
                }
            }
            Err(e) => return Waited::Over(fail(&e)),
        }
        if ex.clock.now() >= deadline {
            // Долгий запуск не ошибка: пока процесс жив, ждём окно дальше, до общего предела.
            match ex.desktop.launch_alive(launch) {
                Some(true) if ex.clock.now() < limit => {}
                Some(false) if ex.clock.now() < handoff => {}
                alive => {
                    let why = if alive == Some(false) {
                        FailReason::Timeout
                    } else {
                        FailReason::StillStarting
                    };
                    let seen = last_look(&ex.desktop, app);
                    return Waited::Over(seen.unwrap_or(ActionOutcome::Failed(why)));
                }
            }
        }
        // Окно обычно появляется в первые сотни миллисекунд: там опрос частый, дальше обычный.
        let step = if ex.clock.now().saturating_sub(start) < FAST_POLL_SPAN {
            FAST_POLL.min(ex.cfg.poll_every)
        } else {
            ex.cfg.poll_every
        };
        ex.clock.sleep(step);
    }
}

/// Сколько ждать окно, прежде чем искать вопрос, который его держит.
const ASK_AFTER: Duration = Duration::from_millis(2500);

/// Программа держит один процесс на все окна и ждёт ответа на свой вопрос, а запуск ждёт её: пока
/// вопрос открыт, окна не будет (24.12: «Выберите шаблон» слайдов держал текстовый редактор 30
/// секунд). Отдаёт окно, где вопрос задан, если он впереди. Стоит позади: выходит вперёд, чтобы
/// его увидели, но не под руки хозяину, который печатает с начала запуска (`then`: рука до него).
///
/// Вопрос не вышел: впереди чужое, хоть бы и документ хозяина, и ждать надо дальше.
fn held_by_question<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    launch: LaunchRef,
    then: Option<OwnerHand>,
) -> Option<WindowRef> {
    ex.desktop.passed_to(launch).into_iter().find_map(|pid| {
        let ahead = || {
            let front = ex.desktop.front_dialog().ok().flatten();
            front.is_some_and(|w| w.pid == pid)
        };
        if !ahead() {
            let titled = |w: &WindowRef| matches!(ex.desktop.window_title(*w), Ok(Some(_)));
            let question = ex.desktop.dialogs_of(pid).ok()?.into_iter().find(titled)?;
            // Руки не видно: печатает ли хозяин, неизвестно.
            let typed = ex.desktop.owner_hand()?.typed_since(then?);
            if typed || ex.desktop.set_state(question, WindowCmd::Focus).is_err() || !ahead() {
                return None;
            }
        }
        let window = ex.desktop.foreground().ok().flatten()?;
        (window.pid == pid).then_some(window)
    })
}

/// Сколько после запуска опрашивать часто.
const FAST_POLL_SPAN: Duration = Duration::from_millis(300);
/// Частый шаг опроса окон.
pub(crate) const FAST_POLL: Duration = Duration::from_millis(15);

/// Сколько ждать, что окно нашего процесса назовётся или что после сообщения придёт само окно:
/// первой бывает заставка, а программу по описанию иногда не узнать вовсе. Постояло столько, значит,
/// это она и есть.
const UNSURE_WAIT: Duration = Duration::from_secs(2);

/// Что показал один опрос окон.
enum Polled {
    /// Окно нужной программы.
    Ours(Evidence),
    /// Наш процесс показал окно, но чьё оно, неизвестно, или это только сообщение. Это «ещё не
    /// знаю», а не чужая программа.
    Unsure(Evidence),
    /// Наш процесс показал окно другой, известной программы.
    Other { got: AppId, window: WindowRef },
    /// Пока ничего.
    Nothing,
}

/// Имя, которое стол даёт окну, когда программу не узнал или она личная.
fn unnamed(app: &AppId) -> bool {
    app.as_str() == "unknown"
}

/// Сообщение вместо окна программы: «Не найден файл…», «Продолжить прошлую работу?». Программа, чьё
/// главное окно само построено как диалог, сюда не входит.
fn is_message<D: Desktop>(desktop: &D, window: WindowRef) -> bool {
    matches!(desktop.window_class(window), Ok(Some(class)) if &*class == DIALOG)
        && !desktop.stands_alone(window)
}

/// Процесс, класс и файл окна. Заголовка здесь нет: в нём бывает личное.
fn describe<D: Desktop>(desktop: &D, window: WindowRef) -> String {
    let or_none = |s: Result<Option<Box<str>>, _>| s.ok().flatten().unwrap_or_else(|| "?".into());
    format!(
        "pid {}, класс {}, файл {}",
        window.pid,
        or_none(desktop.window_class(window)),
        or_none(desktop.window_exe(window)),
    )
}

/// Перед «не открылось» ещё один взгляд: окно могло прийти к уже работавшей программе.
fn last_look<D: Desktop>(desktop: &D, app: &AppId) -> Option<ActionOutcome> {
    match existing(desktop, app) {
        Existing::Satisfied(evidence) => Some(ActionOutcome::Done { evidence }),
        _ => None,
    }
}

/// Один опрос окон.
fn poll<D: Desktop>(
    desktop: &D,
    app: &AppId,
    launch: LaunchRef,
    before: &[WindowRef],
) -> Result<Polled, DesktopError> {
    let mut unsure = Polled::Nothing;
    // Рядом с главным окном бывает его же диалог («Выберите шаблон»): главное важнее.
    let mut beside = None;
    for window in desktop.find_app(app)? {
        if before.contains(&window) {
            continue;
        }
        match desktop.observe(window) {
            Ok(observed) if observed.app == *app => {
                let message = is_message(desktop, window);
                let evidence = Evidence {
                    window,
                    observed,
                    proof: if message {
                        Proof::DialogOpened
                    } else {
                        Proof::Observed
                    },
                };
                if message {
                    unsure = Polled::Unsure(evidence);
                } else if desktop.stands_alone(window) {
                    return Ok(Polled::Ours(evidence));
                } else {
                    beside.get_or_insert(evidence);
                }
            }
            Ok(_) | Err(DesktopError::WindowGone) => {}
            Err(e) => return Err(e),
        }
    }
    if let Some(evidence) = beside {
        return Ok(Polled::Ours(evidence));
    }
    for window in desktop.windows_of(launch)? {
        match desktop.observe(window) {
            Ok(observed) if unnamed(&observed.app) => {
                // Невидимое и без заголовка окном программы не считаем: это заготовка или заставка.
                let titled = matches!(desktop.window_title(window), Ok(Some(_)));
                if observed.visible && titled && matches!(unsure, Polled::Nothing) {
                    unsure = Polled::Unsure(Evidence {
                        window,
                        observed,
                        proof: Proof::Observed,
                    });
                }
            }
            Ok(observed) if observed.app != *app => {
                return Ok(Polled::Other {
                    got: observed.app,
                    window,
                });
            }
            Ok(_) | Err(DesktopError::WindowGone) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(unsure)
}

/// Отмена после запуска: одна сверка, чтобы сказать правду о том, что успело появиться.
fn cancelled_after_start<D: Desktop>(desktop: &D, app: &AppId) -> ActionOutcome {
    let observed = desktop.find_app(app).ok().and_then(|windows| {
        windows.into_iter().find_map(|window| {
            desktop
                .observe(window)
                .ok()
                .filter(|o| o.app == *app)
                .map(|observed| Evidence {
                    window,
                    observed,
                    proof: Proof::Observed,
                })
        })
    });
    ActionOutcome::Cancelled {
        before_start: false,
        observed,
    }
}

/// Ошибка стола в итог. Текст берём из ошибки: он уже без личных данных.
pub(crate) fn fail(e: &DesktopError) -> ActionOutcome {
    ActionOutcome::Failed(match e {
        DesktopError::NotInstalled(_) => FailReason::NotInstalled,
        other => FailReason::LaunchFailed {
            detail: other.to_string(),
        },
    })
}
