//! Запомненная страница: её адрес у окна впереди по слову хозяина и сверка после открытия.
//! Нажатий здесь нет: адрес только открывается вкладкой у хозяина. В журнал он не пишется.

use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_domain::WindowRef;
use alfred_pages::{asks_login, keepable, same_page, site_of};
use alfred_web::readable_address;

use super::address::{Address, page_title};
use super::{PageGate, PageRefusal};
use crate::screen::leave::Leave;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько ждём страницу после открытия.
const OPEN_WAIT: Duration = Duration::from_secs(8);
const LOOK_STEP: Duration = Duration::from_millis(250);
/// Страница должна простоять столько взглядов подряд: адрес браузер ставит раньше, чем сайт
/// ответил, а переадресация бывает в несколько шагов.
const SETTLED: u8 = 4;

/// Страница, которую хозяин просит запомнить.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontAddress {
    /// Впереди не браузер.
    NoBrowser,
    /// Страница личная или её адреса не видно.
    Refused(PageRefusal),
    /// В адресе есть кусок, который может быть ключом или именем.
    Unfit,
    /// Можно запомнить.
    Fit(KeptUrl),
}

/// Адрес, который можно запомнить и открыть. В отладочную печать не попадает.
#[derive(Clone, PartialEq, Eq)]
pub struct KeptUrl(String);

impl std::fmt::Debug for KeptUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeptUrl(…)")
    }
}

impl KeptUrl {
    /// Единственный вход: одни правила перед записью и перед каждым открытием.
    #[must_use]
    pub fn check(url: &str) -> Option<Self> {
        let url = keepable(url)?;
        let own = Address::Site(url.clone());
        (readable_address(&url) && !own.private("")).then_some(Self(url))
    }

    /// Сам адрес.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Что оказалось во вкладке после открытия.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    /// Та самая страница.
    There,
    /// Сайт просит войти.
    Login,
    /// На том же сайте открылось другое, или страницы больше нет.
    Elsewhere,
    /// Вкладка открыта, а что в ней, проверить не вышло.
    Unseen,
    /// Браузер адрес не принял.
    NotOpened,
}

/// По заголовку видно, что сайт просит войти.
pub(super) fn titled_login(title: &str) -> bool {
    let low = title.to_lowercase();
    ["sign in", "log in"].iter().any(|m| low.contains(m))
        || low
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| ["login", "anmelden", "anmeldung", "вход", "войти"].contains(&w))
}

/// Пустая вкладка: так её называет сам браузер.
pub(super) fn empty_tab(title: &str) -> bool {
    let page = page_title(title).trim().to_lowercase();
    page.starts_with("about:") || ["новая вкладка", "new tab", "neuer tab"].contains(&&*page)
}

/// Заголовка у страницы ещё нет: вкладка пустая или вместо него стоит адрес.
fn loading(title: &str, url: &KeptUrl) -> bool {
    let page = page_title(title).trim().to_lowercase();
    let blank = [
        "",
        "без названия",
        "untitled",
        "unbenannt",
        "загрузка",
        "loading",
    ];
    let bare = page.trim_end_matches(['.', '…']);
    blank.contains(&bare)
        || empty_tab(title)
        || page.contains("://")
        || (!page.contains(char::is_whitespace)
            && (page.contains('/') || page.trim_start_matches("www.") == site_of(url.as_str())))
}

/// По заголовку видно, что страницы больше нет.
fn missing(title: &str) -> bool {
    let low = title.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric())
        .any(|w| w == "404")
        || ["не найден", "not found", "nicht gefunden"]
            .iter()
            .any(|m| low.contains(m))
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Адрес страницы впереди, прочитанный один раз.
    pub fn front_address(&self) -> FrontAddress {
        let front = self.desktop.foreground().ok().flatten();
        let Some((hands, window)) = self.hands.as_ref().zip(front) else {
            return FrontAddress::NoBrowser;
        };
        if !self.browser_in(window) {
            return FrontAddress::NoBrowser;
        }
        let gate = match self.open_page(hands, window, Leave::asked(self.safety)) {
            Ok(gate) => gate,
            Err(why) => return FrontAddress::Refused(why),
        };
        // Пока адрес читался, хозяин мог уйти на другую страницу.
        if !self.same_page(hands, window, &gate) {
            return FrontAddress::Refused(PageRefusal::NoAddress);
        }
        // Прочесть урок внутри кабинета можно, запомнить его адрес нельзя.
        if gate.address.private(&gate.title) {
            return FrontAddress::Refused(PageRefusal::Private);
        }
        let Address::Site(url) = &gate.address else {
            return FrontAddress::Unfit;
        };
        if asks_login(url) {
            return FrontAddress::Refused(PageRefusal::Login);
        }
        KeptUrl::check(url).map_or(FrontAddress::Unfit, FrontAddress::Fit)
    }

    /// Открыть запомненное вкладкой у хозяина и посмотреть, туда ли попали. Чужой адрес не
    /// читается: стоит хозяину нажать что угодно, сверка кончается. Слежение за рукой включает
    /// вызывающий ([`Self::turn_events`]).
    pub fn open_kept(&self, url: &KeptUrl, cancel: &CancelToken) -> Landed {
        let Some(web) = self.web.as_deref() else {
            return Landed::NotOpened;
        };
        let before = self.front_title();
        let hand = self.desktop.owner_hand();
        if web.show_owner(url.as_str()).is_err() {
            return Landed::NotOpened;
        }
        let until = self.clock.now() + OPEN_WAIT;
        let mut last: Option<(Landed, Box<str>)> = None;
        let mut times = 0;
        while self.clock.now() < until && !cancel.is_cancelled() {
            self.clock.sleep(LOOK_STEP);
            // Рука не видна: ушёл ли хозяин, неизвестно.
            if hand.is_none() || self.desktop.owner_hand() != hand {
                return Landed::Unseen;
            }
            let Some((window, title)) = self.front_title() else {
                continue;
            };
            let Some(hands) = self.hands.as_ref().filter(|_| self.browser_in(window)) else {
                continue;
            };
            // Пока страница грузится, её адрес ничего не обещает.
            if loading(&title, url) {
                last = None;
                continue;
            }
            let gate =
                self.open_page_within(hands, window, Leave::asked(self.safety), Duration::ZERO);
            let now = match gate {
                Ok(gate) if page_is(&gate, url) && missing(&title) => Landed::Elsewhere,
                Ok(gate) if page_is(&gate, url) => Landed::There,
                // Прежняя страница хозяина ещё впереди: её адрес ни о чём не говорит.
                _ if before.as_ref() == Some(&(window, title.clone())) => continue,
                Ok(gate) => landed(&gate, url),
                Err(PageRefusal::Login) => Landed::Login,
                // Страницу входа по заголовку принимают за личный кабинет.
                Err(PageRefusal::Private) if titled_login(&title) => Landed::Login,
                Err(_) => Landed::Unseen,
            };
            let same = last.as_ref() == Some(&(now, title.clone()));
            times = if same { times + 1 } else { 1 };
            if times >= SETTLED && now != Landed::Unseen {
                return now;
            }
            last = Some((now, title));
        }
        Landed::Unseen
    }

    pub(super) fn front_title(&self) -> Option<(WindowRef, Box<str>)> {
        let window = self.desktop.foreground().ok().flatten()?;
        let title = self.desktop.window_title(window).ok().flatten()?;
        Some((window, title))
    }
}

fn page_is(gate: &PageGate, url: &KeptUrl) -> bool {
    matches!(&gate.address, Address::Site(now) if same_page(url.as_str(), now))
}

/// Не та страница: просьба войти это не переезд, а чужой узел бывает общим входом нескольких
/// сайтов, поэтому о нём ничего не утверждаем.
fn landed(gate: &PageGate, url: &KeptUrl) -> Landed {
    match &gate.address {
        Address::Site(now) if asks_login(now) => Landed::Login,
        Address::Site(now) if site_of(now) == site_of(url.as_str()) => Landed::Elsewhere,
        _ => Landed::Unseen,
    }
}
