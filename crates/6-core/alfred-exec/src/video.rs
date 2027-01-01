//! Ролик, который открыл Альфред, должен пойти. Прошлый Альфред говорил «включил», когда страница
//! открылась, а ролик стоял: автозапуск запрещён, сайт просит войти.
//!
//! Правила:
//! - пошёл ли он, говорит сама Windows (сеанс плеера), а где она молчит, кнопка «Пауза» на странице;
//! - не пошёл сам: один раз нажимаем его пуск и смотрим снова;
//! - чужое не трогаем: плеер, который стоял на паузе раньше, не запускается, а если хозяин щёлкнул
//!   сам, пуск не нажимается;
//! - так и не пошёл: шаг не вышел, и мозг узнаёт это теми же словами, что хозяин.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::thread::ThreadId;
use std::time::Duration;

use alfred_desktop::{Desktop, OwnerHand, UiElement, UiHands, UiRole};
use alfred_domain::{ActionOutcome, FailReason, WindowRef};
use alfred_system::{Kind, Setting, SettingValue};

use crate::aim::clicks;
use crate::browse::{address_of, browser_parts, page_of};
use crate::services::Detail;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько страница загружается и начинает играть сама.
const STARTS: Duration = Duration::from_secs(4);
/// Столько ждём после нажатого пуска.
const AFTER_PLAY: Duration = Duration::from_secs(3);
const STEP: Duration = Duration::from_millis(250);
/// Столько читаем страницу, когда ролик не пошёл сам.
const LOOK: Duration = Duration::from_secs(1);

/// Первое слово кнопки пуска и паузы: дальше сайты пишут клавишу («Pause (k)»).
const PLAY: &[&str] = &[
    "play",
    "смотреть",
    "воспроизвести",
    "воспроизведение",
    "wiedergabe",
    "wiedergeben",
    "abspielen",
];
const PAUSE: &[&str] = &["pause", "пауза", "приостановить", "pausieren", "anhalten"];

/// Что страница говорит вместо ролика.
const ASKS_LOGIN: &[&str] = &[
    "sign in to confirm",
    "войдите, чтобы подтвердить",
    "войдите в аккаунт, чтобы подтвердить",
    "melde dich an, um",
];
const IS_GONE: &[&str] = &[
    "video unavailable",
    "this video isn't available",
    "видео недоступно",
    "video nicht verfügbar",
];

const STANDS: &str = "ролик открыл, но он не пошёл";
const LOGIN: &str = "ролик открыл, но сайт просит войти: войдите сами";
const GONE: &str = "ролик открыл, но сайт говорит, что он недоступен";

/// Что играло до открытия.
#[derive(Debug)]
struct Before {
    playing: bool,
    track: Option<String>,
    hand: Option<OwnerHand>,
}

/// Ролики, открытые шагами, итог которых ещё не проверен. Независимые шаги идут разом.
#[derive(Debug, Default)]
pub(crate) struct Expected(Mutex<HashMap<ThreadId, Before>>);

impl Expected {
    fn put(&self, before: Before) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(std::thread::current().id(), before);
    }
    fn take(&self) -> Option<Before> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(&std::thread::current().id())
    }
}

/// Сейчас откроется `url`. Это ролик: после шага проверим, пошёл ли он.
pub(crate) fn expect<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, url: &str) {
    if ex.settings.is_some() && alfred_web::is_video(url) {
        ex.video.put(Before {
            playing: plays(ex),
            track: track(ex),
            hand: ex.desktop.owner_hand(),
        });
    }
}

/// Итог шага, который открывал ролик.
pub(crate) fn settle<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    cancel: &CancelToken,
    outcome: ActionOutcome,
) -> ActionOutcome {
    let Some(before) = ex.video.take().filter(|_| outcome.is_success()) else {
        return outcome;
    };
    if wait(ex, &before, STARTS, cancel) {
        return going(ex, outcome);
    }
    // «Стоп»: страница уже открыта, а ролик хозяину больше не нужен.
    if cancel.is_cancelled() {
        return outcome;
    }
    let page = Page::in_front(ex);
    if page.as_ref().is_some_and(|p| p.button(PAUSE).is_some()) {
        return going(ex, outcome);
    }
    // Хозяин ушёл на другую вкладку или страница ещё грузится: «не пошёл» было бы догадкой, и мозг
    // открыл бы ролик второй раз.
    let seen = |p: &Page| p.button(PLAY).is_some() || p.why() != STANDS;
    let Some(page) = page.filter(seen) else {
        ex.put_detail(Detail::VideoUnseen);
        return outcome;
    };
    let untouched = clicks(ex.desktop.owner_hand()) == clicks(before.hand);
    if untouched
        && press_play(ex, &before, &page)
        && (wait(ex, &before, AFTER_PLAY, cancel)
            || Page::in_front(ex).is_some_and(|p| p.button(PAUSE).is_some()))
    {
        return going(ex, outcome);
    }
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: page.why().to_owned(),
    })
}

fn going<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    outcome: ActionOutcome,
) -> ActionOutcome {
    ex.put_detail(Detail::VideoPlays);
    outcome
}

fn plays<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> bool {
    let read = |s: &dyn crate::SystemSettings| s.read(Kind::Playing);
    ex.settings.as_deref().map(read) == Some(Ok(SettingValue::Bool(true)))
}

fn track<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> Option<String> {
    match ex.settings.as_deref()?.read(Kind::Track) {
        Ok(SettingValue::Id(title)) if !title.trim().is_empty() => Some(title),
        _ => None,
    }
}

/// Плеер говорит уже о другом, чем до открытия.
fn new_track<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, before: &Before) -> bool {
    let now = track(ex);
    now.is_some() && now != before.track
}

/// Играет ли именно открытое: до него было тихо, или играет другое, или это название стоит в
/// заголовке окна впереди (тот же ролик открыли ещё раз).
fn ours<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, before: &Before) -> bool {
    plays(ex)
        && (!before.playing || new_track(ex, before) || {
            let title = ex
                .front_browser()
                .and_then(|w| ex.desktop.window_title(w).ok().flatten());
            title
                .zip(track(ex))
                .is_some_and(|(title, track)| title.contains(&*track))
        })
}

fn wait<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    before: &Before,
    limit: Duration,
    cancel: &CancelToken,
) -> bool {
    let until = ex.clock.now().saturating_add(limit);
    loop {
        if ours(ex, before) {
            return true;
        }
        if cancel.is_cancelled() || ex.clock.now() >= until {
            return false;
        }
        ex.clock.sleep(STEP);
    }
}

/// Нажать пуск: кнопкой на странице, а нет её, через Windows, если у неё появился новый плеер.
fn press_play<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    before: &Before,
    page: &Page,
) -> bool {
    if let Some(play) = page.button(PLAY)
        && let Some(hands) = ex.hands.as_deref()
    {
        return hands
            .invoke(page.window, play, ex.cfg.press_deadline)
            .is_ok();
    }
    // Прежнее, что стояло на паузе у хозяина, так не запустить.
    new_track(ex, before)
        && ex
            .settings
            .as_deref()
            .is_some_and(|s| s.apply(&Setting::Playing(true)).is_ok())
}

/// Страница ролика впереди: её кнопки и надписи.
struct Page {
    window: WindowRef,
    parts: Vec<UiElement>,
}

impl Page {
    /// `None`: впереди не она, хозяин ушёл в другое окно или вкладку.
    fn in_front<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> Option<Self> {
        let hands: &dyn UiHands = ex.hands.as_deref()?;
        let window = ex.front_browser()?;
        let address = address_of(hands, window, ex.cfg.press_deadline).ok()??;
        if !alfred_web::is_video(&address) {
            return None;
        }
        let page = page_of(&browser_parts(hands, window).ok()?)?.clone();
        let parts = hands.inside(window, &page, LOOK).ok()?;
        Some(Self { window, parts })
    }

    fn button(&self, words: &[&str]) -> Option<&UiElement> {
        self.parts.iter().find(|e| {
            let name = e.name.to_lowercase();
            let mut said = name
                .split(|c: char| !c.is_alphabetic())
                .filter(|w| !w.is_empty());
            let first = said.next().unwrap_or_default();
            // «Смотреть позже» и «Play all» это не пуск: после слова бывает только клавиша.
            e.role == UiRole::Button
                && words.contains(&first)
                && said.all(|w| w.chars().count() == 1)
        })
    }

    fn why(&self) -> &'static str {
        let says = |marks: &[&str]| {
            self.parts.iter().any(|e| {
                let name = e.name.to_lowercase();
                marks.iter().any(|m| name.contains(m))
            })
        };
        if says(ASKS_LOGIN) {
            LOGIN
        } else if says(IS_GONE) {
            GONE
        } else {
            STANDS
        }
    }
}
