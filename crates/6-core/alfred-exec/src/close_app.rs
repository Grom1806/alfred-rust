//! Алгоритм «закрыть программу»: мягкая просьба каждому окну, проверка, что окон нет.
//!
//! Процесс с окнами силой не завершается (кроме зависшей программы администратора, [`stop_hung`]):
//! окну уходит просьба о закрытии, и программа сама решает, закрыться ли. Спрятанное окно закрыто, а
//! что программа осталась у часов, хозяин слышит. Если окно осталось, а рядом появился новый диалог
//! того же процесса или вопрос о сохранении в самом окне, программа ждёт ответа хозяина. Альфред на
//! этот вопрос не отвечает.

use std::time::Duration;

use crate::journal::not_logged;
use alfred_desktop::{AdminHelp, BackgroundClose, Desktop, DesktopError};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, Channel, Evidence, FailReason, Origin, Proof, WindowRef,
    WindowState,
};

use crate::open_app::fail;
use crate::ui_ops::busy;
use crate::{CancelToken, Clock, Executor, IntentLog, question};

/// Новый диалог, простоявший столько, это вопрос, а не мелькнувшее «Сохраняю…».
const ASKS_AFTER: Duration = Duration::from_millis(600);
/// Как часто искать вопрос внутри самого окна: чтение окна не бесплатно.
const LOOK_INSIDE: Duration = Duration::from_millis(500);
/// Дольше закрытия не ждём, чем бы программа ни была занята.
const LONGEST: Duration = Duration::from_secs(15);
/// Сколько ждать, уйдёт ли программа вслед за спрятанным окном.
const LEAVES: Duration = Duration::from_millis(700);

/// Выполнить `CloseApp`.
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
    let windows = match ex.desktop.find_app(app) {
        Ok(w) => w,
        Err(e) => return fail(&e),
    };
    if windows.is_empty() {
        match ex.desktop.background_running(app) {
            Ok(true) => return close_background(ex, req, app, &fp),
            Ok(false) => {}
            Err(e) => return fail(&e),
        }
        // Свежее закрытие того же намерения даёт прежнее доказательство вместо нового.
        let evidence = ex
            .fresh_evidence(&fp)
            .unwrap_or_else(|| Evidence::absent(app.clone()));
        return ActionOutcome::AlreadyDone { evidence };
    }
    // Диалоги, стоявшие до просьбы, чужие: «новым» считается только появившееся после.
    let dialogs_before = dialogs(&ex.desktop, &windows);

    // Намерение пишем до первой просьбы: сбой после этой строки оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let mut outcome = ask_and_wait(ex, req, app, &windows, &dialogs_before, cancel);
    if let ActionOutcome::Done { evidence } = &mut outcome
        && left_running(ex, app, &windows, cancel)
    {
        // Окно спрятано, а программа спрашивает о своём: «закрыть совсем» потеряло бы работу.
        if new_dialog(&ex.desktop, &windows, &dialogs_before) {
            outcome = ActionOutcome::Failed(FailReason::WaitingForOwner);
        } else {
            evidence.proof = Proof::LeftRunning;
        }
    }
    ex.log.finish(req.id, &outcome);
    if let ActionOutcome::Done { evidence } = &outcome {
        ex.remember(fp, evidence.clone());
    }
    outcome
}

/// Окно не закрыто, а спрятано, и программа работает дальше: осталась у часов. Закрываясь совсем,
/// многие тоже сперва прячут окно, поэтому ей дают время уйти; занятая уходом не отвечает.
fn left_running<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    windows: &[WindowRef],
    cancel: &CancelToken,
) -> bool {
    let start = ex.clock.now();
    let lives = |w: &&WindowRef| ex.desktop.observe(**w).is_ok_and(|s| s.app == *app);
    while let Some(&hidden) = windows.iter().find(lives) {
        let stood = ex.clock.now().saturating_sub(start);
        if cancel.is_cancelled() || stood >= ex.cfg.act_timeout {
            return false;
        }
        if stood >= LEAVES && !busy(&ex.desktop, hidden) {
            return ex.desktop.background_running(app).unwrap_or(false);
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
    false
}

/// Окон нет, а процесс работает (трей, скрытое окно): закрыть его. Намерение пишется до просьбы.
/// Доказательство — процесса больше нет.
fn close_background<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    fp: &alfred_domain::Fingerprint,
) -> ActionOutcome {
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = match ex.desktop.close_background(app) {
        Ok(BackgroundClose::Closed) => ActionOutcome::Done {
            evidence: Evidence::absent(app.clone()),
        },
        Ok(BackgroundClose::NotRunning) => ActionOutcome::AlreadyDone {
            evidence: Evidence::absent(app.clone()),
        },
        Ok(BackgroundClose::Asks) => ActionOutcome::Failed(FailReason::WaitingForOwner),
        Ok(BackgroundClose::Survived) => ActionOutcome::Failed(FailReason::Timeout),
        Err(e) => fail(&e),
    };
    ex.log.finish(req.id, &outcome);
    if let ActionOutcome::Done { evidence } = &outcome {
        ex.remember(fp.clone(), evidence.clone());
    }
    outcome
}

/// Сверка после сбоя: ничего не закрывает. Окон нет — уже закрыто; иначе неизвестно.
pub(crate) fn reconcile<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
) -> ActionOutcome {
    match ex.desktop.find_app(app) {
        Ok(w) if w.is_empty() && !ex.desktop.background_running(app).unwrap_or(true) => {
            ActionOutcome::AlreadyDone {
                evidence: Evidence::absent(app.clone()),
            }
        }
        _ => ActionOutcome::Unknown,
    }
}

/// Закрыть именно эти окна программы (а не все её окна): мягкая просьба и проверка.
/// Диалоги, стоявшие до просьбы, чужие; новый вопрос программы даёт `WaitingForOwner`.
pub(crate) fn close_windows<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    windows: &[WindowRef],
    cancel: &CancelToken,
) -> ActionOutcome {
    let dialogs_before = dialogs(&ex.desktop, windows);
    ask_and_wait(ex, req, app, windows, &dialogs_before, cancel)
}

/// Можно ли звать помощника с правами администратора: просит сам хозяин у компьютера, и чужого
/// текста (страницы, письма) перед мозгом не было. С телефона нельзя.
fn admin_may<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> bool {
    let far = matches!(
        req.origin,
        Origin::Owner {
            channel: Channel::Remote
        }
    );
    req.origin.speaks_for_owner() && !far && ex.channel != Channel::Remote
}

fn ask_and_wait<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: &AppId,
    windows: &[WindowRef],
    dialogs_before: &[WindowRef],
    cancel: &CancelToken,
) -> ActionOutcome {
    // Программа, занятая ещё до просьбы, зависла: дольше обычного её не ждём.
    let quick = |w: &&WindowRef| !busy(&ex.desktop, **w);
    let quick: Vec<WindowRef> = windows.iter().filter(quick).copied().collect();
    let mut helped = Vec::new();
    // Отказ одного окна не держит остальные.
    let mut refused: Vec<(WindowRef, ActionOutcome)> = Vec::new();
    for &window in windows {
        if cancel.is_cancelled() {
            return cancelled_after_start(&ex.desktop, app, windows);
        }
        match ex.desktop.close(window) {
            // Окно успело исчезнуть само: просьба ему уже не нужна.
            Ok(()) | Err(DesktopError::WindowGone) => {}
            Err(e) => {
                let help = if admin_may(ex, req) {
                    ex.desktop.close_as_admin(window)
                } else {
                    AdminHelp::None
                };
                match help {
                    AdminHelp::Asked | AdminHelp::Stopped => helped.push(window),
                    AdminHelp::Refused(why) => {
                        refused.push((window, fail(&DesktopError::Refused(why))));
                    }
                    AdminHelp::None => refused.push((window, fail(&e))),
                }
            }
        }
    }
    let start = ex.clock.now();
    let mut deadline = start.saturating_add(ex.cfg.act_timeout);
    let mut asks = Asks::new(dialogs_before, start);
    let mut open = windows.len();
    loop {
        if cancel.is_cancelled() {
            return cancelled_after_start(&ex.desktop, app, windows);
        }
        let left = match still_open(&ex.desktop, app, windows) {
            Ok(left) => left,
            Err(e) => return fail(&e),
        };
        if left.is_empty() {
            return ActionOutcome::Done {
                evidence: closed_evidence(app, windows),
            };
        }
        let no = |w: &WindowRef| refused.iter().find(|(r, _)| r == w);
        if left.iter().all(|w| no(w).is_some())
            && let Some((_, why)) = left.first().and_then(no)
        {
            return why.clone();
        }
        let now = ex.clock.now();
        if asks.heard(ex, &left, now) {
            return ActionOutcome::Failed(FailReason::WaitingForOwner);
        }
        // Окна уходят по одному, или программа занята закрытием: даём ей ещё столько же.
        let working = || {
            left.iter()
                .any(|w| quick.contains(w) && busy(&ex.desktop, *w))
        };
        if left.len() < open || (now >= deadline && working()) {
            deadline = now.saturating_add(ex.cfg.act_timeout);
        }
        open = left.len();
        if now >= deadline.min(start.saturating_add(LONGEST)) {
            let told = verdict(&ex.desktop, &left, dialogs_before);
            if told != ActionOutcome::Failed(FailReason::Timeout) {
                return told;
            }
            return stop_hung(ex, app, windows, &left, &helped).unwrap_or(told);
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Спросила ли программа что-нибудь в ответ на просьбу закрыться.
struct Asks<'a> {
    /// Диалоги, стоявшие до просьбы.
    before: &'a [WindowRef],
    /// С какого времени стоит новый.
    since: Option<Duration>,
    /// Когда смотреть внутрь окна.
    look: Duration,
}

impl<'a> Asks<'a> {
    const fn new(before: &'a [WindowRef], start: Duration) -> Self {
        Self {
            before,
            since: None,
            look: start.saturating_add(ASKS_AFTER),
        }
    }

    /// Вопрос задан: отдельным окном или, как в магазинных программах, внутри самого окна `left`.
    fn heard<D: Desktop, C: Clock, L: IntentLog>(
        &mut self,
        ex: &Executor<D, C, L>,
        left: &[WindowRef],
        now: Duration,
    ) -> bool {
        if new_dialog(&ex.desktop, left, self.before) {
            return now.saturating_sub(*self.since.get_or_insert(now)) >= ASKS_AFTER;
        }
        self.since = None;
        if now < self.look {
            return false;
        }
        self.look = now.saturating_add(LOOK_INSIDE);
        let front = ex.desktop.foreground().ok().flatten();
        // Занятая программа на чтение не ответит, а её окно тем временем закроется.
        front.is_some_and(|w| left.contains(&w) && !busy(&ex.desktop, w))
            && ex.hands.as_deref().is_some_and(question::about_saving)
    }
}

/// Появился ли у программы диалог, которого до просьбы не было.
fn new_dialog<D: Desktop>(desktop: &D, left: &[WindowRef], before: &[WindowRef]) -> bool {
    dialogs(desktop, left).iter().any(|d| !before.contains(d))
}

/// Велел ли хозяин закрыть силой или сам сказал, что программа зависла. Одного «закрой» мало: пока
/// программа долго сохраняет большой файл, Windows тоже считает её зависшей.
fn by_force(told: &str) -> bool {
    const FORCE: &[&str] = &["силой", "насильно", "убей", "прибей", "kill", "force"];
    const HEADS: &[&str] = &["принуд", "завис", "повис"];
    let low = told.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let named = |w: &str| FORCE.contains(&w) || HEADS.iter().any(|h| w.starts_with(h));
    // «Не» отказывает от силы: «не силой», «не закрывать силой», «силой не хочу». Не отказ оно, только
    // когда рассказывает о самой программе: «закрой силой, она всё равно не закрывается».
    let tells = |w: &str| {
        const ENDS: &[&str] = &["ет", "ит", "ут", "ют", "тся", "лся", "лась", "лось", "лись"];
        // «Силой не стоит» и «не следует» тоже отказ.
        !["стоит", "следует"].contains(&w) && ENDS.iter().any(|end| w.ends_with(end))
    };
    let denied = words
        .windows(2)
        .any(|w| ["не", "not"].contains(&w[0]) && !tells(w[1]))
        || words.contains(&"нельзя");
    words.iter().any(|w| named(w)) && !denied || low.contains("не отвечает")
}

/// Окна, которые просил закрыться помощник, молчат: если программа зависла, а хозяин велел закрыть
/// силой, он её останавливает. `None`: останавливать нечего, итог прежний.
fn stop_hung<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    windows: &[WindowRef],
    left: &[WindowRef],
    helped: &[WindowRef],
) -> Option<ActionOutcome> {
    // Помощник помнит последнее окно, которое просил закрыться; остальные окна уйдут с программой.
    let &last = helped.last().filter(|w| left.contains(w))?;
    if !ex.told.as_ref().is_some_and(|(told, _)| by_force(told)) {
        return Some(fail(&DesktopError::Refused(alfred_desktop::ADMIN_SILENT)));
    }
    match ex.desktop.stop_hung_as_admin(last) {
        AdminHelp::Stopped => {}
        AdminHelp::Refused(why) => return Some(fail(&DesktopError::Refused(why))),
        AdminHelp::Asked | AdminHelp::None => return None,
    }
    still_open(&ex.desktop, app, windows)
        .ok()?
        .is_empty()
        .then(|| {
            ex.put_detail(crate::Detail::ForceStopped);
            ActionOutcome::Done {
                evidence: closed_evidence(app, windows),
            }
        })
}

/// Доказательство закрытия: первое из закрытых окон и состояние «окна нет».
fn closed_evidence(app: &AppId, windows: &[WindowRef]) -> Evidence {
    Evidence {
        window: windows.first().copied().unwrap_or(WindowRef::NONE),
        observed: WindowState::gone(app.clone()),
        proof: Proof::Observed,
    }
}

/// Какие из окон ещё на экране и всё ещё принадлежат программе. Окно, спрятанное в трей, живо, но для
/// хозяина его больше нет.
fn still_open<D: Desktop>(
    desktop: &D,
    app: &AppId,
    windows: &[WindowRef],
) -> Result<Vec<WindowRef>, DesktopError> {
    let mut left = Vec::new();
    for &window in windows {
        match desktop.observe(window) {
            Ok(state) if state.app == *app && state.visible => left.push(window),
            // Дескриптор переиспользован другой программой: наше окно закрылось.
            Ok(_) | Err(DesktopError::WindowGone) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(left)
}

/// Срок вышел, окна остались: ждут ответа хозяина или просто не закрылись.
fn verdict<D: Desktop>(
    desktop: &D,
    left: &[WindowRef],
    dialogs_before: &[WindowRef],
) -> ActionOutcome {
    ActionOutcome::Failed(if new_dialog(desktop, left, dialogs_before) {
        FailReason::WaitingForOwner
    } else {
        FailReason::Timeout
    })
}

/// Видимые диалоги процессов этих окон. Ошибка стола — «диалогов не видно».
fn dialogs<D: Desktop>(desktop: &D, windows: &[WindowRef]) -> Vec<WindowRef> {
    let mut pids: Vec<u32> = windows.iter().map(|w| w.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    pids.into_iter()
        .filter_map(|pid| desktop.dialogs_of(pid).ok())
        .flatten()
        .collect()
}

/// Отмена после первой просьбы: одна сверка, чтобы сказать правду о том, что успело закрыться.
fn cancelled_after_start<D: Desktop>(
    desktop: &D,
    app: &AppId,
    windows: &[WindowRef],
) -> ActionOutcome {
    let observed = still_open(desktop, app, windows)
        .ok()
        .filter(Vec::is_empty)
        .map(|_| closed_evidence(app, windows));
    ActionOutcome::Cancelled {
        before_start: false,
        observed,
    }
}
