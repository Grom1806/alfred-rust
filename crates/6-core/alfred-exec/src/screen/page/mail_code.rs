//! «Достань код»: код входа из почты хозяина в поле страницы, где его просят.
//!
//! Почта открывается вкладкой в браузере хозяина, где он уже вошёл. Письмо читает только эта
//! программа: код сразу ложится в карман (`alfred-pocket`), мозгу, журналу и голосу его не видно.
//! Своя вкладка закрывается, впереди снова страница входа. В поле код ставится после «да» хозяина.

use std::time::{Duration, Instant};

use alfred_desktop::{Desktop, OwnerHand, Patterns, UiElement, UiHands, UiOp, UiRole};
use alfred_domain::{WindowCmd, WindowRef};
use alfred_pages::{asks_login, site_of};
use alfred_pocket::{
    CODE_LIFE, CodeOffer, FieldKind, Letter, NoCode, Offer, Page, Refused, Sender, Slot, SlotError,
    letter_age, speaks_of_code,
};

use super::address::within;
use super::sign_in::{Blind, SignedIn, SiteFront, code_field, focus};
use crate::screen::{LOOK_WAIT, elements_soon};
use crate::tab_close::{Tab, close, selected, strip_tabs};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Почта в браузере и её поиск; `{}` это секунды Unix. Новая почта добавляется строкой.
const MAIL: &str = "https://mail.google.com/mail/u/0/#search/after%3A{}";
/// Столько ждём список писем и само письмо.
const LIST_WAIT: Duration = Duration::from_secs(12);
const LETTER_WAIT: Duration = Duration::from_secs(6);
const BACK_WAIT: Duration = Duration::from_secs(3);
const LOOK_STEP: Duration = Duration::from_millis(250);
/// Строка списка: от кого, тема и время, не меньше.
const ROW_PARTS: usize = 3;
/// Время в строке списка: «14:32», «2:32 PM».
const TIME_CHARS: usize = 8;

/// Чем кончился поиск кода.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailCode {
    /// Коды в кармане, впереди снова то место, где код просят: спросить хозяина. Один, если понятно,
    /// чей нужен; иначе от разных отправителей, новые первыми.
    Ask(Vec<CodeOffer>),
    /// На странице впереди поля для кода нет.
    NoField,
    /// Страница кодов не принимает: банк, частное окно, нет https.
    Closed,
    /// Почта не открылась.
    NotOpened,
    /// В почте надо войти.
    MailLogin,
    /// Последний код уже вставлен, нового письма нет.
    Used,
    /// Свежих писем нет.
    NoLetter,
    /// Письмо есть, кода из него не взять.
    NoCode(NoCode),
    /// Код в кармане, а страницу входа вернуть вперёд не вышло.
    Away,
    /// Хозяин взялся сам.
    Owner,
    /// Хозяин сказал «стоп».
    Cancelled,
    /// Кармана в этой сборке нет.
    NoPocket,
}

/// Сколько разных отправителей предлагаем выбрать.
const CHOICES: usize = 3;

/// Письмо в списке.
struct Row<'a> {
    el: &'a UiElement,
    from: &'a str,
    age: Option<Duration>,
}

/// Письма списка сверху вниз. `clock`: часы и минуты хозяина; без них возраст письма не виден.
fn rows<'a>(inside: &'a [UiElement], clock: Option<(u8, u8)>) -> Vec<Row<'a>> {
    const UNREAD: &[&str] = &["непрочитан", "не прочитан", "unread", "ungelesen"];
    let time = |p: &&str| {
        let figures = p.split_once(':').is_some_and(|(h, m)| {
            h.parse::<u8>().is_ok() && m.starts_with(|c: char| c.is_ascii_digit())
        });
        figures && p.chars().count() <= TIME_CHARS
    };
    let row = |el: &'a UiElement| {
        let parts: Vec<&str> = el.name.split([',', '\n']).map(str::trim).collect();
        let when = parts.iter().copied().find(time)?;
        let from = parts.iter().copied().find(|p| {
            let low = p.to_lowercase();
            !p.is_empty() && !UNREAD.iter().any(|u| low.starts_with(u))
        })?;
        (parts.len() >= ROW_PARTS && from != when).then(|| Row {
            el,
            from,
            age: clock.and_then(|now| letter_age(when, now)),
        })
    };
    let shown = |e: &&UiElement| !matches!(e.role, UiRole::Edit | UiRole::Document);
    inside.iter().filter(shown).filter_map(row).collect()
}

/// Положить код в карман: от кого, текст, возраст письма.
type Take<'a> = dyn Fn(&str, &str, Option<Duration>) -> Result<(), NoCode> + 'a;

/// Говорится ли в строке письма о коде или о подтверждении входа: «Verify your device».
fn about_entry(row: &str) -> bool {
    let low = row.to_lowercase();
    speaks_of_code(row)
        || ["verif", "подтвер", "bestätig"]
            .iter()
            .any(|w| low.contains(w))
}

/// От этого ли отправителя код: карман хранит имя без лишних знаков и коротким.
fn sent_by(offer: &CodeOffer, from: &str) -> bool {
    let plain = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).collect() };
    let (kept, from) = (plain(offer.sender()), plain(from));
    !kept.is_empty() && from.starts_with(&kept)
}

/// Письма одной цепочки, последнее первым. Почта складывает подряд пришедшие коды в одно, и каждое
/// письмо в нём начинается с имени отправителя.
fn messages<'a, 't>(texts: &'a [&'t str], from: &str) -> Vec<&'a [&'t str]> {
    // «GitHub 3»: сколько писем в цепочке.
    let name = from.trim_end_matches(|c: char| c.is_ascii_digit() || " ()".contains(c));
    let mut parts = Vec::new();
    let mut rest = texts;
    while let Some(at) = rest
        .iter()
        .rposition(|t| !name.is_empty() && t.trim() == name)
    {
        parts.push(&rest[at..]);
        rest = &rest[..at];
    }
    parts.push(rest);
    parts
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Достать код для того, что впереди. `mail`: хозяин велел смотреть почту, и код из кармана
    /// годится, только если нового письма нет.
    pub fn mail_code(&self, mail: bool, cancel: &CancelToken) -> MailCode {
        let Some(pocket) = self.pocket.as_deref() else {
            return MailCode::NoPocket;
        };
        let Some(hands) = self.hands.as_deref() else {
            return MailCode::NoField;
        };
        let login = match self.code_front() {
            Ok(front) => front,
            Err(Blind::Later) => return MailCode::NoField,
            Err(Blind::Stop(_)) => return MailCode::Closed,
        };
        if !login.inside.iter().any(code_field) {
            return MailCode::NoField;
        }
        if alfred_pocket::Site::of_page(&login.url).is_none() {
            return MailCode::Closed;
        }
        // Код, взятый раньше для другого сайта, не отменяет поход в почту за нужным.
        let own = |all: &[CodeOffer]| all.first().is_some_and(CodeOffer::suits);
        let held = self.offers(&login, None);
        if !mail && own(&held) {
            return MailCode::Ask(held);
        }
        let before = self.browser_tabs(hands);
        let hand = self.desktop.owner_hand();
        let got = self.look_in_mail(pocket, &login, (hand, cancel));
        // Хозяин смотрит почту сам или должен в неё войти: вкладка ему нужна.
        if let Err(why @ (MailCode::Owner | MailCode::MailLogin | MailCode::NotOpened)) = got {
            return why;
        }
        let back = self.back_to(hands, &login, &before);
        let sender = got.as_ref().ok().cloned().flatten();
        let now = self.offers(&login, sender.as_deref());
        let taken = |o: &CodeOffer| o.suits() || sender.as_deref().is_some_and(|s| sent_by(o, s));
        match got {
            // Нового письма нет, а прежний код этого сайта ещё годится.
            Err(MailCode::NoLetter) if back && own(&now) => MailCode::Ask(now),
            Err(why) => why,
            Ok(_) if !back => MailCode::Away,
            // Письмо этого сайта нашлось, но код из него уже стоит: чужой вместо него не нужен.
            Ok(Some(_)) if !now.first().is_some_and(taken) => MailCode::Used,
            Ok(_) if now.is_empty() => MailCode::Used,
            Ok(_) => MailCode::Ask(now),
        }
    }

    /// То же сразу после отправки пароля: письму дают время дойти.
    pub fn code_after_login(&self, comes: Duration, cancel: &CancelToken) -> MailCode {
        let until = self.clock.now() + comes;
        let hand = self.desktop.owner_hand();
        while self.pocket.is_some() && self.clock.now() < until {
            if cancel.is_cancelled() {
                return MailCode::Cancelled;
            }
            if self.desktop.owner_hand() != hand {
                return MailCode::Owner;
            }
            self.clock.sleep(LOOK_STEP);
        }
        self.mail_code(true, cancel)
    }

    /// Показать хозяину сам код в окне вопроса. `false`: его уже нет.
    pub fn show_code(&self, offer: &CodeOffer, window: impl FnOnce(&str)) -> bool {
        self.pocket.as_deref().is_some_and(|p| {
            p.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .show_code(offer, Instant::now(), window)
        })
    }

    /// Место, где просят код: сайт в браузере или окно программы (Steam, Discord).
    fn code_front(&self) -> Result<SiteFront, Blind> {
        let (window, title) = self.front_title().ok_or(Blind::Later)?;
        if self.browser_in(window) {
            return self.site_front();
        }
        let hands = self.hands.as_ref().ok_or(Blind::Later)?;
        let exe = self.desktop.window_exe(window).ok().flatten();
        let exe = exe.ok_or(Blind::Later)?.to_lowercase().replace(' ', "-");
        Ok(SiteFront {
            window,
            title,
            url: format!("app://{exe}"),
            inside: elements_soon(hands, window, LOOK_WAIT),
            fields: Vec::new(),
            page: None,
        })
    }

    /// Вкладки всех открытых браузеров.
    fn browser_tabs(&self, hands: &dyn UiHands) -> Vec<Tab> {
        let mut windows: Vec<WindowRef> = Vec::new();
        for app in self.desktop.open_apps().unwrap_or_default() {
            windows.extend(self.desktop.find_app(&app).unwrap_or_default());
        }
        windows.extend(self.front_browser());
        windows.retain(|w| self.browser_in(*w));
        windows.sort_by_key(|w| w.handle);
        windows.dedup_by_key(|w| w.handle);
        let strips = windows.into_iter().map(|w| strip_tabs(hands, w));
        strips.flat_map(Result::unwrap_or_default).collect()
    }

    /// Поставить код, на который хозяин ответил «да».
    ///
    /// # Errors
    /// Страница или поле уже не те, код устарел или не напечатался.
    pub fn put_code(&self, offer: CodeOffer) -> Result<(), Refused> {
        let (Some(pocket), Some(hands)) = (self.pocket.as_deref(), self.hands.as_deref()) else {
            return Err(Refused::Slot);
        };
        let front = self.code_front().map_err(|_| Refused::PageChanged)?;
        // Клеток бывает шесть, по одной на знак: сайт сам переводит курсор дальше.
        let field = front.inside.iter().find(|e| e.enabled && code_field(e));
        let field = field.ok_or(Refused::WrongField)?;
        let mut slot = CodeSlot {
            ex: self,
            hands,
            front: &front,
            field,
        };
        let agreed = offer.owner_agreed();
        let put = pocket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .fill_code(agreed, &mut slot, Instant::now());
        put.map(drop)
    }

    /// Что карман предлагает для этого места: один последний код от него самого, а если такого нет,
    /// последние от разных отправителей. `sender`: чьё письмо назвало это место; само имя о месте может
    /// молчать («noreply», тема «Your GitHub code»).
    fn offers(&self, front: &SiteFront, sender: Option<&str>) -> Vec<CodeOffer> {
        let page = Page {
            url: &front.url,
            title: &front.title,
        };
        let Some(pocket) = self.pocket.as_deref() else {
            return Vec::new();
        };
        let offer = pocket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .offer(page, Instant::now());
        let mut all = match offer {
            Offer::Nothing => Vec::new(),
            Offer::One(one) => vec![one],
            Offer::Choose(all) => all,
        };
        let named = sender.and_then(|s| all.iter().position(|o| sent_by(o, s)));
        if let Some(own) = named.or_else(|| all.iter().position(CodeOffer::suits)) {
            return vec![all.swap_remove(own)];
        }
        all.truncate(CHOICES);
        all
    }

    /// Открыть почту и положить коды в карман. `Some`: код взят из письма, где назван сам сайт, и
    /// вот его отправитель.
    fn look_in_mail(
        &self,
        pocket: &std::sync::Mutex<alfred_pocket::Pocket>,
        login: &SiteFront,
        still: (Option<OwnerHand>, &CancelToken),
    ) -> Result<Option<Box<str>>, MailCode> {
        let clock = self.local_minutes().and_then(|all| {
            let today = u16::try_from(all.rem_euclid(24 * 60)).ok()?;
            Some((
                u8::try_from(today / 60).ok()?,
                u8::try_from(today % 60).ok()?,
            ))
        });
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let url = MAIL.replace("{}", &now.saturating_sub(CODE_LIFE).as_secs().to_string());
        let web = self.web.as_deref().ok_or(MailCode::NotOpened)?;
        web.show_owner(&url).map_err(|_| MailCode::NotOpened)?;
        let take = |from: &str, text: &str, age| {
            let letter = Letter {
                from: Sender::Name(from),
                subject: "",
                text,
                age,
            };
            pocket
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take_letter(&letter, Instant::now())
                .map(drop)
        };

        let list = self.settled(LIST_WAIT, still, |now| {
            if asks_login(&now.url) {
                return Err(MailCode::MailLogin);
            }
            Ok(site_of(&now.url) == site_of(&url) && !rows(&now.inside, clock).is_empty())
        })?;
        let list = list.ok_or(MailCode::NoLetter)?;
        let site = alfred_pocket::Site::of_page(&login.url);
        // Новые письма в списке сверху.
        let (own, others): (Vec<Row<'_>>, Vec<Row<'_>>) = rows(&list.inside, clock)
            .into_iter()
            .filter(|r| r.age.is_none_or(|a| a < CODE_LIFE))
            .partition(|r| site.as_ref().is_some_and(|s| s.named_in(&r.el.name)));
        let shown = |r: &Row<'_>| take(r.from, &r.el.name, r.age);
        let mut why = None;
        for (i, row) in own.iter().enumerate() {
            match shown(row) {
                Ok(()) => return Ok(Some(row.from.into())),
                // Этот сайт просит подтвердить деньги: ни старый, ни чужой код вместо него не берём.
                Err(NoCode::Money) => return Err(MailCode::NoCode(NoCode::Money)),
                Err(_) => {}
            }
            // Письмо о коде новее остальных, а сам код в его начале не виден. Открываем одно: список
            // после этого уже не на экране.
            let end = i + 1 == own.len();
            if why.is_none() && (speaks_of_code(&row.el.name) || end) {
                match self.open_letter(&list, row, still, &take)? {
                    Ok(()) => return Ok(Some(row.from.into())),
                    Err(NoCode::Money) => return Err(MailCode::NoCode(NoCode::Money)),
                    Err(e) => why = Some(e),
                }
            }
        }
        // Письма этого сайта нет: коды от остальных, по последнему от каждого, выбирает хозяин.
        // Письмо банка рядом поиску не мешает, но само не читается и не открывается.
        // Старые первыми: когда время письма не видно, новее для кармана то, что положили позже.
        let (mut found, mut money) = (false, false);
        let mut closed = None;
        for row in others.iter().rev() {
            match shown(row) {
                Ok(()) => found = true,
                Err(NoCode::Money) => money = true,
                // Чужое письмо не о коде не открываем: оно стало бы прочитанным.
                Err(_) if about_entry(&row.el.name) => closed = Some(row),
                Err(_) => {}
            }
        }
        if found {
            return Ok(None);
        }
        match (why, closed) {
            (Some(why), _) => Err(MailCode::NoCode(why)),
            (None, Some(row)) => match self.open_letter(&list, row, still, &take)? {
                Ok(()) => Ok(None),
                Err(why) => Err(MailCode::NoCode(why)),
            },
            (None, None) if money => Err(MailCode::NoCode(NoCode::Money)),
            (None, None) => Err(MailCode::NoLetter),
        }
    }

    /// Открыть письмо из списка и взять код. Внутри `Err`: письмо открыто, а кода не вышло.
    fn open_letter(
        &self,
        list: &SiteFront,
        row: &Row<'_>,
        still: (Option<OwnerHand>, &CancelToken),
        take: &Take<'_>,
    ) -> Result<Result<(), NoCode>, MailCode> {
        let opens = |e: &&UiElement| e.patterns.contains(Patterns::INVOKE);
        let link = Some(row.el).filter(opens).or_else(|| {
            let mut links = list.inside.iter().filter(opens);
            links.find(|e| e.role == UiRole::Hyperlink && within(e, row.el.rect))
        });
        let (Some(link), Some(hands)) = (link, self.hands.as_deref()) else {
            return Ok(Err(NoCode::Absent));
        };
        if hands
            .invoke(list.window, link, self.cfg.press_deadline)
            .is_err()
        {
            return Ok(Err(NoCode::Absent));
        }
        // Пока заголовок прежний, впереди ещё список, а в нём начала чужих писем.
        let Some(letter) = self.settled(LETTER_WAIT, still, |now| Ok(now.title != list.title))?
        else {
            return Ok(Err(NoCode::Absent));
        };
        let texts = letter.inside.iter().filter(|e| e.role == UiRole::Text);
        let texts: Vec<&str> = texts.map(|e| &*e.name).collect();
        for part in messages(&texts, row.from) {
            match take(row.from, &part.join("\n"), row.age) {
                Err(NoCode::Absent) => {}
                got => return Ok(got),
            }
        }
        Ok(Err(NoCode::Absent))
    }

    /// Страница, которая подошла и два взгляда подряд одна и та же. `None`: не дождались.
    fn settled(
        &self,
        wait: Duration,
        (hand, cancel): (Option<OwnerHand>, &CancelToken),
        fits: impl Fn(&SiteFront) -> Result<bool, MailCode>,
    ) -> Result<Option<SiteFront>, MailCode> {
        let until = self.clock.now() + wait;
        let mut last: Option<SiteFront> = None;
        while self.clock.now() < until {
            if cancel.is_cancelled() {
                return Err(MailCode::Cancelled);
            }
            if self.desktop.owner_hand() != hand {
                return Err(MailCode::Owner);
            }
            match self.site_front() {
                Ok(now) => {
                    let same = |l: &SiteFront| {
                        let names = |f: &SiteFront| {
                            let all = f.inside.iter().map(|e| e.name.clone());
                            all.collect::<Vec<_>>()
                        };
                        l.title == now.title && names(l) == names(&now)
                    };
                    if fits(&now)? {
                        if last.as_ref().is_some_and(same) {
                            return Ok(Some(now));
                        }
                        last = Some(now);
                    }
                }
                Err(Blind::Later) => {}
                Err(Blind::Stop(SignedIn::Bank)) => return Err(MailCode::NoCode(NoCode::Money)),
                Err(Blind::Stop(_)) => return Err(MailCode::NotOpened),
            }
            self.clock.sleep(LOOK_STEP);
        }
        Ok(None)
    }

    /// Закрыть свою вкладку почты и вернуть вперёд место входа. `before`: вкладки до почты.
    fn back_to(&self, hands: &dyn UiHands, login: &SiteFront, before: &[Tab]) -> bool {
        let there = || self.front_title() == Some((login.window, login.title.clone()));
        if let Some(mail) = self.front_browser() {
            let was = |t: &&Tab| before.iter().any(|b| b.el.runtime_id == t.el.runtime_id);
            let now = strip_tabs(hands, mail).unwrap_or_default();
            // Новых вкладок две: какая из них наша, неизвестно, и ни одна не закрывается.
            let mut new = now.iter().filter(|t| !was(t));
            // Полосы этого окна раньше не видели: новое в нём от прежнего не отличить.
            if let (Some(own), None) = (new.next(), new.next())
                && before.iter().any(|b| b.window == mail)
                && selected(self, hands, own)
            {
                close(self, hands, own);
            }
        }
        if self.desktop.foreground().ok().flatten() != Some(login.window) {
            let _ = self.desktop.set_state(login.window, WindowCmd::Focus);
        }
        let until = self.clock.now() + BACK_WAIT;
        let strip: Vec<&Tab> = before.iter().filter(|t| t.window == login.window).collect();
        let tab = crate::way_back::the_one(&strip, &login.title);
        let mut asked = false;
        while !there() && self.clock.now() < until {
            if let Some(tab) = tab.filter(|_| !asked) {
                let limit = self.cfg.press_deadline;
                let _ = hands.act(login.window, &tab.el, &UiOp::Select, limit);
                asked = true;
            }
            self.clock.sleep(LOOK_STEP);
        }
        there()
    }
}

/// Поле кода на странице, которую только что прочли.
struct CodeSlot<'a, D: Desktop, C: Clock, L: IntentLog> {
    ex: &'a Executor<D, C, L>,
    hands: &'a dyn UiHands,
    front: &'a SiteFront,
    field: &'a UiElement,
}

impl<D: Desktop, C: Clock, L: IntentLog> Slot for CodeSlot<'_, D, C, L> {
    fn page(&self) -> Page<'_> {
        Page {
            url: &self.front.url,
            title: &self.front.title,
        }
    }

    fn kind(&self) -> FieldKind {
        FieldKind::Code
    }

    fn put(&mut self, value: &str) -> Result<(), SlotError> {
        let (window, id): (WindowRef, _) = (self.front.window, &self.field.runtime_id);
        focus(self.hands, window, self.field, self.ex.cfg.press_deadline)
            .map_err(|_| SlotError::Untouched)?;
        let there = || self.hands.focused_runtime_id() == Ok(Some(id.clone()));
        let same = || self.ex.front_title() == Some((window, self.front.title.clone()));
        if !self.ex.focus_came(there) || !same() {
            return Err(SlotError::Untouched);
        }
        self.ex
            .desktop
            .type_text(value)
            .map_err(|_| SlotError::Partly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_in_the_list_is_told_from_the_rest_of_the_mail_page() {
        let el = |name: &str| UiElement::new([1].into(), name, UiRole::Other, true);
        let all = [
            el("Входящие, 14 непрочитанных"),
            el("не прочитано, GitHub, Please verify, your device, 14:32, Hey"),
            el("Встреча: 10:30"),
            el("Анна, привет, 23 дек., как дела"),
        ];
        let found = rows(&all, Some((14, 35)));
        let found: Vec<_> = found
            .iter()
            .map(|r| (r.from, r.age.map(|a| a.as_secs())))
            .collect();
        assert_eq!(found, [("GitHub", Some(180))]);
    }

    #[test]
    fn the_last_letter_of_a_chain_goes_first() {
        let chain = ["Вход", "GitHub", "Код 111111", "GitHub", "Код 482913"];
        let parts = messages(&chain, "GitHub 2");
        assert_eq!(parts, [&chain[3..], &chain[1..3], &chain[..1]]);
    }
}
