//! «Заполни моими данными»: имя, адрес и почта хозяина в поля формы на странице впереди.
//!
//! Что просит поле, код понимает по подписи, а значение ставит карман (`alfred-pocket`): мозг видит и
//! пишет только метки. Пароль, код, поиск, строка переписки и уже заполненное не трогаются. Отправляет
//! форму хозяин: ни `Enter`, ни `Tab`, ни кнопки здесь не нажимаются.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, ElementState, OwnerHand, UiElement, UiHands, UiRole};
use alfred_domain::WindowRef;
use alfred_pocket::{
    FieldKind, Mine, Page, Piece, Pocket, Refused, Site, Slot, SlotError, form_asks,
};

use super::address::{message_field, password_field};
use super::form::{
    Asked, FormDone, Halt, LABEL_CHARS, Laid, Look, blank, chosen, searches, shows, under_cursor,
    wants, writable,
};
use super::sign_in::{Blind, SignedIn, SiteFront, code_field, focus};
use super::{PageRefusal, PageSeen};
use crate::screen::clean;
use crate::screen::seen::Seen;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько раз смотрим на страницу: одни поля появляются только после других.
const LOOKS: u8 = 3;
const LOOK_STEP: Duration = Duration::from_millis(250);
/// Срок на вопрос «что уже вписано» ко всем полям вместе.
const WRITTEN_WAIT: Duration = Duration::from_millis(600);
/// Сколько раз перечитываем поле после набора: страница ставит буквы не мгновенно.
const READS: u8 = 10;
const READ_STEP: Duration = Duration::from_millis(50);

/// Подсказка мозгу у страницы с полями для данных хозяина.
const HOW_TO_FILL: &str = "поля для данных хозяина заполняет `set форма = [мои данные]`, одно поле \
    `set #N = [моя почта]`; есть ещё [моё имя], [моя фамилия], [мой телефон], [мой адрес], [мой \
    индекс], [мой город], [моя дата рождения]; значения ставлю я, вслух меток не произноси, форму \
    отправляет хозяин\n";
/// То же, пока хозяин ничего о себе не вписал.
const NOTHING_TO_FILL: &str = "страница просит данные хозяина, а он их ещё не вписал: `window show \
    mine` откроет для этого окно\n";

/// Чем кончилась просьба заполнить форму.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEnd {
    /// Поля с его данными на странице нашлись. Вписано может быть и ничего: всё уже стояло.
    Done(FormDone),
    /// Хозяин о себе ещё ничего не вписал.
    Empty,
    /// Полей с его данными на странице не видно.
    NoForm,
    /// Впереди не страница сайта.
    NoPage,
    /// Банк или платёжный сервис.
    Bank,
    /// Частное окно.
    PrivateWindow,
    /// У страницы нет `https`: введённое видно по дороге.
    Unsafe,
    /// Впереди не тот сайт, о котором просил хозяин.
    Moved,
    /// Хозяин взялся сам раньше первого поля.
    Owner,
    /// Хозяин сказал «стоп» раньше первого поля.
    Cancelled,
    /// Курсор в строке переписки: туда хозяин пишет сам.
    Message,
    /// Ни в одно поле не вышло поставить курсор.
    NoFocus,
    /// Кармана в этой сборке нет.
    NoPocket,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Заполнить форму на странице впереди. `agreed`: сайт, о котором просил хозяин; `None`: он сам
    /// попросил о том, что сейчас впереди. Слежение за рукой включает вызывающий
    /// ([`Self::turn_events`]).
    pub fn fill_form(&self, agreed: Option<&Site>, cancel: &CancelToken) -> FormEnd {
        self.fill_fields(None, agreed, cancel)
    }

    /// Поля формы, которые просят `only`, а без него все.
    fn fill_fields(
        &self,
        only: Option<Mine>,
        agreed: Option<&Site>,
        cancel: &CancelToken,
    ) -> FormEnd {
        let (Some(pocket), Some(hands)) = (self.pocket.as_deref(), self.hands.as_deref()) else {
            return FormEnd::NoPocket;
        };
        let (mut front, site) = match self.form_front(agreed) {
            Ok(found) => found,
            Err(why) => return why,
        };
        if lock(pocket).known().next().is_none() {
            return FormEnd::Empty;
        }
        let hand = self.desktop.owner_hand();
        let mut done = FormDone::default();
        let mut tried: Vec<Box<[i32]>> = Vec::new();
        // Полей, где данного нет, хозяину второй раз не называем.
        let mut silent: Vec<Box<[i32]>> = Vec::new();
        let mut failed: Vec<Box<str>> = Vec::new();
        let mut found = false;
        for turn in 0..LOOKS {
            if turn > 0 {
                self.clock.sleep(LOOK_STEP);
                match self.form_front(Some(&site)) {
                    Ok((now, same)) if same == site => front = now,
                    _ => break,
                }
            }
            let focus = hands.focused_runtime_id().ok().flatten();
            let mut asked = chosen(&front.fields, front.page, focus.as_deref());
            asked.retain(|(_, asks)| only.is_none_or(|only| asks.is_some_and(|a| only.has(a))));
            found |= !asked.is_empty();
            asked.retain(|(e, _)| !silent.contains(&e.runtime_id));
            let written = self.written(hands, front.window, &asked);
            let look = Look::of(&asked, &written, &tried, only.is_some());
            if turn == 0 {
                done.kept = look.kept;
            }
            done.left = look.left;
            if look.fill.is_empty() {
                break;
            }
            for (field, mine) in look.fill {
                let stop = cancel.is_cancelled();
                if stop || self.desktop.owner_hand() != hand {
                    return match (done.put.is_empty(), stop) {
                        (true, true) => FormEnd::Cancelled,
                        (true, false) => FormEnd::Owner,
                        (false, _) => {
                            done.stopped = Some(if stop { Halt::Said } else { Halt::Owner });
                            FormEnd::Done(done)
                        }
                    };
                }
                tried.push(field.runtime_id.clone());
                match self.put_mine(&front, field, &[Piece::Mine(mine)], (&site, false)) {
                    Ok(laid) => {
                        done.add(mine, laid);
                        if done.stopped.is_some() {
                            return self.broken_by(hand, done);
                        }
                    }
                    Err(Refused::Unknown(part)) => {
                        silent.push(field.runtime_id.clone());
                        if !done.unknown.contains(&part) {
                            done.unknown.push(part);
                        }
                    }
                    Err(Refused::Money) => return FormEnd::Bank,
                    Err(_) => failed.push(clean(&field.name, LABEL_CHARS).into()),
                }
            }
        }
        for name in failed {
            if !done.left.contains(&name) {
                done.left.push(name);
            }
        }
        let nothing = done.put.is_empty() && done.unknown.is_empty() && done.kept == 0;
        match (found, nothing) {
            (false, _) => FormEnd::NoForm,
            (true, true) => FormEnd::NoFocus,
            (true, false) => FormEnd::Done(done),
        }
    }

    /// «Впиши мою почту», «впиши мой адрес». Данное ложится туда, где курсор, если это поле не просит
    /// другого, а иначе в поля, которые его и просят: улица, индекс и город бывают порознь. `agreed` как
    /// у [`Self::fill_form`].
    pub fn fill_one(&self, mine: Mine, agreed: Option<&Site>, cancel: &CancelToken) -> FormEnd {
        let (front, site) = match self.form_front(agreed) {
            Ok(found) => found,
            Err(why) => return why,
        };
        let hands = self.hands.as_deref();
        let focus = hands.and_then(|h| h.focused_runtime_id().ok().flatten());
        let what = [Piece::Mine(mine)];
        if under_cursor(&front.fields, front.page, focus.as_deref(), mine).is_some() {
            return self.fill_field(None, &what, &site);
        }
        // Курсор в поиске или в поле о другом: туда хозяин данное не просил.
        self.fill_fields(Some(mine), Some(&site), cancel)
    }

    /// Поставить `what` в одно поле страницы впереди: в `field`, который назвал мозг, или туда, где
    /// стоит курсор. Прежнее в названном поле и в том, которое просит данные, заменяется, а в тексте
    /// хозяина (комментарий, письмо, документ) данное встаёт у курсора.
    pub(crate) fn fill_field(
        &self,
        field: Option<&UiElement>,
        what: &[Piece],
        agreed: &Site,
    ) -> FormEnd {
        let (Some(pocket), Some(hands)) = (self.pocket.as_deref(), self.hands.as_deref()) else {
            return FormEnd::NoPocket;
        };
        let (front, site) = match self.form_front(Some(agreed)) {
            Ok(found) => found,
            Err(why) => return why,
        };
        if lock(pocket).known().next().is_none() {
            return FormEnd::Empty;
        }
        let named_field = field.is_some();
        let id = match field {
            Some(field) => Some(field.runtime_id.clone()),
            None => hands.focused_runtime_id().ok().flatten(),
        };
        // Поле самого браузера, адрес или поиск, в этом списке не стоит.
        let field = front
            .fields
            .iter()
            .find(|e| Some(&e.runtime_id) == id.as_ref());
        let Some(field) = field.filter(|e| writable(e, front.page)) else {
            return FormEnd::NoForm;
        };
        if message_field(field) {
            return FormEnd::Message;
        }
        let beside = !named_field && form_asks(&[&*field.name])[..] == [None] && {
            let limit = self.cfg.press_deadline;
            let now = hands.read(front.window, field, limit).ok();
            // Не прочлось: там может стоять его текст.
            now.and_then(|s| s.value).is_none_or(|v| !blank(field, &v))
        };
        let named = what.iter().filter_map(|p| match p {
            Piece::Mine(mine) => Some(*mine),
            Piece::Said(_) => None,
        });
        let hand = self.desktop.owner_hand();
        let mut done = FormDone::default();
        match self.put_mine(&front, field, what, (&site, beside)) {
            Ok(laid) => named.for_each(|mine| done.add(mine, laid)),
            Err(Refused::Unknown(part)) => done.unknown.push(part),
            Err(Refused::Money) => return FormEnd::Bank,
            Err(Refused::Unsafe) => return FormEnd::Unsafe,
            Err(Refused::PageChanged) => return FormEnd::Moved,
            Err(Refused::WrongField) => return FormEnd::NoForm,
            Err(Refused::Slot | Refused::Spent) => return FormEnd::NoFocus,
        }
        self.broken_by(hand, done)
    }

    /// Печать обрывает рука хозяина, а бывает, что он ни при чём. `hand`: где она была до печати.
    fn broken_by(&self, hand: Option<OwnerHand>, mut done: FormDone) -> FormEnd {
        if done.stopped.is_some() && self.desktop.owner_hand() != hand {
            done.stopped = Some(Halt::Owner);
        }
        FormEnd::Done(done)
    }

    /// Как вписать данные хозяина на этой странице. `None`: она их не просит. Страница, где заводят
    /// пароль, от мозга закрыта, а форма на ней та же.
    pub(in crate::screen) fn how_to_fill(
        &self,
        seen: &Seen,
        page: &Result<PageSeen, PageRefusal>,
    ) -> Option<&'static str> {
        let pocket = self.pocket.as_deref()?;
        let (fields, least) = match page {
            Ok(page) if !page.letters() => (&*page.inside, 1),
            Err(PageRefusal::Login) => (seen.page()?.1, 2),
            _ => return None,
        };
        let wants = wants(fields);
        if wants < least {
            return None;
        }
        if lock(pocket).known().next().is_some() {
            return Some(HOW_TO_FILL);
        }
        (wants > 1).then_some(NOTHING_TO_FILL)
    }

    /// Почему сюда данные не вписать, что бы хозяин ни сказал: спрашивать его не о чем. `None`: можно.
    pub fn form_shut(&self) -> Option<FormEnd> {
        let Some(pocket) = self.pocket.as_deref() else {
            return Some(FormEnd::NoPocket);
        };
        let front = match self.form_front(None) {
            Ok((front, _)) => front,
            Err(why) => return Some(why),
        };
        if lock(pocket).known().next().is_none() {
            return Some(FormEnd::Empty);
        }
        let mut chat = false;
        for field in front.fields.iter().filter(|e| writable(e, front.page)) {
            if message_field(field) {
                chat = true;
            } else if !password_field(field) && !searches(&field.name) {
                return None;
            }
        }
        Some(if chat {
            FormEnd::Message
        } else {
            FormEnd::NoForm
        })
    }

    /// Сайт на экране, который видел мозг, а если страницы на нём не было, то открытый впереди.
    /// `None`: впереди не страница с `https`.
    pub fn form_site(&self) -> Option<Site> {
        let seen = self
            .screen
            .lock()
            .page
            .as_ref()
            .map(|p| p.url().and_then(Site::of_page));
        seen.unwrap_or_else(|| self.site_ahead())
    }

    /// Сайт, открытый впереди сейчас: страница читается заново. `None`: не сайт с `https`.
    pub fn site_ahead(&self) -> Option<Site> {
        Site::of_page(&self.site_front().ok()?.url)
    }

    /// Хозяин просил вписать свои данные на этом сайте или сказал «да». Действует до его следующей
    /// просьбы. Слова мозга и текста на странице сюда не доходят.
    pub fn let_fill(&self, site: Site) {
        *self.fill_leave() = Some(site);
    }

    /// Просил ли он об этом сайте в этом деле.
    pub fn may_fill(&self, site: &Site) -> bool {
        self.fill_leave()
            .as_ref()
            .is_some_and(|a| a.same_home(site))
    }

    /// Новая просьба: прежнее разрешение кончилось.
    pub fn forget_fill(&self) {
        *self.fill_leave() = None;
    }

    /// Сайт, на который можно ставить данные сейчас.
    pub(crate) fn fill_allowed(&self) -> Option<Site> {
        self.fill_leave().clone()
    }

    fn fill_leave(&self) -> MutexGuard<'_, Option<Site>> {
        self.form.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Страница впереди и её сайт, если данные туда вписывать можно.
    fn form_front(&self, agreed: Option<&Site>) -> Result<(SiteFront, Site), FormEnd> {
        let front = self.site_front().map_err(|why| match why {
            Blind::Later => FormEnd::NoPage,
            Blind::Stop(SignedIn::Bank) => FormEnd::Bank,
            Blind::Stop(_) => FormEnd::PrivateWindow,
        })?;
        let site = Site::of_page(&front.url).ok_or(FormEnd::Unsafe)?;
        if agreed.is_some_and(|a| !a.same_home(&site)) {
            return Err(FormEnd::Moved);
        }
        Ok((front, site))
    }

    /// Что уже стоит в полях, по порядку. `None`: прочитать не вышло.
    fn written(
        &self,
        hands: &dyn UiHands,
        window: WindowRef,
        asked: &[Asked<'_>],
    ) -> Vec<Option<ElementState>> {
        let fields: Vec<UiElement> = asked.iter().map(|(e, _)| (*e).clone()).collect();
        let mut all = hands.states(window, &fields, WRITTEN_WAIT);
        all.resize(fields.len(), None);
        for (field, state) in fields.iter().zip(&mut all) {
            if state.as_ref().is_none_or(|s| s.value.is_none()) {
                *state = hands.read(window, field, self.cfg.press_deadline).ok();
            }
        }
        all
    }

    /// Карман печатает в поле, при `beside` не трогая того, что там стоит.
    fn put_mine(
        &self,
        front: &SiteFront,
        field: &UiElement,
        what: &[Piece],
        (site, beside): (&Site, bool),
    ) -> Result<Laid, Refused> {
        let (Some(pocket), Some(hands)) = (self.pocket.as_deref(), self.hands.as_deref()) else {
            return Err(Refused::Slot);
        };
        let mut slot = FormSlot {
            ex: self,
            hands,
            front,
            field,
            beside,
            laid: Laid::Doubt,
        };
        match lock(pocket).fill_mine(what, site, &mut slot) {
            Err(why) if slot.laid != Laid::Half => Err(why),
            _ => Ok(slot.laid),
        }
    }
}

fn lock(pocket: &Mutex<Pocket>) -> MutexGuard<'_, Pocket> {
    pocket.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Поле формы на странице, которую только что прочли. Значение живёт только внутри [`Slot::put`].
struct FormSlot<'a, D: Desktop, C: Clock, L: IntentLog> {
    ex: &'a Executor<D, C, L>,
    hands: &'a dyn UiHands,
    front: &'a SiteFront,
    field: &'a UiElement,
    /// В поле стоит текст хозяина: печатаем у курсора, ничего не заменяя.
    beside: bool,
    laid: Laid,
}

impl<D: Desktop, C: Clock, L: IntentLog> FormSlot<'_, D, C, L> {
    /// Курсор в этом поле. У даты с отдельными днём и месяцем он встаёт в первый из них.
    fn here(&self) -> bool {
        self.hands.focused_runtime_id() == Ok(Some(self.field.runtime_id.clone()))
            || self
                .field
                .rect
                .is_some_and(|r| self.hands.input_focused_within(r))
    }

    /// Показало ли поле вписанное.
    fn reads_back(&self, value: &str) -> bool {
        (0..READS).any(|_| {
            let limit = self.ex.cfg.press_deadline;
            let now = self.hands.read(self.front.window, self.field, limit).ok();
            let same = now
                .and_then(|s| s.value)
                .is_some_and(|v| shows(&v, value) || self.beside && v.contains(value.trim()));
            if !same {
                self.ex.clock.sleep(READ_STEP);
            }
            same
        })
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Slot for FormSlot<'_, D, C, L> {
    fn page(&self) -> Page<'_> {
        Page {
            url: &self.front.url,
            title: &self.front.title,
        }
    }

    fn kind(&self) -> FieldKind {
        let field = self.field;
        // «Postcode» кончается на «code», но просит не код входа.
        let clear = form_asks(&[&*field.name])[..] != [None];
        if password_field(field) || message_field(field) || code_field(field) && !clear {
            FieldKind::Other
        } else {
            FieldKind::Form
        }
    }

    fn put(&mut self, value: &str) -> Result<(), SlotError> {
        let window = self.front.window;
        let same = || self.ex.front_title() == Some((window, self.front.title.clone()));
        // Курсор уже в его тексте: лишний фокус мог бы его сдвинуть.
        if !(self.beside && self.here()) {
            focus(self.hands, window, self.field, self.ex.cfg.press_deadline)
                .map_err(|_| SlotError::Untouched)?;
        }
        // Что в поле пароль, видно только по фокусу: в подписи этого может не быть.
        let secret = || self.hands.focused_is_password() != Ok(false);
        if !self.ex.focus_came(|| self.here()) || !same() || secret() {
            return Err(SlotError::Untouched);
        }
        let split = self.field.role != UiRole::Number
            && self
                .hands
                .focused_element()
                .ok()
                .flatten()
                .is_some_and(|f| f.role == UiRole::Number);
        if split {
            // День, месяц и год по отдельности: курсор переходит сам, точки ему мешают.
            let digits: String = value.chars().filter(char::is_ascii_digit).collect();
            self.ex.desktop.type_text(&digits)
        } else {
            if !self.beside {
                self.hands
                    .send_keys(window, "ctrl+a")
                    .map_err(|_| SlotError::Untouched)?;
            }
            crate::hands::type_into(self.ex, window, value)
        }
        .map_err(|_| {
            self.laid = Laid::Half;
            SlotError::Partly
        })?;
        if self.reads_back(value) {
            self.laid = Laid::Shown;
        }
        Ok(())
    }
}
