//! «Войди в мой аккаунт»: вход на страницу в браузере хозяина. Пароль подставляет сам браузер.
//!
//! Поле пароля здесь только находят и ставят в него курсор: его значение не читается и никуда не
//! пишется. Подставленное браузер отдаёт сайту лишь после настоящей клавиши или щелчка по странице
//! (до того поле для сайта пустое), поэтому вход отправляет `Enter` из поля пароля, а не нажатие
//! кнопки через программу чтения экрана.
//!
//! - банк остаётся хозяину, пока таблица защиты не говорит иначе;
//! - где рядом удаляют, платят или заводят новый пароль, `Enter` не нажимается;
//! - пароль отправляется один раз: второй неверный мог бы закрыть аккаунт;
//! - стоит хозяину тронуть клавиши или мышь, дальше ведёт он.

use std::time::{Duration, Instant};

use alfred_desktop::{Desktop, UiElement, UiHands, UiOp, UiRect, UiRole};
use alfred_domain::{Guard, Reversibility, Stand, WindowRef, found_on_site};
use alfred_pages::{asks_login, site_of};

use super::address::{Address, page_title, private_mark, within};
use super::kept::titled_login;
use super::{Place, address, page_of, password_field};
use crate::screen::{LOOK_WAIT, browser_soon};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Весь вход: сайт, страница имени, страница пароля и ответ сайта.
const WHOLE: Duration = Duration::from_secs(40);
/// Столько ждём, что страница ответит на шаг.
const ANSWER: Duration = Duration::from_secs(8);
const LOOK_STEP: Duration = Duration::from_millis(250);
/// Столько взглядов подряд страница должна быть одной и той же: поля приходят по частям.
const SETTLED: u8 = 3;
/// Пустая страница это чаще всего ещё не пришедшая: «вошёл» и «не понял» говорим не сразу.
const EMPTY: u8 = 8;
const EMPTY_LOGIN: u8 = 24;
/// Браузер ставит курсор не мгновенно.
const FOCUS_LOOKS: u8 = 10;
const FOCUS_STEP: Duration = Duration::from_millis(50);
/// Подпись кнопки входа длиннее не бывает.
const LABEL_CHARS: usize = 32;
const SEND: &str = "enter";
/// Раскрывает подсказку браузера с сохранёнными аккаунтами.
const SUGGEST: &str = "down";

/// Чем кончился вход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedIn {
    /// Пароль отправлен, и страница входа ушла.
    In,
    /// Входить некуда: ни полей, ни кнопки входа не видно.
    NothingToDo,
    /// Сайт просит код.
    Code,
    /// Имени в поле нет: подсказка браузера раскрыта, аккаунт выбирает хозяин.
    PickAccount,
    /// Пароль отправлен, а страница входа осталась.
    Stayed,
    /// Здесь заводят или меняют пароль.
    NewPassword,
    /// Рядом с паролем удаляют, платят или отправляют.
    Risky,
    /// Банк.
    Bank,
    /// Частное окно: сохранённых паролей там нет.
    PrivateWindow,
    /// Хозяин взялся сам.
    Owner,
    /// Хозяин сказал «стоп».
    Cancelled,
    /// Впереди не браузер.
    NoBrowser,
    /// Браузер адрес не принял.
    NotOpened,
    /// Курсор в поле поставить не вышло.
    NoFocus,
    /// Страницу разглядеть не удалось.
    Unseen,
}

/// Что на странице просит сделать вход.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asks {
    /// Одно поле пароля и кнопка входа.
    Password(UiElement),
    /// Поле имени на странице входа.
    Name(UiElement),
    /// Ссылка или кнопка «Войти».
    Button(UiElement),
    Code,
    NewPassword,
    Risky,
    Nothing,
}

impl Asks {
    /// Тот же ли это шаг: места элементов между взглядами меняются.
    fn same(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// «Войти», «Sign in», но не «Войти через Google»: там другой аккаунт. И не «Войти и оплатить».
fn enters(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let begins = matches!(
        words[..],
        [
            "войти" | "вход" | "login" | "signin" | "anmelden" | "einloggen",
            ..
        ] | ["log" | "sign", "in", ..]
    );
    let other = [
        "через",
        "with",
        "mit",
        "по",
        "without",
        "без",
        "ohne",
        "using",
    ];
    let harmless = found_on_site(name, false) == Reversibility::Reversible;
    begins
        && harmless
        && low.chars().count() <= LABEL_CHARS
        && !words.iter().any(|w| other.contains(w))
}

/// Кнопка, которая ведёт вход дальше.
fn goes_on(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    enters(name)
        || [
            "далее",
            "продолжить",
            "next",
            "continue",
            "weiter",
            "fortfahren",
        ]
        .contains(&&*low)
}

fn field(el: &UiElement, marks: &[&str]) -> bool {
    let low = el.name.to_lowercase();
    matches!(el.role, UiRole::Edit | UiRole::ComboBox) && marks.iter().any(|m| low.contains(m))
}

fn name_field(el: &UiElement) -> bool {
    const NAMES: &[&str] = &[
        "почт",
        "mail",
        "телефон",
        "phone",
        "telefon",
        "логин",
        "login",
        "username",
        "user name",
        "имя пользователя",
        "benutzer",
        "аккаунт",
        "account",
    ];
    field(el, NAMES)
}

/// Слово о коде стоит целиком или в конце слова: «Bestätigungscode», но не «Unicode text».
pub(super) fn code_field(el: &UiElement) -> bool {
    const CODES: &[&str] = &["код", "кода", "otp", "totp"];
    const OTHER: &[&str] = &[
        "промо",
        "promo",
        "индекс",
        "postal",
        "zip",
        "country",
        "стран",
        "unicode",
        "barcode",
        "штрих",
        "postcode",
    ];
    // Строка переписки: «Message #code», «Написать @code». Там код увидят другие.
    const CHAT: &[&str] = &["message ", "сообщение ", "написать ", "nachricht "];
    let low = el.name.to_lowercase();
    if low.contains('#') || CHAT.iter().any(|c| low.starts_with(c)) {
        return false;
    }
    let mut words = low.split(|c: char| !c.is_alphanumeric());
    matches!(el.role, UiRole::Edit | UiRole::ComboBox)
        && words.any(|w| CODES.contains(&w) || w.ends_with("code"))
        && !OTHER.iter().any(|o| low.contains(o))
}

/// Чего просит страница. `login`: по адресу или заголовку это вход, или пароль уже отправлен.
fn asks(page: &[&UiElement], login: bool) -> Asks {
    let live = |e: &&&UiElement| e.enabled;
    let button = |e: &&&UiElement| matches!(e.role, UiRole::Button);
    let passwords: Vec<_> = page.iter().filter(|e| password_field(e)).collect();
    let risky = || {
        page.iter()
            .filter(button)
            .any(|e| !goes_on(&e.name) && found_on_site(&e.name, false) > Reversibility::Reversible)
    };
    match passwords[..] {
        [one] => {
            // «Введите пароль, чтобы удалить аккаунт. Продолжить» это не вход.
            let goes = page
                .iter()
                .filter(button)
                .any(|e| enters(&e.name) || login && goes_on(&e.name));
            return if risky() || !goes {
                Asks::Risky
            } else {
                Asks::Password((*one).clone())
            };
        }
        [] => {}
        _ => return Asks::NewPassword,
    }
    if login {
        if page.iter().any(|e| code_field(e)) {
            return Asks::Code;
        }
        if let Some(name) = page.iter().filter(live).find(|e| name_field(e)) {
            return if risky() {
                Asks::Risky
            } else {
                Asks::Name((*name).clone())
            };
        }
    }
    page.iter()
        .filter(live)
        .find(|e| matches!(e.role, UiRole::Button | UiRole::Hyperlink) && enters(&e.name))
        .map_or(Asks::Nothing, |e| Asks::Button((*e).clone()))
}

/// Сайт, который открывается, и что стояло впереди до него.
type Opening = (String, Option<(WindowRef, Box<str>)>);

/// Страница на один взгляд.
struct Glance {
    window: WindowRef,
    title: Box<str>,
    asks: Asks,
    /// По адресу или заголовку это ещё страница входа.
    login: bool,
}

/// Сайт (или программа, см. `mail_code.rs`) в окне впереди и то, что на его странице видно.
pub(super) struct SiteFront {
    pub(super) window: WindowRef,
    pub(super) title: Box<str>,
    pub(super) url: String,
    pub(super) inside: Vec<UiElement>,
    /// Все поля ввода страницы, и те, что за краем экрана.
    pub(super) fields: Vec<UiElement>,
    /// Место страницы на экране.
    pub(super) page: Option<UiRect>,
}

/// Чем кончился взгляд, если шага нет.
pub(super) enum Blind {
    /// Ещё грузится.
    Later,
    Stop(SignedIn),
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Войти в аккаунт: на странице впереди или на сайте `url`, который откроется вкладкой у
    /// хозяина. Слежение за рукой включает вызывающий ([`Self::turn_events`]).
    pub fn sign_in(&self, url: Option<&str>, cancel: &CancelToken) -> SignedIn {
        if url.is_some_and(|u| self.bank(&Address::Site(u.to_owned()), "")) {
            return SignedIn::Bank;
        }
        let before = self.front_title();
        let hand = self.desktop.owner_hand();
        match url {
            Some(url)
                if self
                    .web
                    .as_deref()
                    .is_none_or(|w| w.show_owner(url).is_err()) =>
            {
                return SignedIn::NotOpened;
            }
            None if self.front_browser().is_none() => return SignedIn::NoBrowser,
            _ => {}
        }
        // Пока новая вкладка не пришла, впереди прежняя страница: на ней ничего не нажимаем.
        let waits = url.map(|url| (site_of(url), before));
        let until = self.clock.now() + WHOLE;
        let mut last: Option<Glance> = None;
        let (mut times, mut sent) = (0, false);
        let mut done: Option<(Asks, Box<str>, Duration)> = None;
        while self.clock.now() < until {
            if cancel.is_cancelled() {
                return SignedIn::Cancelled;
            }
            if self.desktop.owner_hand() != hand {
                return SignedIn::Owner;
            }
            let now = match self.login_glance(waits.as_ref(), sent) {
                Ok(now) => now,
                Err(Blind::Stop(why)) => return why,
                Err(Blind::Later) => {
                    times = 0;
                    self.clock.sleep(LOOK_STEP);
                    continue;
                }
            };
            let same = last
                .as_ref()
                .is_some_and(|l| l.title == now.title && l.asks.same(&now.asks));
            times = if same { times + 1 } else { 1 };
            // На прошлый шаг страница ещё не ответила.
            let waiting = done.as_ref().filter(|(step, title, _)| {
                step.same(&now.asks) && (*title == now.title || matches!(step, Asks::Password(_)))
            });
            if let Some((step, _, at)) = waiting {
                if self.clock.now() >= *at {
                    return match step {
                        Asks::Password(_) => SignedIn::Stayed,
                        _ => SignedIn::Unseen,
                    };
                }
            } else if times
                >= match now.asks {
                    Asks::Nothing if now.login => EMPTY_LOGIN,
                    Asks::Nothing => EMPTY,
                    _ => SETTLED,
                }
            {
                match self.step(&now, sent, hand) {
                    // «Войти» нажато, полей нет: вошёл ли браузер сам, по странице не понять.
                    Err(SignedIn::NothingToDo) if done.is_some() => return SignedIn::Unseen,
                    Err(end) => return end,
                    Ok(()) => {
                        sent |= matches!(now.asks, Asks::Password(_));
                        let at = self.clock.now() + ANSWER;
                        done = Some((now.asks.clone(), now.title.clone(), at));
                        times = 0;
                    }
                }
            }
            last = Some(now);
            self.clock.sleep(LOOK_STEP);
        }
        SignedIn::Unseen
    }

    /// Один шаг входа. `Err`: дальше идти незачем или нельзя.
    fn step(
        &self,
        now: &Glance,
        sent: bool,
        hand: Option<alfred_desktop::OwnerHand>,
    ) -> Result<(), SignedIn> {
        let Some(hands) = self.hands.as_deref() else {
            return Err(SignedIn::NoBrowser);
        };
        let limit = self.cfg.press_deadline;
        let still = || {
            self.desktop.owner_hand() == hand
                && self.front_title() == Some((now.window, now.title.clone()))
        };
        let key = |keys: &str| {
            if !still() {
                return Err(SignedIn::Owner);
            }
            hands
                .send_sequence(now.window, keys)
                .map_err(|_| SignedIn::NoFocus)
        };
        match &now.asks {
            // Второй раз пароль не отправляется никогда.
            Asks::Password(_) if sent => Err(SignedIn::Stayed),
            Asks::Password(el) => {
                focus(hands, now.window, el, limit)?;
                if !self.focus_came(|| hands.focused_is_password() == Ok(true)) {
                    return Err(SignedIn::NoFocus);
                }
                key(SEND)
            }
            Asks::Name(el) => {
                let typed = hands.read(now.window, el, limit).ok().and_then(|s| s.value);
                focus(hands, now.window, el, limit)?;
                let there = || hands.focused_runtime_id() == Ok(Some(el.runtime_id.clone()));
                if !self.focus_came(there) {
                    return Err(SignedIn::NoFocus);
                }
                if typed.is_some_and(|t| !t.trim().is_empty()) {
                    return key(SEND);
                }
                key(SUGGEST)?;
                Err(SignedIn::PickAccount)
            }
            Asks::Button(el) => hands
                .invoke(now.window, el, limit)
                .map(drop)
                .map_err(|_| SignedIn::Unseen),
            Asks::Code => Err(SignedIn::Code),
            Asks::NewPassword => Err(SignedIn::NewPassword),
            Asks::Risky => Err(SignedIn::Risky),
            // «Я не робот», выбор способа и всё незнакомое.
            Asks::Nothing if now.login => Err(SignedIn::Unseen),
            Asks::Nothing if sent => Err(SignedIn::In),
            Asks::Nothing => Err(SignedIn::NothingToDo),
        }
    }

    pub(super) fn focus_came(&self, there: impl Fn() -> bool) -> bool {
        (0..FOCUS_LOOKS).any(|_| {
            let came = there();
            if !came {
                self.clock.sleep(FOCUS_STEP);
            }
            came
        })
    }

    /// Посмотреть на страницу впереди. `waits`: какой сайт открывается и что было до него.
    fn login_glance(&self, waits: Option<&Opening>, sent: bool) -> Result<Glance, Blind> {
        let now = self.site_front()?;
        let front = (now.window, now.title);
        if waits.is_some_and(|(site, before)| {
            before.as_ref() == Some(&front) && *site != site_of(&now.url)
        }) {
            return Err(Blind::Later);
        }
        let login = asks_login(&now.url) || titled_login(page_title(&front.1));
        Ok(Glance {
            asks: asks(&now.inside.iter().collect::<Vec<_>>(), login || sent),
            login,
            window: front.0,
            title: front.1,
        })
    }

    /// Обычный сайт впереди: ни банка, ни частного окна.
    pub(super) fn site_front(&self) -> Result<SiteFront, Blind> {
        let (window, title) = self.front_title().ok_or(Blind::Later)?;
        let hands = self.hands.as_ref().ok_or(Blind::Later)?;
        if !self.browser_in(window) {
            return Err(Blind::Later);
        }
        if private_mark(&title) {
            return Err(Blind::Stop(SignedIn::PrivateWindow));
        }
        let until = Instant::now() + LOOK_WAIT;
        let seen = browser_soon(hands, window, LOOK_WAIT);
        let page = page_of(hands, window, &seen, until).ok().flatten().cloned();
        let page = page.ok_or(Blind::Later)?;
        let place = Place::of(Some(page.clone()), &seen.all);
        let at = address(hands, window, &place, until).map_err(|_| Blind::Later)?;
        if self.bank(&at, &title) {
            return Err(Blind::Stop(SignedIn::Bank));
        }
        let Address::Site(url) = at else {
            return Err(Blind::Later);
        };
        // Поля за краем экрана тоже считаются: второе поле пароля это уже не вход.
        let mut inside = seen.page().map_or(&*seen.all, |(_, view)| view).to_vec();
        // Когда окно прочитано целиком, поля самого браузера стоят выше страницы.
        let below = |e: &UiElement| e.rect.zip(page.rect).is_some_and(|(r, p)| r.top >= p.top);
        let input = |e: &UiElement| {
            matches!(e.role, UiRole::Edit | UiRole::ComboBox | UiRole::Number)
                && (seen.page().is_some() || below(e))
        };
        let fields = inside.iter().filter(|e| input(e)).cloned().collect();
        inside.retain(|e| {
            e.runtime_id != page.runtime_id && (within(e, page.rect) || password_field(e))
        });
        Ok(SiteFront {
            window,
            title,
            url,
            inside,
            fields,
            page: page.rect,
        })
    }

    /// Банк или платёжный сервис, который таблица защиты оставила хозяину.
    fn bank(&self, at: &Address, title: &str) -> bool {
        self.safety.of(Guard::Bank) != Stand::Own
            && at
                .strict_guards(title)
                .is_none_or(|g| g.contains(&Guard::Bank))
    }
}

pub(super) fn focus(
    hands: &dyn UiHands,
    window: WindowRef,
    el: &UiElement,
    limit: Duration,
) -> Result<(), SignedIn> {
    hands
        .act(window, el, &UiOp::Focus, limit)
        .map(drop)
        .map_err(|_| SignedIn::NoFocus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_sign_in_is_entered() {
        let page = |items: &[(&str, UiRole)]| -> Vec<UiElement> {
            let one = |(i, &(name, role)): (i32, &(&str, UiRole))| {
                UiElement::new([i].into(), name, role, true)
            };
            (0..).zip(items).map(one).collect()
        };
        let (edit, button, link) = (UiRole::Edit, UiRole::Button, UiRole::Hyperlink);
        let step = |items: &[(&str, UiRole)], login| {
            let all = page(items);
            match asks(&all.iter().collect::<Vec<_>>(), login) {
                Asks::Password(_) => "пароль",
                Asks::Name(_) => "имя",
                Asks::Button(_) => "кнопка",
                Asks::Code => "код",
                Asks::NewPassword => "новый",
                Asks::Risky => "опасно",
                Asks::Nothing => "ничего",
            }
        };
        let login = [("E-Mail", edit), ("Passwort", edit), ("Anmelden", button)];
        assert_eq!(step(&login, true), "пароль");
        let join = [
            ("Пароль", edit),
            ("Войти", button),
            ("Создать аккаунт", button),
        ];
        assert_eq!(step(&join, false), "пароль");
        let sure = [("Пароль", edit), ("Продолжить", button)];
        assert_eq!(
            (step(&sure, false), step(&sure, true)),
            ("опасно", "пароль")
        );
        let by_google = [("Войти через Google", button), ("Sign in with Apple", link)];
        assert_eq!(step(&by_google, false), "ничего");
        assert_eq!(step(&[("Sign in", link)], false), "кнопка");
        // Подписка на новости тоже просит почту.
        let mail = [("Email", edit), ("Continue", button)];
        assert_eq!((step(&mail, false), step(&mail, true)), ("ничего", "имя"));
        for risk in ["Удалить аккаунт", "Pay now"] {
            let sure = [("Пароль", edit), ("Войти", button), (risk, button)];
            assert_eq!(step(&sure, true), "опасно", "{risk}");
        }
        for risk in ["Войти и оплатить", "Anmelden und kaufen"] {
            assert_eq!(step(&[("Пароль", edit), (risk, button)], true), "опасно");
            assert_eq!(step(&[(risk, button)], false), "ничего", "{risk}");
        }
        let confirm = [("Пароль", edit), ("Подтвердить", button)];
        assert_eq!(step(&confirm, true), "опасно");
        let fresh = [
            ("Пароль", edit),
            ("Повторите пароль", edit),
            ("Войти", button),
        ];
        assert_eq!(step(&fresh, true), "новый");
        let code = [("Bestätigungscode", edit), ("Weiter", button)];
        assert_eq!((step(&code, true), step(&code, false)), ("код", "ничего"));
    }

    #[test]
    fn a_code_field_is_not_a_chat_line() {
        for (name, code) in [
            ("Enter the code from the message", true),
            ("Код из сообщения", true),
            ("Message #code", false),
            ("Message Claude Code", false),
            ("Написать @code", false),
        ] {
            let el = UiElement::new([1].into(), name, UiRole::Edit, true);
            assert_eq!(code_field(&el), code, "{name}");
        }
    }
}
