//! Сам карман: положить, предложить, поставить в поле, забыть.

use std::borrow::Cow;
use std::fmt;
use std::time::{Duration, Instant};

use crate::codes::{Found, find_code};
use crate::mask::{Needle, mask};
use crate::site::about_money;
use crate::{Label, Mine, Part, Secret, Site};

mod fill;

/// Столько живёт код, считая от прихода письма.
pub const CODE_LIFE: Duration = Duration::from_mins(10);
/// Длиннее этого данное хозяина не бывает.
const VALUE_MAX: usize = 100;

/// Полка на диске: Диспетчер учётных данных Windows. По записи на каждое данное.
pub trait Shelf: Send {
    /// Прочитать. `None`: такого нет.
    ///
    /// # Errors
    /// Полка не ответила.
    fn read(&self, part: Part) -> Result<Option<Secret>, ShelfError>;
    /// Записать поверх прежнего. Значение не печатать и не журналировать.
    ///
    /// # Errors
    /// Полка не записала.
    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError>;
    /// Стереть. Стирать нечего: тоже хорошо.
    ///
    /// # Errors
    /// Полка не стёрла.
    fn erase(&mut self, part: Part) -> Result<(), ShelfError>;
}

/// Полка ответила ошибкой; число это код системы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("хранилище Windows ответило ошибкой {0:#010x}")]
pub struct ShelfError(pub i32);

/// Почему данное не записано.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadValue {
    /// Пусто, длинно или в несколько строк.
    #[error("здесь нужна одна строка не длиннее {VALUE_MAX} знаков")]
    Shape,
    /// Похоже на номер карты.
    #[error("это похоже на номер карты, карты я не храню")]
    Card,
    /// Не записалось.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
}

/// Что почта показывает об отправителе.
#[derive(Debug, Clone, Copy)]
pub enum Sender<'a> {
    /// Адрес, который назвала сама почта: `GitHub <noreply@github.com>`.
    Address(&'a str),
    /// Только имя, как в списке писем. Его пишет отправитель, даже если оно похоже на адрес.
    Name(&'a str),
}

/// Письмо, в котором ищем код. Годится и строка из списка писем.
pub struct Letter<'a> {
    /// Кто прислал.
    pub from: Sender<'a>,
    /// Тема.
    pub subject: &'a str,
    /// Текст.
    pub text: &'a str,
    /// Как давно пришло ([`crate::letter_age`]). `None`: не видно, об этом скажет вопрос.
    pub age: Option<Duration>,
}

/// Почему из письма ничего не взято.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoCode {
    /// Адреса отправителя не видно.
    #[error("не вижу адреса отправителя")]
    Sender,
    /// Письмо старше [`CODE_LIFE`].
    #[error("письмо старое, код уже не подойдёт")]
    Old,
    /// Кода нет.
    #[error("в письме нет кода")]
    Absent,
    /// Похожих чисел несколько.
    #[error("в письме несколько чисел, похожих на код, выбирать наугад не буду")]
    Unsure,
    /// Банк или подтверждение оплаты.
    #[error("это код банка или оплаты, его вводите сами")]
    Money,
}

/// Страница, как её сейчас показывает браузер.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    /// Полный адрес.
    pub url: &'a str,
    /// Заголовок.
    pub title: &'a str,
}

/// Какого рода поле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Просит код из письма или сообщения.
    Code,
    /// Обычное поле формы.
    Form,
    /// Всё остальное: пароль, поиск, переписка, письмо, документ. Туда не ставится ничего.
    Other,
}

/// Поле на экране. Единственное место, где значение выходит из кармана.
pub trait Slot {
    /// Страница, на которой поле стоит прямо сейчас, а не в начале дела.
    fn page(&self) -> Page<'_>;
    /// Род поля.
    fn kind(&self) -> FieldKind;
    /// Напечатать в поле. Не через буфер обмена; значение не хранить, не журналировать, не класть
    /// в ошибку.
    ///
    /// # Errors
    /// Поле не приняло текст.
    fn put(&mut self, value: &str) -> Result<(), SlotError>;
}

/// Поле не приняло текст.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotError {
    /// Ничего не напечатано, можно пробовать снова.
    Untouched,
    /// Часть могла напечататься.
    Partly,
}

/// Почему значение не поставлено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// Такого данного нет.
    #[error("не знаю: {}, впишите в окне «Мои данные»", .0.title())]
    Unknown(Part),
    /// Код уже поставлен или устарел.
    #[error("этот код уже использован или устарел")]
    Spent,
    /// Не https.
    #[error("страница открыта без защиты https, сюда ваши данные не ставлю")]
    Unsafe,
    /// Открыта не та страница.
    #[error("открыта уже другая страница")]
    PageChanged,
    /// Банк.
    #[error("на странице банка вводите сами")]
    Money,
    /// Не то поле.
    #[error("это поле не для этого")]
    WrongField,
    /// Поле не приняло текст.
    #[error("поле не приняло текст")]
    Slot,
}

/// Поставлено. Это и слышит мозг, и видит журнал.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    /// Что: один код или данные по порядку.
    pub labels: Vec<Label>,
    /// Сколько знаков.
    pub chars: usize,
}

impl fmt::Display for Filled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for label in &self.labels {
            write!(f, "{label} ")?;
        }
        write!(f, "поле заполнено, знаков: {}", self.chars)
    }
}

/// Кто прислал код, как это помнит карман.
#[derive(Debug, Clone, PartialEq, Eq)]
enum From {
    Site(Site),
    Name(Box<str>),
}

impl From {
    fn label(&self) -> Label {
        match self {
            Self::Site(site) => Label::Code(site.clone()),
            Self::Name(_) => Label::LetterCode,
        }
    }
}

/// Прислал ли код тот же сайт, что открыт.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    /// Тот же.
    Yes,
    /// Другой.
    No,
    /// Адреса отправителя не видно.
    Unseen,
}

/// Предложение поставить код. Само ничего не ставит: нужно согласие хозяина.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeOffer {
    id: u64,
    from: From,
    page: Site,
    /// Когда пришло письмо; `None`: не видно.
    came: Option<Instant>,
}

impl CodeOffer {
    /// Метка для мозга.
    #[must_use]
    pub fn label(&self) -> Label {
        self.from.label()
    }

    /// Прислал ли код тот же сайт, что открыт.
    #[must_use]
    pub fn same_site(&self) -> SameSite {
        match &self.from {
            From::Site(site) if site.wrote_for(&self.page) => SameSite::Yes,
            From::Site(_) => SameSite::No,
            From::Name(_) => SameSite::Unseen,
        }
    }

    /// Похоже ли, что код прислал открытый сайт: по адресу, а без него по имени отправителя.
    #[must_use]
    pub fn suits(&self) -> bool {
        match &self.from {
            From::Site(_) => self.same_site() == SameSite::Yes,
            From::Name(name) => self.page.named_in(name),
        }
    }

    /// Кто прислал, словами для хозяина: имя пишет отправитель, мозгу его не отдавать.
    #[must_use]
    pub fn sender(&self) -> &str {
        match &self.from {
            From::Site(site) => site.as_str(),
            From::Name(name) => name,
        }
    }

    /// Куда код встанет: сайт или программа.
    #[must_use]
    pub fn place(&self) -> &str {
        self.page.shown()
    }

    /// Когда пришло письмо. `None`: не видно.
    #[must_use]
    pub const fn came(&self) -> Option<Instant> {
        self.came
    }

    /// Вопрос хозяину, не мозгу: в нём может стоять имя отправителя. Если адреса разные, хозяин
    /// видит оба.
    #[must_use]
    pub fn question(&self) -> String {
        let page = self.page.shown();
        let (open, opened) = if self.page.is_app() {
            ("открыта программа", "Открыта программа")
        } else {
            ("открыт сайт", "Открыт сайт")
        };
        let who = match &self.from {
            From::Site(site) if self.same_site() == SameSite::Yes => format!("Код от {site}."),
            From::Site(site) => {
                format!("Код прислал {site}, а {open} {page}. Адреса разные.")
            }
            From::Name(name) => {
                format!("Код из письма от «{name}», адреса не видно. {opened} {page}.")
            }
        };
        let when = if self.came.is_some() {
            ""
        } else {
            " Когда пришло письмо, не видно."
        };
        format!("{who}{when} Вставить?")
    }

    /// Хозяин нажал «Вставить» или сказал «да» на [`CodeOffer::question`]. Больше нигде не звать:
    /// слово мозга или текст страницы согласием не считаются.
    #[must_use]
    pub fn owner_agreed(self) -> AgreedCode {
        AgreedCode(self)
    }
}

/// Согласие хозяина на один код и одну страницу.
#[derive(Debug)]
pub struct AgreedCode(CodeOffer);

/// Что предложить на этой странице.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Нечего.
    Nothing,
    /// Один код.
    One(CodeOffer),
    /// Несколько, выбирает хозяин.
    Choose(Vec<CodeOffer>),
}

#[derive(Debug)]
struct Held {
    id: u64,
    code: Secret,
    from: From,
    until: Instant,
    came: Option<Instant>,
    /// Поставлен: больше не предлагать, но прятать от мозга, пока жив.
    used: bool,
}

/// Карман.
pub struct Pocket {
    shelf: Box<dyn Shelf>,
    mine: Vec<(Part, Secret)>,
    unread: Vec<Part>,
    codes: Vec<Held>,
    next: u64,
    /// Сайты, куда уже ставились данные хозяина: там прячется и имя с городом.
    filled: Vec<Site>,
}

impl fmt::Debug for Pocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known: Vec<Part> = self.known().collect();
        f.debug_struct("Pocket")
            .field("known", &known)
            .field("codes", &self.codes.len())
            .finish_non_exhaustive()
    }
}

impl Pocket {
    /// Открыть карман: прочитать полку. Одна испорченная запись остальных не закрывает: она в
    /// [`Pocket::unread`], её можно стереть или вписать заново.
    ///
    /// # Errors
    /// Полка не отдала ничего.
    pub fn open(shelf: Box<dyn Shelf>) -> Result<Self, ShelfError> {
        let mut mine = Vec::new();
        let mut unread = Vec::new();
        let mut last = None;
        for part in Part::ALL {
            match shelf.read(part) {
                Ok(value) => mine.extend(value.map(|v| (part, v))),
                Err(e) => {
                    unread.push(part);
                    last = Some(e);
                }
            }
        }
        if let Some(e) = last.filter(|_| unread.len() == Part::ALL.len()) {
            return Err(e);
        }
        Ok(Self {
            shelf,
            mine,
            unread,
            codes: Vec::new(),
            next: 0,
            filled: Vec::new(),
        })
    }

    /// Какие данные хозяина есть, без значений.
    pub fn known(&self) -> impl Iterator<Item = Part> + '_ {
        self.mine.iter().map(|(part, _)| *part)
    }

    /// Хозяин вписал данное в своём окне. Из речи и от мозга сюда ничего не идёт.
    ///
    /// # Errors
    /// Значение не годится или полка не записала; прежнее остаётся.
    pub fn remember(&mut self, part: Part, value: &str) -> Result<(), BadValue> {
        let value = value.trim();
        let long = value.chars().count() > VALUE_MAX;
        if value.is_empty() || long || value.chars().any(char::is_control) {
            return Err(BadValue::Shape);
        }
        if looks_like_card(value) {
            return Err(BadValue::Card);
        }
        self.shelf.write(part, value)?;
        self.drop_part(part);
        self.mine.push((part, Secret::new(value.to_owned())));
        Ok(())
    }

    /// Стереть данное с диска и из памяти.
    ///
    /// # Errors
    /// Полка не стёрла: тогда данное на месте, и говорить «забыл» нельзя.
    pub fn forget(&mut self, part: Part) -> Result<(), ShelfError> {
        self.shelf.erase(part)?;
        self.drop_part(part);
        Ok(())
    }

    fn drop_part(&mut self, part: Part) {
        self.mine.retain(|(p, _)| *p != part);
        self.unread.retain(|p| *p != part);
    }

    /// Записи, которые есть, но не прочитались: сказать о них хозяину в его окне.
    #[must_use]
    pub fn unread(&self) -> &[Part] {
        &self.unread
    }

    /// Показать хозяину его данное в окне «Мои данные». Снимок этого окна мозгу не давать.
    pub fn show_owner(&self, part: Part, window: impl FnOnce(&str)) {
        if let Some(value) = self.value(part) {
            window(value);
        }
    }

    fn value(&self, part: Part) -> Option<&str> {
        let found = self.mine.iter().find(|(p, _)| *p == part);
        found.map(|(_, value)| value.text())
    }

    /// Взять код из письма. Мозг письма не видит; наружу идёт только метка.
    ///
    /// # Errors
    /// Кода нет, он старый, непонятный или от банка.
    pub fn take_letter(&mut self, letter: &Letter<'_>, now: Instant) -> Result<Label, NoCode> {
        self.sweep(now);
        let (from, shown) = match letter.from {
            Sender::Address(a) => (Site::of_sender(a).map(From::Site), a),
            Sender::Name(n) => (short_name(n).map(From::Name), n),
        };
        let from = from.ok_or(NoCode::Sender)?;
        let left = CODE_LIFE
            .checked_sub(letter.age.unwrap_or_default())
            .filter(|left| !left.is_zero())
            .ok_or(NoCode::Old)?;
        let money = match &from {
            From::Site(site) => site.is_money(letter.subject),
            From::Name(_) => about_money(letter.subject),
        };
        if money || about_money(shown) {
            return Err(NoCode::Money);
        }
        let code = match find_code(&format!("{}\n{}", letter.subject, letter.text)) {
            Found::One(code) => Secret::new(code),
            Found::Unsure => return Err(NoCode::Unsure),
            Found::Money => return Err(NoCode::Money),
            Found::None => return Err(NoCode::Absent),
        };
        let label = from.label();
        let until = now + left;
        // То же письмо, прочитанное ещё раз, не оживляет поставленный код.
        if self
            .codes
            .iter()
            .any(|h| h.from == from && h.code.text() == code.text())
        {
            return Ok(label);
        }
        self.next += 1;
        self.codes.push(Held {
            id: self.next,
            code,
            from,
            until,
            came: letter.age.and_then(|age| now.checked_sub(age)),
            used: false,
        });
        Ok(label)
    }

    /// Показать хозяину сам код в окне вопроса. Снимок этого окна мозгу не давать, значение не
    /// хранить. `false`: код уже поставлен или устарел.
    pub fn show_code(
        &mut self,
        offer: &CodeOffer,
        now: Instant,
        window: impl FnOnce(&str),
    ) -> bool {
        self.sweep(now);
        let held = self.codes.iter().find(|h| h.id == offer.id && !h.used);
        held.map(|h| window(h.code.text())).is_some()
    }

    /// Что предложить хозяину на странице, которая просит код. От одного отправителя годится только
    /// последний код; если есть код от самого сайта, чужие не показываются. Новые письма первыми.
    pub fn offer(&mut self, page: Page<'_>, now: Instant) -> Offer {
        self.sweep(now);
        let Some(site) = Site::of_page(page.url).filter(|s| !s.is_money(page.title)) else {
            return Offer::Nothing;
        };
        let newest = |h: &&Held| {
            let later = |o: &Held| o.from == h.from && (o.until, o.id) > (h.until, h.id);
            !h.used && !self.codes.iter().any(later)
        };
        let mut held: Vec<&Held> = self.codes.iter().filter(newest).collect();
        held.sort_by_key(|h| std::cmp::Reverse((h.until, h.id)));
        let mut offers: Vec<CodeOffer> = held
            .into_iter()
            .map(|h| CodeOffer {
                id: h.id,
                from: h.from.clone(),
                page: site.clone(),
                came: h.came,
            })
            .collect();
        let same = |o: &CodeOffer| o.same_site() == SameSite::Yes;
        if offers.iter().any(same) {
            offers.retain(same);
        }
        match (offers.pop(), offers.is_empty()) {
            (None, _) => Offer::Nothing,
            (Some(one), true) => Offer::One(one),
            (Some(last), false) => {
                offers.push(last);
                Offer::Choose(offers)
            }
        }
    }

    /// Поставить код, на который согласился хозяин. Один раз.
    ///
    /// # Errors
    /// Код устарел, страница сменилась или поле не для кода.
    pub fn fill_code(
        &mut self,
        agreed: AgreedCode,
        slot: &mut dyn Slot,
        now: Instant,
    ) -> Result<Filled, Refused> {
        self.sweep(now);
        let AgreedCode(offer) = agreed;
        let held = self
            .codes
            .iter_mut()
            .find(|h| h.id == offer.id && !h.used)
            .ok_or(Refused::Spent)?;
        fits(slot, &offer.page, FieldKind::Code)?;
        let put = slot.put(held.code.text());
        held.used = put != Err(SlotError::Untouched);
        put.map_err(|_| Refused::Slot)?;
        Ok(Filled {
            labels: vec![offer.from.label()],
            chars: held.code.text().chars().count(),
        })
    }

    /// Ставил ли Альфред данные хоть на один сайт. Пока нет, [`Pocket::mask`] страница не важна.
    #[must_use]
    pub fn has_filled(&self) -> bool {
        !self.filled.is_empty()
    }

    /// Текст экрана для мозга: значения заменены метками. `Cow::Owned` значит, что они на экране есть,
    /// и снимок этого окна мозгу не идёт.
    ///
    /// Телефон, почта, улица, дата рождения и коды прячутся везде. Имя, фамилия, индекс и город только
    /// на сайте, куда их ставил Альфред: в других местах это обычные слова.
    #[must_use]
    pub fn mask<'a>(&self, text: &'a str, page: Option<&Site>) -> Cow<'a, str> {
        let here = page.is_some_and(|p| self.filled.iter().any(|site| site.same_home(p)));
        let mut needles: Vec<Needle> = self
            .codes
            .iter()
            .map(|h| Needle::new(h.code.text(), h.from.label()))
            .collect();
        for (part, value) in &self.mine {
            let hidden = match part {
                Part::Phone | Part::Email | Part::Street | Part::BirthDate => true,
                Part::FirstName | Part::LastName | Part::PostCode | Part::City => here,
                Part::House | Part::Country => false,
            };
            if hidden {
                needles.extend(Needle::of_part(*part, value.text()));
            }
        }
        if let (Some(street), Some(house)) = (self.value(Part::Street), self.value(Part::House)) {
            let both = Secret::new(format!("{street} {house}"));
            needles.push(Needle::new(both.text(), Label::Mine(Mine::Address)));
        }
        mask(text, &needles)
    }

    /// Стереть устаревшие коды. Зовётся сам при каждом деле с кодами; между делами по часам.
    pub fn sweep(&mut self, now: Instant) {
        self.codes.retain(|h| h.until > now);
    }
}

/// Та ли страница и то ли поле, прямо перед печатью.
fn fits(slot: &dyn Slot, site: &Site, kind: FieldKind) -> Result<(), Refused> {
    let page = slot.page();
    let now = Site::of_page(page.url).ok_or(Refused::Unsafe)?;
    if now != *site {
        return Err(Refused::PageChanged);
    }
    if now.is_money(page.title) {
        return Err(Refused::Money);
    }
    if slot.kind() != kind {
        return Err(Refused::WrongField);
    }
    Ok(())
}

/// Имя отправителя для вопроса: одной короткой строкой.
fn short_name(name: &str) -> Option<Box<str>> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let name: String = words
        .join(" ")
        .chars()
        .filter(|c| c.is_alphanumeric() || " .-_&@".contains(*c))
        .take(40)
        .collect();
    (!name.is_empty()).then(|| name.into_boxed_str())
}

/// Номер карты: 16-19 цифр с верной контрольной суммой.
fn looks_like_card(value: &str) -> bool {
    let digits: Vec<u32> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| match (i % 2, d * 2) {
            (0, _) => *d,
            (_, twice) if twice > 9 => twice - 9,
            (_, twice) => twice,
        })
        .sum();
    (16..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}
