//! «Закрой ютуб»: закрыть вкладку сайта в браузере хозяина, не трогая сам браузер.
//!
//! Вкладка ищется в полосе вкладок открытых браузеров по заголовку и закрывается её собственной
//! кнопкой: клавиш в чужое окно не шлём, фокус не забираем. Узкая неактивная вкладка кнопки не
//! показывает, поэтому её сперва выбираем. Полосы не видно (видео во весь экран, окно свёрнуто): открытую
//! вкладку называет заголовок окна; такое окно выводим вперёд, и если полосы нет и тогда, закрываем
//! вкладку клавишами. Заголовки — чужой текст: они только сравниваются.

mod name;

use std::sync::PoisonError;
use std::time::Duration;

use alfred_desktop::{Desktop, DesktopError, UiElement, UiHands, UiOp, UiQuery, UiRect, UiRole};
use alfred_domain::{
    ActionOutcome, ActionRequest, FailReason, Origin, Proof, TabPlace, WebTabOp, WindowCmd,
    WindowRef,
};
pub(crate) use name::page_name;

use crate::hands::{cancelled_after, cancelled_before, done, no_hands};
use crate::journal::not_logged;
use crate::open_app::fail;
use crate::screen::page::page_title;
use crate::services::{Detail, TabsReport};
use crate::{CancelToken, Clock, Executor, IntentLog, window_cmd};

#[derive(Clone)]
pub(crate) struct Tab {
    pub(crate) window: WindowRef,
    pub(crate) el: UiElement,
    pub(crate) rect: UiRect,
}

impl Tab {
    /// Название страницы: сравнивать надо его, а не имя с приписками браузера.
    pub(crate) fn page(&self) -> &str {
        page_name(&self.el.name)
    }
}

/// Кнопка и её место.
pub(crate) type Button = (UiRect, UiElement);

/// Какую вкладку закрыть по словам заголовка и все ли такие. `None`: она названа местом или дело не в
/// этом.
pub(crate) fn by_words(op: &WebTabOp) -> Option<(&str, bool)> {
    match op {
        WebTabOp::CloseSite(names) if TabPlace::of(names.as_str()).is_none() => {
            Some((names.as_str(), false))
        }
        WebTabOp::CloseAll(names) => Some((names.as_str(), true)),
        _ => None,
    }
}

/// Закрыть вкладку, в заголовке которой есть одно из названий сайта (через запятую); `many`: все такие.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    names: &str,
    many: bool,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let outcome = if many {
        run_all(ex, hands, req, names, cancel)
    } else {
        match pick(ex, hands, names) {
            Ok(Pick::Tab(tab)) => close_logged(ex, req, &tab, cancel),
            Ok(Pick::Open(window)) => ex.logged(req, || {
                let owner = matches!(req.origin, Origin::Owner { .. });
                close_open(ex, hands, window, names, owner, cancel).unwrap_or_else(|o| o)
            }),
            Err(outcome) => outcome,
        }
    };
    crate::tab_many::tell_open(ex, req, names, &outcome);
    outcome
}

/// Закрыть найденную вкладку и записать это в журнал.
pub(crate) fn close_logged<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    tab: &Tab,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = close(ex, hands, tab);
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Закрыть все вкладки, в заголовке которых стоят эти слова: «оба видео закрой». Последнюю вкладку
/// окна оставляет: с ней закрылось бы и окно, а об этом хозяин не говорил.
fn run_all<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    req: &ActionRequest,
    names: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    drop(ex.take_detail());
    let seen = match look(ex, hands) {
        Ok(seen) => seen,
        Err(e) => return fail(&e),
    };
    let blind = seen.blind();
    let mut found = seen.fit(|t| named(t, names));
    if found.tabs.is_empty() && found.unseen.is_empty() {
        return absent(ex, blind);
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = close_each(ex, hands, names, &mut found, cancel);
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Такой вкладки не видно. `blind`: в каком-то окне видны не все, и «нет такой» было бы неправдой.
fn absent<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    blind: bool,
) -> ActionOutcome {
    if blind {
        ex.put_detail(Detail::Tabs(TabsReport {
            blind,
            ..TabsReport::default()
        }));
    }
    ActionOutcome::Failed(FailReason::NotFound)
}

/// Закрыть открытую вкладку окна, где полосы не было видно, и вернуть вперёд прежнее окно. `Err`: не
/// закрыли. `last_too`: и последнюю, с которой закроется окно.
fn close_open<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    names: &str,
    last_too: bool,
    cancel: &CancelToken,
) -> Result<ActionOutcome, ActionOutcome> {
    let before = ex.desktop.foreground().map_err(|e| fail(&e))?;
    if before != Some(window) {
        let app = ex.desktop.observe(window).map_err(|e| fail(&e))?.app;
        let brought = window_cmd::bring(ex, &app, window, cancel);
        if !brought.is_success() {
            return Err(brought);
        }
    }
    // Пока окно выходило вперёд, в нём могла открыться другая страница.
    let title = ex.desktop.window_title(window).ok().flatten();
    if !title.is_some_and(|t| named(page_title(&t), names)) {
        return Err(ActionOutcome::Failed(FailReason::NotFound));
    }
    let strip = strip_soon(ex, hands, window, AWAKES_FRONT).map_err(|e| fail(&e))?;
    let outcome = if strip.is_empty() {
        crate::tab_many::close_by_keys(ex, hands, window, last_too)
    } else if strip.len() == 1 && !last_too {
        crate::tab_many::told(crate::tab_many::LAST.to_owned())
    } else {
        let open = strip.iter().find(|t| selected(ex, hands, t));
        open.map_or(ActionOutcome::Failed(FailReason::NotFound), |t| {
            close(ex, hands, t)
        })
    };
    if !outcome.is_success() {
        return Err(outcome);
    }
    if let Some(before) = before.filter(|b| *b != window) {
        // Не вышло вперёд: на закрытую вкладку это не влияет.
        let _ = ex.desktop.set_state(before, WindowCmd::Focus);
    }
    Ok(outcome)
}

fn close_each<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    names: &str,
    found: &mut Seen,
    cancel: &CancelToken,
) -> ActionOutcome {
    let mut count = 0;
    let mut here: Option<(WindowRef, usize)> = None;
    let (mut last, mut left) = (Ok(()), false);
    // Справа налево: места остальных вкладок при этом не меняются.
    for tab in found.tabs.iter().rev() {
        if cancel.is_cancelled() {
            last = Err(cancelled_after());
            break;
        }
        // Не прочиталось: которая тут последняя, не видно.
        if !strip_tabs(hands, tab.window).is_ok_and(|strip| strip.len() > 1) {
            left = true;
            continue;
        }
        let outcome = close(ex, hands, tab);
        if !outcome.is_success() {
            last = Err(if count == 0 {
                outcome
            } else {
                ActionOutcome::Failed(FailReason::LaunchFailed {
                    detail: format!("Закрыто вкладок: {count}, следующая не закрылась."),
                })
            });
            break;
        }
        count += 1;
        here = Some(match here {
            Some((window, n)) if window == tab.window => (window, n + 1),
            _ => (tab.window, 1),
        });
    }
    for (window, _) in std::mem::take(&mut found.unseen) {
        if last.is_err() || cancel.is_cancelled() {
            break;
        }
        match close_open(ex, hands, window, names, false, cancel) {
            Ok(_) => {
                count += 1;
                here = Some((window, 1));
            }
            Err(why) if count == 0 => last = Err(why),
            Err(ActionOutcome::Failed(FailReason::LaunchFailed { detail })) => {
                last = Err(ActionOutcome::Failed(FailReason::LaunchFailed {
                    detail: format!("Закрыто вкладок: {count}. {detail}"),
                }));
            }
            Err(_) => found.failed = true,
        }
    }
    // Столько вернёт следующее «верни вкладки».
    if here.is_some() {
        *ex.closed_tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = here;
    }
    ex.put_detail(Detail::Tabs(TabsReport {
        count,
        blind: found.failed,
        ..TabsReport::default()
    }));
    match (last, here) {
        (Err(why), _) => why,
        _ if left => ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: format!(
                "Закрыто вкладок: {count}, последнюю в окне оставил: с ней закрылось бы и окно."
            ),
        }),
        (Ok(()), Some((window, _))) => done(&ex.desktop, window, Proof::StateRead),
        (Ok(()), None) => ActionOutcome::Failed(FailReason::NotFound),
    }
}

/// Вкладки окон браузеров.
#[derive(Default)]
struct Seen {
    tabs: Vec<Tab>,
    /// Окна без видимой полосы и название их открытой вкладки.
    unseen: Vec<(WindowRef, String)>,
    /// Окно не прочиталось.
    failed: bool,
}

impl Seen {
    /// Видны ли не все вкладки.
    const fn blind(&self) -> bool {
        self.failed || !self.unseen.is_empty()
    }

    /// Только подходящие.
    fn fit(&self, fits: impl Fn(&str) -> bool) -> Self {
        Self {
            tabs: (self.tabs.iter().filter(|t| fits(t.page())).cloned()).collect(),
            unseen: (self.unseen.iter().filter(|(_, t)| fits(t)).cloned()).collect(),
            failed: self.failed,
        }
    }
}

fn look<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
) -> Result<Seen, DesktopError> {
    let mut seen = Seen::default();
    let mut windows: Vec<WindowRef> = Vec::new();
    for app in ex.desktop.open_apps()? {
        for window in ex.desktop.find_app(&app).unwrap_or_default() {
            if windows.contains(&window) || !is_browser(&ex.desktop, window) {
                continue;
            }
            windows.push(window);
            let strip = strip_soon(ex, hands, window, AWAKES);
            seen.failed |= strip.is_err();
            let strip = strip.unwrap_or_default();
            if !strip.is_empty() {
                seen.tabs.extend(strip);
            } else if let Ok(Some(title)) = ex.desktop.window_title(window) {
                let page = page_title(&title).to_owned();
                seen.unseen.push((window, page));
            }
        }
    }
    Ok(seen)
}

/// Все видимые вкладки с подходящим заголовком.
pub(crate) fn hits<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    fits: impl Fn(&str) -> bool,
) -> Result<Vec<Tab>, DesktopError> {
    Ok(look(ex, hands)?.fit(fits).tabs)
}

/// Смотрит ли хозяин на эту вкладку: её окно впереди, и она в нём выбрана.
pub(crate) fn in_front<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    front: Option<WindowRef>,
    tab: &Tab,
) -> bool {
    Some(tab.window) == front && selected(ex, hands, tab)
}

/// Выбрана ли вкладка в своём окне.
pub(crate) fn selected<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    tab: &Tab,
) -> bool {
    hands
        .read(tab.window, &tab.el, ex.cfg.press_deadline)
        .is_ok_and(|s| s.selected == Some(true))
}

/// Что закрыть.
enum Pick {
    Tab(Tab),
    /// Открытую вкладку окна, в котором полосы не видно.
    Open(WindowRef),
}

/// Единственная подходящая вкладка; из нескольких — та, на которую хозяин смотрит. Одна и та же
/// страница открыта дважды: спросить «какую?» нечем, названия одинаковы, и лишняя та, что открыта позже.
fn pick<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    names: &str,
) -> Result<Pick, ActionOutcome> {
    let front = ex.desktop.foreground().map_err(|e| fail(&e))?;
    let seen = look(ex, hands).map_err(|e| fail(&e))?;
    let mut fitting = seen.fit(|t| titled(t, names));
    if fitting.tabs.is_empty() && fitting.unseen.is_empty() {
        // Названо в падеже или по-русски. Куска слова и общего начала, чтобы закрыть, мало:
        // «карты» это не «Картина», а закрытая вкладка уносит недописанное.
        fitting = seen.fit(|t| surely(t, names));
    }
    let Seen {
        tabs: mut hits,
        unseen,
        ..
    } = fitting;
    let candidates = hits.len() + unseen.len();
    if let Some((window, _)) = unseen
        .iter()
        .find(|(w, _)| candidates == 1 || Some(*w) == front)
    {
        return Ok(Pick::Open(*window));
    }
    if candidates > 1 {
        let twins = unseen.is_empty() && hits.windows(2).all(|t| t[0].page() == t[1].page());
        let extra = || hits.iter().rposition(|t| !selected(ex, hands, t));
        let extra = twins.then(extra).flatten().map(|i| hits[i].clone());
        hits.retain(|t| in_front(ex, hands, front, t));
        if hits.len() != 1 {
            let extra = extra.map(Pick::Tab);
            return extra.ok_or(ActionOutcome::Ambiguous { candidates });
        }
    }
    let one = hits.pop().map(Pick::Tab);
    one.ok_or_else(|| absent(ex, seen.blind()))
}

/// У браузера вкладка полосы — это сайт.
pub(crate) fn is_browser<D: Desktop>(desktop: &D, window: WindowRef) -> bool {
    desktop
        .window_exe(window)
        .is_ok_and(|exe| exe.is_some_and(|e| alfred_domain::is_browser(&e)))
}

/// Кнопки, вкладки и поля самого браузера, без содержимого страниц: ради них страницу на тысячи мест
/// читать незачем. `None`: отдельно от страниц они сейчас не читаются.
pub(crate) fn own_parts(
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<Option<Vec<UiElement>>, DesktopError> {
    match hands.outside_documents(window) {
        Ok(own) => Ok(Some(own)),
        Err(DesktopError::UiUnsupported) => Ok(None),
        // Зависшее окно и целиком не прочесть: второй раз столько же не ждём.
        Err(e) => Err(e),
    }
}

/// То же, а если вкладок отдельно от страниц не видно, всё окно. `true`: это части без страниц.
pub(crate) fn own_or_all(
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<(Vec<UiElement>, bool), DesktopError> {
    match own_parts(hands, window)? {
        Some(own) if own.iter().any(|e| e.role == UiRole::Tab) => Ok((own, true)),
        _ => Ok((hands.find(window, &UiQuery::new("", None))?, false)),
    }
}

/// Вкладки верхней полосы окна. Пусто: полосы не видно (полный экран, вертикальные вкладки).
pub(crate) fn strip_tabs(hands: &dyn UiHands, window: WindowRef) -> Result<Vec<Tab>, DesktopError> {
    let (all, own) = own_or_all(hands, window)?;
    Ok(tabs_of(window, all, own))
}

/// Столько ждём полосу окна, которое впереди: только что открытый браузер собирает своё дерево лишь
/// после первого вопроса, и первый ответ у него пустой.
pub(crate) const AWAKES_FRONT: Duration = Duration::from_millis(1200);
/// И окна позади: полосы у него может не быть вовсе, а таких окон несколько.
pub(crate) const AWAKES: Duration = Duration::from_millis(300);

/// [`strip_tabs`], но пустой ответ за `wait` переспрашивается.
pub(crate) fn strip_soon<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    wait: Duration,
) -> Result<Vec<Tab>, DesktopError> {
    soon(ex, wait, || strip_tabs(hands, window))
}

/// Вкладки полосы среди уже прочитанного, слева направо.
pub(crate) fn strip_in(window: WindowRef, all: &[UiElement]) -> Vec<Tab> {
    let few = all
        .iter()
        .filter(|e| matches!(e.role, UiRole::Tab | UiRole::Document));
    let mut strip = tabs_of(window, few.cloned().collect(), false);
    strip.sort_by_key(|t| t.rect.left);
    strip
}

/// Вкладки, чтобы только назвать или открыть, слева направо. Полосы не разобрать (вкладки сбоку, место
/// или номер не названы): берётся всё, что браузер зовёт вкладками вне страниц. Закрывать по такому
/// ответу нельзя: чья рядом кнопка, из него не видно.
pub(crate) fn seen_soon<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    wait: Duration,
) -> Result<Vec<Tab>, DesktopError> {
    soon(ex, wait, || {
        let (all, own) = own_or_all(hands, window)?;
        let mut strip = tabs_of(window, all.clone(), own);
        strip.sort_by_key(|t| t.rect.left);
        if !strip.is_empty() || !own {
            return Ok(strip);
        }
        let tabs = all.into_iter().filter(|e| e.role == UiRole::Tab);
        Ok(tabs
            .map(|el| Tab {
                window,
                rect: el.rect.unwrap_or(NOWHERE),
                el,
            })
            .collect())
    })
}

/// Место, которого браузер не назвал.
const NOWHERE: UiRect = UiRect {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

fn soon<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    wait: Duration,
    look: impl Fn() -> Result<Vec<Tab>, DesktopError>,
) -> Result<Vec<Tab>, DesktopError> {
    /// Чаще спрашивать незачем: дерево собирается сотни миллисекунд.
    const STEP: Duration = Duration::from_millis(150);
    let until = ex.clock.now().saturating_add(wait);
    loop {
        let tabs = look()?;
        if !tabs.is_empty() || ex.clock.now() >= until {
            return Ok(tabs);
        }
        ex.clock.sleep(STEP);
    }
}

/// Вкладки полосы и видимые кнопки, которые что-то закрывают: всё из одного взгляда, иначе место
/// вкладки и место её кнопки были бы из разных мгновений.
pub(crate) fn strip_and_buttons(
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<(Vec<Tab>, Vec<Button>), DesktopError> {
    let closes = |n: &str| {
        let n = n.to_lowercase();
        n.contains("закры") || n.contains("close") || n.contains("schließen")
    };
    let (all, own) = own_or_all(hands, window)?;
    let buttons = all
        .iter()
        .filter(|b| b.role == UiRole::Button && b.enabled && closes(&b.name))
        .filter_map(|b| Some((b.rect.filter(|q| !q.is_empty())?, b.clone())))
        .collect();
    Ok((tabs_of(window, all, own), buttons))
}

/// `own`: `all` прочитано без содержимого страниц.
fn tabs_of(window: WindowRef, all: Vec<UiElement>, own: bool) -> Vec<Tab> {
    // Полоса браузера целиком выше страницы; «вкладки» на странице или сбоку от неё не его.
    // Страница стоит в дереве раньше своих рамок, поэтому берётся первая: место прокрученной
    // рамки (рекламы, видео) может оказаться и выше полосы.
    // Кнопки самого браузера тоже бывают маленькими страницами и стоят вровень с полосой: страница
    // сайта выше двух вкладок.
    let tall = all
        .iter()
        .filter(|e| e.role == UiRole::Tab)
        .filter_map(|e| e.rect.filter(|r| !r.is_empty()))
        .map(|r| r.bottom - r.top)
        .min()
        .unwrap_or_default();
    let page = all
        .iter()
        .filter(|d| d.role == UiRole::Document)
        .find_map(|d| {
            d.rect
                .filter(|r| !r.is_empty() && r.bottom - r.top > 2 * tall)
        })
        .map(|r| r.top);
    let mut tabs: Vec<Tab> = all
        .into_iter()
        .filter(|e| e.role == UiRole::Tab)
        // Вкладка без своего номера неотличима от соседней, вставшей на её место: закрыли бы и ту.
        .filter(UiElement::numbered)
        .filter_map(|el| {
            let rect = el.rect.filter(|r| !r.is_empty())?;
            Some(Tab { window, el, rect })
        })
        .collect();
    let above = |t: &Tab| page.is_none_or(|top| t.rect.bottom <= top);
    let mut loose = false;
    if tabs.iter().any(above) || !own {
        tabs.retain(above);
    } else {
        // Вкладки взяты вне страниц, а страница называет место выше их. 24.12 полоса живого Chrome была
        // пуста при прочитанном окне; похоже на это, но мест в том журнале нет. Вкладки не её, а чьи они,
        // видно, только если стоят одним рядом.
        loose = true;
    }
    let count = tabs.len();
    // Полоса вкладок одна и сверху, «вкладки» внутри страницы ниже. Мера — высота самой
    // вкладки, а не пиксели: при масштабе экрана 200 % всё вдвое больше.
    if let Some(first) = tabs.iter().map(|t| t.rect).min_by_key(|r| r.top) {
        let slack = (first.bottom - first.top) / 2;
        tabs.retain(|t| t.rect.top - first.top <= slack);
    }
    if loose && tabs.len() < count {
        tabs.clear();
    }
    tabs
}

/// В заголовке есть одно из названий: все его слова целиком («вк» не совпадает с «вкусно»).
pub(crate) fn titled(title: &str, names: &str) -> bool {
    let title = title.to_lowercase();
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    names.split(',').any(|name| {
        let name = name.trim().to_lowercase();
        !name.is_empty() && name.split_whitespace().all(|w| words.contains(&w))
    })
}

/// Слово в слово весь заголовок.
const EXACT: usize = 400;
/// Все слова просьбы стоят в заголовке целиком.
const WORDS: usize = 300;
/// Просьба стоит в заголовке куском.
const PART: usize = 200;
/// Все слова просьбы узнаны, пусть в другом падеже или другими буквами.
pub(crate) const WHOLE: usize = 100;

/// Та ли это вкладка наверняка: каждое слово одного из названий стоит в заголовке, пусть в другом
/// падеже или другими буквами.
fn surely(title: &str, names: &str) -> bool {
    let title = title.to_lowercase().replace('ё', "е");
    names.split(',').any(|name| {
        alfred_fuzzy::says(name, &title).is_some()
            && alfred_fuzzy::telling_words(name)
                .iter()
                .all(|said| rooted(said, &title))
    })
}

/// Названа ли эта страница, чтобы её закрыть.
fn named(title: &str, names: &str) -> bool {
    titled(title, names) || surely(title, names)
}

/// Не держится ли сходство на трёх буквах: «сон» и «Соня». Открыть такую вкладку можно, а закрыть нет.
fn rooted(said: &str, title: &str) -> bool {
    /// Короче этого общее начало ещё не общий корень.
    const ROOT: usize = 4;
    let latin = |w: &str| w.chars().any(|c| c.is_ascii_alphabetic());
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| {
            let same = said.chars().zip(w.chars()).take_while(|(a, b)| a == b);
            said == w || latin(said) != latin(w) && alike(said, w) || same.count() >= ROOT
        })
}

/// Насколько заголовок подходит к словам просьбы (названия одного сайта через запятую): выше ближе,
/// ноль не подходит. Меньше [`WHOLE`]: узнана часть слов, не меньше половины: чем подробнее хозяин
/// назвал вкладку, тем вернее в просьбе есть слово не из заголовка.
pub(crate) fn fit(title: &str, query: &str) -> usize {
    let title = title.to_lowercase();
    if titled(&title, query) {
        let whole = query.split(',').any(|n| n.trim().to_lowercase() == title);
        return if whole { EXACT } else { WORDS };
    }
    let split = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let words = split(&title);
    let of = |name: &str| {
        let name = name.trim().to_lowercase();
        if name.chars().count() > 2 && title.contains(&name) {
            return PART;
        }
        let said = alfred_fuzzy::telling_words(&name);
        let known = said
            .iter()
            .filter(|s| words.iter().any(|w| alike(s, w)))
            .count();
        let share = (known * WHOLE).checked_div(said.len()).unwrap_or(0);
        if share * 2 >= WHOLE { share } else { 0 }
    };
    query.split(',').map(of).max().unwrap_or(0)
}

/// То же ли это слово: в другом падеже («погодой») или латиницей («Shopify»).
fn alike(said: &str, written: &str) -> bool {
    /// Короче этого общее начало ещё не общий корень.
    const ROOT: usize = 4;
    /// Сколько букв окончания у слов разные.
    const END: usize = 3;
    if said == written {
        return true;
    }
    let (a, b) = (said.chars().count(), written.chars().count());
    let same = said
        .chars()
        .zip(written.chars())
        .take_while(|(x, y)| x == y)
        .count();
    let numbers = said.chars().chain(written.chars()).any(char::is_numeric);
    if numbers || a.min(b) < 3 {
        return false;
    }
    (same >= ROOT && a.max(b) - same <= END)
        || alfred_fuzzy::same_name(said, written, true)
        || alfred_fuzzy::spoken(written)
            .iter()
            .any(|w| alfred_fuzzy::same_name(said, w, true))
}

pub(crate) fn close<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    tab: &Tab,
) -> ActionOutcome {
    let limit = ex.cfg.press_deadline;
    let id = &tab.el.runtime_id;
    let look = || strip_and_buttons(hands, tab.window).unwrap_or_default();
    // Пока вкладку проверяли, хозяин мог закрыть или передвинуть соседнюю: на прежнем месте стоит
    // уже другая, и её кнопка закрыла бы чужое.
    let (tabs, buttons) = look();
    let Some(here) = tabs.iter().find(|t| t.el.runtime_id == *id) else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    let mut button = own_button(&tabs, &buttons, id, None).cloned();
    if button.is_none() {
        if let Err(e) = hands.act(tab.window, &here.el, &UiOp::Select, limit) {
            return fail(&e);
        }
        // Выбранная вкладка могла стать шире: место кнопки берём заново.
        let (tabs, buttons) = look();
        button = own_button(&tabs, &buttons, id, None).cloned();
    }
    let Some(button) = button else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    if let Err(e) = hands.invoke(tab.window, &button, limit) {
        return fail(&e);
    }
    let deadline = ex.clock.now().saturating_add(ex.cfg.verify_wait);
    loop {
        // Окна нет (вкладка была последней) — тоже закрыта.
        let still = match strip_tabs(hands, tab.window) {
            Ok(tabs) => tabs.iter().any(|t| t.el.runtime_id == *id),
            Err(e) => e != DesktopError::WindowGone,
        };
        if !still {
            return done(&ex.desktop, tab.window, Proof::StateRead);
        }
        // Страница могла спросить «Покинуть сайт?»: не настаиваем и не говорим, что закрыта.
        if ex.clock.now() >= deadline {
            return ActionOutcome::Unknown;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Кнопка закрытия именно этой вкладки: внутри неё и не внутри той, что остаётся.
pub(crate) fn own_button<'b>(
    tabs: &[Tab],
    buttons: &'b [Button],
    id: &[i32],
    keep: Option<&[i32]>,
) -> Option<&'b UiElement> {
    let rect = |id: &[i32]| {
        tabs.iter()
            .find(|t| *t.el.runtime_id == *id)
            .map(|t| t.rect)
    };
    let (mine, kept) = (rect(id)?, keep.and_then(rect));
    buttons
        .iter()
        .filter(|(q, _)| inside(q, &mine) && !kept.is_some_and(|k| inside(q, &k)))
        // Пока полоса едет, кнопка соседа слева может заехать на левый край этой вкладки.
        .filter(|(q, _)| q.right.saturating_mul(2) >= mine.left.saturating_add(mine.right))
        // Кнопок там бывает две (звук и закрытие), закрытие правая.
        .max_by_key(|(q, _)| q.left)
        .map(|(_, b)| b)
}

const fn inside(q: &UiRect, r: &UiRect) -> bool {
    q.left >= r.left && q.right <= r.right && q.top >= r.top && q.bottom <= r.bottom
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use alfred_desktop::{FakeDesktop, FakeUiHands, UiScript};
    use alfred_domain::{ActionId, ActionKind, AppId, Origin, TurnId};

    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};

    /// Пока адрес проверялся, вкладка сдвинулась: закрывается она, а не вставшая на её место.
    #[test]
    fn a_moved_tab_is_closed_and_its_neighbour_stays() {
        let at = |id: i32, name: &str, role, left, width| {
            let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
            e.rect = Some(UiRect {
                left,
                top: 5,
                right: left + width,
                bottom: 25,
            });
            e
        };
        let app = |n: &str| AppId::new(n).unwrap_or_else(|| unreachable!());
        let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
        let window = desk.add_window(app("chrome"));
        let hands = Arc::new(FakeUiHands::new());
        for (id, name, left) in [(1, "Telegram", 200), (2, "Почта", 400)] {
            hands.add(at(id, name, UiRole::Tab, left, 200), UiScript::Done);
            let button = at(id + 100, "Закрыть", UiRole::Button, left + 170, 20);
            hands.add(button, UiScript::Removes(id));
        }
        let ex = Executor::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            ExecConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands));
        // Запомнена там, где теперь стоит «Почта».
        let el = at(1, "Telegram", UiRole::Tab, 400, 200);
        let rect = el.rect.unwrap_or_else(|| unreachable!());
        let tab = Tab { window, el, rect };
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::CloseApp {
                app: app("telegram"),
            },
            origin: Origin::OWNER_VOICE,
        };
        let out = close_logged(&ex, &req, &tab, &CancelToken::new());
        assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
        let left = strip_tabs(&*hands, window).unwrap_or_default();
        let left: Vec<&str> = left.iter().map(|t| &*t.el.name).collect();
        assert_eq!(left, ["Почта"]);
    }

    /// Полоса едет: кнопка соседа слева уже заехала на вкладку, а своя ещё не видна.
    #[test]
    fn the_neighbours_button_is_not_taken_for_its_own() {
        let place = |left, width| UiRect {
            left,
            top: 5,
            right: left + width,
            bottom: 25,
        };
        let part = |id: i32, role, rect| {
            let mut e = UiElement::new(vec![id].into_boxed_slice(), "Закрыть", role, true);
            e.rect = Some(rect);
            (rect, e)
        };
        let (rect, el) = part(1, UiRole::Tab, place(200, 200));
        let window = WindowRef { handle: 1, pid: 1 };
        let tabs = [Tab { window, el, rect }];
        let neighbour = part(101, UiRole::Button, place(205, 20));
        let own = part(102, UiRole::Button, place(370, 20));
        let both = [neighbour, own];
        assert_eq!(own_button(&tabs, &both[..1], &[1], None), None);
        assert_eq!(own_button(&tabs, &both, &[1], None), Some(&both[1].1));
    }

    #[test]
    fn title_matches_whole_words_only() {
        let yt = "ютуб,youtube";
        assert!(titled("(3) Котики - YouTube", yt));
        assert!(!titled("youtuber wiki", yt));
        assert!(!titled("Вкусно и точка", "вк,вконтакте"));
        assert!(titled("Новости | ВКонтакте", "вк,вконтакте"));
        assert!(!titled("Новая вкладка", " , "));
    }

    #[test]
    fn the_closer_title_fits_better() {
        for (title, said, whole) in [
            ("Погода в Берлине", "с погодой", true),
            ("Orders · Shopify", "шопифай", true),
            ("История Гейдельберга - Википедия", "про гейдельберг", true),
            ("Рецепт борща с говядиной", "рецепт борща от бабушки", false),
        ] {
            let got = fit(title, said);
            assert!(got > 0 && (got >= WHOLE) == whole, "{said}: {got}");
        }
        for (title, said) in [
            ("Банк России", "с погодой"),
            ("Почему небо синее", "почта"),
            ("Урок 12", "урок 13 по физике"),
            ("Новая вкладка", " , "),
        ] {
            assert_eq!(fit(title, said), 0, "{said}");
        }
        assert!(fit("Почта", "почта") > fit("Почта Анны", "почта"));
    }

    /// Закрыть можно только ту самую вкладку: похожее слово чужую не закрывает.
    #[test]
    fn a_lookalike_is_not_closed() {
        for (title, said) in [
            ("Погода в Берлине", "погоду"),
            ("Orders · Shopify", "шопифай"),
            ("Договор аренды", "договора"),
        ] {
            assert!(surely(title, said), "{said}: {title}");
        }
        for (title, said) in [
            ("Картина маслом", "карты,карту"),
            ("Соня Иванова", "сон"),
            ("Сон и здоровье", "соню"),
            ("Погоны и петлицы", "погода,погоду"),
            ("Озоновый слой", "озон,ozon"),
            ("Дискуссия", "диск"),
            ("Заказчик: анкета", "заказы"),
            ("Урок 12", "урок 13"),
            ("Новая вкладка", " , "),
        ] {
            assert!(!surely(title, said), "{said}: {title}");
        }
    }
}
