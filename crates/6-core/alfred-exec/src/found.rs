//! Поиск и его результаты: всё это в браузере хозяина. Он видит выдачу своей вкладкой, а Альфред
//! читает её там же глазами окна, поэтому «второй результат» у обоих один и тот же.
//!
//! Правила:
//! - читается только та выдача, которую открыла эта просьба: тот же поисковик и те же слова;
//! - хозяин щёлкнул сам: дальше не читаем, вкладку мог сменить он;
//! - на странице ничего не нажимается: результат открывается новой вкладкой по своему адресу, а
//!   выдача остаётся;
//! - не прочиталась (проверка «вы не робот», согласие, другой браузер): поиск у хозяина открыт, а
//!   мозг узнаёт, что второй раз искать незачем.

use std::time::Duration;

use alfred_desktop::{Desktop, UiElement, UiHands, UiRole};
use alfred_domain::{ActionOutcome, FailReason, ResultPick, WebEngine, WindowRef};
use alfred_web::{Pick, SearchEngine, SerpItem, is_search_page, pick_result, same_search};

use crate::aim::clicks;
use crate::browse::{browser_parts, page_of};
use crate::screen::page::{private_button, private_mark};
use crate::services::{Detail, HandsError, WebHands};
use crate::world::results;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько ждём, пока выдача откроется.
const OPEN_WAIT: Duration = Duration::from_secs(6);
const STEP: Duration = Duration::from_millis(150);
/// Столько читаем ссылки страницы за один взгляд.
const LOOK: Duration = Duration::from_secs(1);
/// Ссылок страницы, у которых спрашиваем адрес: меню и результаты первого экрана.
const MAX_LINKS: usize = 120;
/// Знаков текста выдачи: из них мозгу уходят описания результатов.
const TEXT_CHARS: usize = 6000;
/// Столько «открой третий» относится к прошлой выдаче, когда впереди уже другая страница.
const KEPT: Duration = Duration::from_mins(10);

/// Последняя выдача и когда её прочитали.
pub(crate) type Last = Option<(Duration, Vec<SerpItem>)>;

pub(crate) const fn engine_of(engine: WebEngine) -> SearchEngine {
    match engine {
        WebEngine::Google => SearchEngine::Google,
        WebEngine::Yandex => SearchEngine::Yandex,
        WebEngine::YouTube => SearchEngine::YouTube,
        WebEngine::Bing => SearchEngine::Bing,
        WebEngine::DuckDuckGo => SearchEngine::DuckDuckGo,
    }
}

/// Показать хозяину поиск и прочитать, что нашлось.
pub(crate) fn search<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    w: &dyn WebHands,
    (engine, query): (WebEngine, &str),
    cancel: &CancelToken,
) -> ActionOutcome {
    let hand = clicks(ex.desktop.owner_hand());
    let opened = w.search(engine, query);
    *lock(ex) = None;
    if opened.is_ok()
        && let Some(hands) = ex.hands.as_deref()
        && let Ok(address) = alfred_web::search_url(engine_of(engine), query)
    {
        let until = ex.clock.now() + OPEN_WAIT;
        let going = || {
            !cancel.is_cancelled()
                && ex.clock.now() < until
                && clicks(ex.desktop.owner_hand()) == hand
        };
        let shown = shown_results(ex, hands, |now| same_search(&address, now), going);
        ex.put_detail(match shown {
            Some((items, text)) => {
                let told = results(&items, &text);
                *lock(ex) = Some((ex.clock.now(), items));
                Detail::Results(told)
            }
            None => Detail::SearchShown,
        });
    }
    Executor::<D, C, L>::opened(opened)
}

/// Открыть у хозяина результат, который он назвал.
pub(crate) fn open<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    w: &dyn WebHands,
    pick: &ResultPick,
) -> ActionOutcome {
    let pick = match pick {
        ResultPick::Nth(n) => Pick::Nth(usize::from(*n)),
        ResultPick::NthVideo(n) => Pick::NthVideo(usize::from(*n)),
        ResultPick::Words(words) => Pick::Words(words.as_str()),
        ResultPick::Visited(words) => {
            return match w.visited(words.as_str()) {
                Some(url) => {
                    crate::video::expect(ex, &url);
                    Executor::<D, C, L>::opened(w.show(&url))
                }
                None => ActionOutcome::Failed(FailReason::NotFound),
            };
        }
    };
    // Выдача перед хозяином важнее прошлой: он мог открыть её сам.
    let live = ex
        .hands
        .as_deref()
        .and_then(|hands| look(ex, hands, is_search_page))
        .map(|(_, _, items)| items)
        .filter(|items| !items.is_empty());
    let kept = || {
        let last = lock(ex);
        let (at, items) = last.as_ref()?;
        (ex.clock.now() < *at + KEPT).then(|| items.clone())
    };
    let Some(items) = live.or_else(kept) else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    match pick_result(&items, &pick) {
        Ok(item) => {
            let url = item.href.expose();
            crate::video::expect(ex, url);
            // Из частного окна страница в обычную историю не попадает.
            if in_private(ex) {
                return w
                    .show_window(url, true)
                    .map_or_else(crate::world::failed, |()| {
                        crate::world::done("web", alfred_domain::Proof::Dispatched)
                    });
            }
            Executor::<D, C, L>::opened(w.show(url))
        }
        Err(_) => ActionOutcome::Failed(FailReason::NotFound),
    }
}

/// Сайт управления, на который смотрит хозяин, открыть в окне Альфреда: изучать и заполнять его код
/// может только там. Хозяин входит в нём сам, поэтому окно видно.
pub(crate) fn work_there<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    w: &dyn WebHands,
    here: bool,
) -> Result<(), HandsError> {
    // Дело уже идёт на странице Альфреда: она и нужна.
    if ex.on_site() {
        return Ok(());
    }
    let Some((window, hands)) = ex.front_browser().zip(ex.hands.as_ref()) else {
        return Ok(());
    };
    let Some(address) = ex.address_in(hands, window) else {
        return Ok(());
    };
    let title = ex.desktop.window_title(window).ok().flatten();
    if crate::screen::page::private_site(&address, title.as_deref().unwrap_or_default()) {
        return Ok(());
    }
    w.work_on(&address, here)
}

/// Впереди частное окно браузера.
fn in_private<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> bool {
    let Some((window, hands)) = ex.front_browser().zip(ex.hands.as_deref()) else {
        return false;
    };
    let title = ex.desktop.window_title(window).ok().flatten();
    title.is_some_and(|t| private_mark(&t))
        || browser_parts(hands, window).is_ok_and(|all| all.iter().any(private_button))
}

fn lock<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> std::sync::MutexGuard<'_, Last> {
    ex.found
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Дождаться выдачи впереди: результаты и её текст. `ours`: та ли это страница.
fn shown_results<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    ours: impl Fn(&str) -> bool,
    going: impl Fn() -> bool,
) -> Option<(Vec<SerpItem>, String)> {
    let mut before: Vec<SerpItem> = Vec::new();
    while going() {
        let now = look(ex, hands, &ours);
        // Страница приходит по частям: верим ей, когда два взгляда подряд увидели одно.
        if let Some((window, page, items)) = now {
            if !items.is_empty() && items == before {
                return Some((items, text_of(hands, window, &page)));
            }
            before = items;
        }
        ex.clock.sleep(STEP);
    }
    None
}

/// Один взгляд на страницу впереди.
fn look<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    ours: impl Fn(&str) -> bool,
) -> Option<(WindowRef, UiElement, Vec<SerpItem>)> {
    let window = ex.front_browser()?;
    let address = ex.address_in(ex.hands.as_ref()?, window)?;
    if !ours(&address) {
        return None;
    }
    let page = page_of(&browser_parts(hands, window).ok()?)?.clone();
    let inside = hands.inside(window, &page, LOOK).ok()?;
    let links: Vec<(Box<str>, Box<str>)> = inside
        .into_iter()
        .filter(|e| e.role == UiRole::Hyperlink && !e.name.trim().is_empty())
        .take(MAX_LINKS)
        .filter_map(|e| {
            let state = hands.read(window, &e, ex.cfg.press_deadline).ok()?;
            Some((e.name, state.value?))
        })
        .collect();
    let items = alfred_web::results_in(&address, &links);
    Some((window, page, items))
}

fn text_of(hands: &dyn UiHands, window: WindowRef, page: &UiElement) -> String {
    let text = hands.open_text(window, Some(page), TEXT_CHARS, LOOK);
    text.ok()
        .flatten()
        .map_or_else(String::new, |t| t.text.to_string())
}
