//! Сами дела с вкладками: новая, переход, закрытие, возврат, обмен.

use std::sync::PoisonError;

use alfred_desktop::{Desktop, DesktopError, UiHands};
use alfred_domain::{
    ActionOutcome, ActionRequest, FailReason, Origin, TabPlace, TabSide, WindowRef,
};

use super::{
    ASKS, CHANGED, Id, LAST, NEW, NO_BUTTON, NO_KEYS, NO_NEW, NOTHING_BACK, REOPEN, Stop, Strip,
    Summoned, TYPED, list::browsers, told,
};
use crate::hands::cancelled_after;
use crate::open_app::fail;
use crate::services::{Detail, TabsReport};
use crate::tab_close::{AWAKES, AWAKES_FRONT, Tab, WHOLE, fit, own_button, seen_soon};
use crate::window_cmd;
use crate::{CancelToken, Clock, Executor, IntentLog};

pub(super) fn open_new<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
) -> ActionOutcome {
    let Some(chord) = s.chord(NEW) else {
        return told(NO_NEW.to_owned());
    };
    match s.summon(chord) {
        Ok(Summoned::Tab(_)) => s.ok(),
        Ok(Summoned::Unseen) => ActionOutcome::Unknown,
        Ok(_) => told(NO_NEW.to_owned()),
        Err(e) => fail(&e),
    }
}

/// Перейти на вкладку по месту или словам заголовка. Заголовки только сравниваются.
pub(super) fn switch<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    query: &str,
    owner: bool,
    cancel: &CancelToken,
) -> ActionOutcome {
    let tabs = match seen_soon(s.ex, s.hands, s.window, AWAKES_FRONT) {
        Ok(t) => t,
        // Не прочиталось: клавиши ещё могут помочь.
        Err(DesktopError::UiUnsupported) => Vec::new(),
        Err(e) => return fail(&e),
    };
    if let Some(place) = TabPlace::of(query) {
        if tabs.is_empty() {
            return s.step_to(place);
        }
        return placed(s, &tabs, place).map_or(ActionOutcome::Failed(FailReason::NotFound), |t| {
            s.open(&t.el)
        });
    }
    let unseen = tabs.is_empty();
    let front = best(tabs, query);
    let found = match &front {
        Some((fit, _)) if *fit >= WHOLE => front,
        // Здесь её нет или похожа лишь частью слов: может, она в другом окне.
        _ => elsewhere(s.ex, s.hands, Some(s.window), query)
            .filter(|(fit, _)| front.as_ref().is_none_or(|(here, _)| fit > here))
            .or(front),
    };
    match found {
        Some(hits) => match sure(&hits, owner) {
            Some(refused) => refused,
            None => go(s.ex, s.hands, &hits.1, cancel),
        },
        None if unseen => s.walk_to(query, owner, cancel),
        None => ActionOutcome::Failed(FailReason::NotFound),
    }
}

/// Перейти на вкладку, когда впереди не браузер. `None`: такой нет ни в одном окне.
pub(super) fn switch_from_afar<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    query: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    if TabPlace::of(query).is_some() {
        return None;
    }
    let hands = ex.hands.as_deref()?;
    let hits = elsewhere(ex, hands, None, query)?;
    let owner = matches!(req.origin, Origin::Owner { .. });
    Some(ex.logged(req, || {
        sure(&hits, owner).unwrap_or_else(|| go(ex, hands, &hits.1, cancel))
    }))
}

/// Отказ мозгу, если вкладка лишь похожа или их несколько: хозяин увидит не ту и скажет, а мозг
/// следующей строкой уже пишет, и текст лёг бы в чужой документ.
fn sure((fit, hits): &Hits, owner: bool) -> Option<ActionOutcome> {
    match hits.len() {
        _ if owner => None,
        _ if *fit < WHOLE => Some(ActionOutcome::Failed(FailReason::NotFound)),
        0 | 1 => None,
        candidates => Some(ActionOutcome::Ambiguous { candidates }),
    }
}

/// Лучшие по словам вкладки окна, слева направо, и насколько они подходят.
type Hits = (usize, Vec<Tab>);

fn best(tabs: Vec<Tab>, query: &str) -> Option<Hits> {
    let rated: Vec<(usize, Tab)> = tabs
        .into_iter()
        .map(|t| (fit(t.page(), query), t))
        .collect();
    let top = rated.iter().map(|(fit, _)| *fit).max().filter(|f| *f > 0)?;
    let hits = rated.into_iter().filter(|(fit, _)| *fit == top);
    Some((top, hits.map(|(_, t)| t).collect()))
}

/// Лучшие вкладки остальных окон браузеров, все из одного окна.
fn elsewhere<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    but: Option<WindowRef>,
    query: &str,
) -> Option<Hits> {
    let mut top: Option<Hits> = None;
    for window in browsers(ex).0 {
        if Some(window) == but {
            continue;
        }
        let tabs = seen_soon(ex, hands, window, AWAKES).unwrap_or_default();
        if let Some(found) = best(tabs, query)
            && top.as_ref().is_none_or(|(fit, _)| found.0 > *fit)
        {
            top = Some(found);
        }
    }
    top
}

/// Открыть одну из подходящих: следующую за открытой, чтобы та же просьба ещё раз показала другую.
/// Переход ничего не портит, поэтому «какую?» не спрашиваем, а говорим, сколько их.
fn go<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    hits: &[Tab],
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(first) = hits.first() else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    let window = first.window;
    let s = Strip { ex, hands, window };
    let open = hits.iter().position(|t| s.is_open(&t.el));
    let next = open.map_or(0, |i| (i + 1) % hits.len());
    let front = ex.desktop.foreground().ok().flatten() == Some(window);
    // Окно позади: нужная вкладка могла быть в нём уже открыта.
    let next = open.filter(|_| !front).unwrap_or(next);
    let outcome = s.open(hits.get(next).map_or(&first.el, |t| &t.el));
    if !outcome.is_success() {
        return outcome;
    }
    if !front {
        let app = match ex.desktop.observe(window) {
            Ok(seen) => seen.app,
            Err(e) => return fail(&e),
        };
        let brought = window_cmd::bring(ex, &app, window, cancel);
        if !brought.is_success() {
            return brought;
        }
    }
    ex.put_detail(Detail::Tabs(TabsReport {
        count: hits.len(),
        ..TabsReport::default()
    }));
    s.ok()
}

/// Вкладка на этом месте; `tabs` стоят слева направо. Одна вкладка сама себе не соседняя.
fn placed<'t, D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    tabs: &'t [Tab],
    place: TabPlace,
) -> Option<&'t Tab> {
    let beside = |step: usize| {
        let open = tabs.iter().position(|t| s.is_open(&t.el))?;
        (tabs.len() > 1).then(|| (open + step) % tabs.len())
    };
    let at = match place {
        TabPlace::At(n) => n.checked_sub(1),
        TabPlace::Last => tabs.len().checked_sub(1),
        TabPlace::Next => beside(1),
        TabPlace::Previous => beside(tabs.len().saturating_sub(1)),
    };
    tabs.get(at?)
}

pub(super) fn close_this<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    active: &Id,
    owner: bool,
) -> ActionOutcome {
    let mut last = false;
    let closed = s.steady().and_then(|(tabs, buttons)| {
        // С последней вкладкой закроется и окно.
        last = tabs.len() < 2;
        match own_button(&tabs, &buttons, active, None) {
            None => Ok(Some(NO_BUTTON)),
            Some(_) if last && !owner => Ok(Some(LAST)),
            Some(_) if last && s.half_written() => Ok(Some(TYPED)),
            Some(_) if last => s.close_window().map(|()| None),
            Some(b) => s.close(active, b).map(|()| None),
        }
    });
    if !last && matches!(closed, Ok(None)) {
        s.closed(1);
    }
    after_one(s, closed)
}

/// Закрыть вкладку на названном месте; открытая остаётся открытой.
pub(super) fn close_at<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    place: TabPlace,
    active: &Id,
    owner: bool,
) -> ActionOutcome {
    let mut tabs = match s.tabs() {
        Ok(t) => t,
        Err(e) => return fail(&e),
    };
    tabs.sort_by_key(|t| t.rect.left);
    let Some(id) = placed(s, &tabs, place).map(|t| &t.el.runtime_id) else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    if id == active {
        return close_this(s, active, owner);
    }
    let closed = s.steady().and_then(|(tabs, buttons)| {
        let shown = own_button(&tabs, &buttons, id, Some(active));
        let gone = match shown {
            Some(button) => s.close(id, button).map(|()| true),
            // Узкая вкладка показывает кнопку, только когда открыта.
            None => s.close_shown(id, active),
        }?;
        Ok((!gone).then_some(NO_BUTTON))
    });
    // Вкладка, которая о чём-то спрашивает, остаётся перед хозяином.
    if closed.is_ok() {
        s.show(active);
    }
    if matches!(closed, Ok(None)) {
        s.closed(1);
    }
    after_one(s, closed)
}

/// Чем кончилось закрытие одной вкладки; `Some`: почему её оставили.
fn after_one<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    closed: Result<Option<&str>, Stop>,
) -> ActionOutcome {
    match closed {
        Ok(None) => s.ok(),
        Ok(Some(why)) => told(why.to_owned()),
        Err(Stop::Error(e)) => fail(&e),
        Err(Stop::Asks) => told(ASKS.to_owned()),
        Err(Stop::Unseen) => ActionOutcome::Unknown,
        Err(_) => told(CHANGED.to_owned()),
    }
}

pub(super) fn close_many<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    side: TabSide,
    active: &Id,
    cancel: &CancelToken,
) -> ActionOutcome {
    let mut report = TabsReport::default();
    let end = s.sweep(side, active, &mut report, cancel);
    if report.count > 0 {
        s.closed(report.count);
    }
    s.ex.put_detail(Detail::Tabs(report));
    let why = match end {
        Ok(()) => return s.ok(),
        Err(Stop::Cancelled) => return cancelled_after(),
        Err(Stop::Asks) => {
            "дальше вкладка не закрылась, наверное, спрашивает вас. Ответьте ей сами"
        }
        Err(Stop::Moved) => "потом полоса вкладок изменилась, и я остановился",
        Err(Stop::Error(e)) if report.count == 0 => return fail(&e),
        Err(Stop::Unseen) if report.count == 0 => return ActionOutcome::Unknown,
        Err(Stop::Error(_) | Stop::Unseen) => "дальше браузер не ответил",
    };
    told(format!("Закрыто вкладок: {}, {why}.", report.count))
}

pub(super) fn reopen_many<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    active: &Id,
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(chord) = s.chord(REOPEN) else {
        return told(NO_KEYS.to_owned());
    };
    let mut memory =
        s.ex.closed_tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
    let mut left = match *memory {
        Some((w, n)) if w == s.window => n,
        _ => 1,
    };
    let mut count = 0;
    let mut opened = false;
    let mut unseen = false;
    let mut end = Ok(());
    while left > 0 && !cancel.is_cancelled() {
        match s.summon(chord) {
            Ok(Summoned::Tab(_)) => {
                count += 1;
                left -= 1;
            }
            // Следующее сочетание ушло бы уже новому окну.
            Ok(Summoned::Window) => {
                opened = true;
                break;
            }
            // Больше нечего возвращать (или вкладка вернулась в другое окно).
            Ok(Summoned::Nothing) => {
                left = 0;
            }
            Ok(Summoned::Unseen) => {
                unseen = true;
                break;
            }
            Err(e) => {
                end = Err(e);
                break;
            }
        }
    }
    if memory.is_some_and(|(w, _)| w == s.window) {
        *memory = (left > 0).then_some((s.window, left));
    }
    drop(memory);
    if count > 0 && !opened {
        s.show(active);
    }
    s.ex.put_detail(Detail::Tabs(TabsReport {
        count,
        pinned: 0,
        window: opened,
        blind: false,
    }));
    match end {
        Err(e) if count == 0 => fail(&e),
        Ok(()) if unseen => ActionOutcome::Unknown,
        Err(_) => told(format!(
            "Вернул вкладок: {count}, дальше браузер не ответил."
        )),
        Ok(()) if cancel.is_cancelled() => cancelled_after(),
        Ok(()) if count == 0 && !opened => told(NOTHING_BACK.to_owned()),
        Ok(()) => s.ok(),
    }
}

/// Сначала вернуть закрытую раньше, потом закрыть эту: в обратном порядке вернулась бы она же.
pub(super) fn swap<D: Desktop, C: Clock, L: IntentLog>(
    s: &Strip<'_, D, C, L>,
    active: &Id,
) -> ActionOutcome {
    let Some(chord) = s.chord(REOPEN) else {
        return told(NO_KEYS.to_owned());
    };
    let back = match s.summon(chord) {
        Ok(Summoned::Tab(id)) => id,
        Ok(Summoned::Window) => {
            return told(
                "Вернулось целое закрытое окно, а не вкладка. Эту вкладку оставил.".to_owned(),
            );
        }
        Ok(Summoned::Unseen) => return ActionOutcome::Unknown,
        Ok(Summoned::Nothing) => return told(format!("{NOTHING_BACK} Эту оставил.")),
        Err(e) => return fail(&e),
    };
    // Счёт закрытых скопом прежний: одна вернулась, а эта ложится в историю на её место.
    let closed = match s.steady() {
        Ok((tabs, buttons)) => match own_button(&tabs, &buttons, active, Some(&back)) {
            Some(b) => s.close(active, b).map(|()| true),
            None => s.close_shown(active, &back),
        },
        Err(e) => Err(e),
    };
    match closed {
        Ok(true) => {
            s.show(&back);
            s.ok()
        }
        Err(Stop::Asks) => told(
            "Прошлую вернул, а эта не закрылась, наверное, спрашивает вас. Ответьте ей сами."
                .to_owned(),
        ),
        Err(Stop::Unseen) => ActionOutcome::Unknown,
        _ => {
            s.show(&back);
            told("Прошлую вернул, а эту закрыть не получилось.".to_owned())
        }
    }
}
