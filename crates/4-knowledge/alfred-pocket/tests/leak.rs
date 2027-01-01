//! Одна проверка на утечку: в карман кладутся поддельные код и данные, карман проходит вход и форму, и
//! ни одно значение не должно найтись в том, что он отдаёт мозгу, журналу, голосу и ошибкам.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use alfred_pocket::{
    BadValue, CODE_LIFE, FieldKind, Letter, Mine, NoCode, Offer, Page, Part, Piece, Pocket,
    Refused, SameSite, Secret, Sender, Shelf, ShelfError, Site, Slot, SlotError,
};

const DATA: [(Part, &str); 10] = [
    (Part::FirstName, "Пробус"),
    (Part::LastName, "Выдумкин"),
    (Part::Street, "Fantasieweg"),
    (Part::House, "77b"),
    (Part::PostCode, "99871"),
    (Part::City, "Nirgendstadt"),
    (Part::Country, "Lummerland"),
    (Part::Phone, "+49 151 55501234"),
    (Part::Email, "probe.x@nowhere.example"),
    (Part::BirthDate, "31.12.1899"),
];
const CODE: &str = "482913";
/// Запись, которую полка прочитать не может.
const BROKEN: &str = "?";

/// Полка в памяти: переживает закрытие кармана, как диск.
#[derive(Clone, Default)]
struct Disk(Arc<Mutex<Vec<(Part, String)>>>);

impl Shelf for Disk {
    fn read(&self, part: Part) -> Result<Option<Secret>, ShelfError> {
        let all = self.0.lock().unwrap();
        let found = all.iter().find(|(p, _)| *p == part);
        if found.is_some_and(|(_, v)| v == BROKEN) {
            return Err(ShelfError(-1));
        }
        Ok(found.map(|(_, v)| Secret::new(v.clone())))
    }
    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError> {
        self.erase(part)?;
        self.0.lock().unwrap().push((part, value.to_owned()));
        Ok(())
    }
    fn erase(&mut self, part: Part) -> Result<(), ShelfError> {
        self.0.lock().unwrap().retain(|(p, _)| *p != part);
        Ok(())
    }
}

struct Field {
    url: &'static str,
    title: &'static str,
    kind: FieldKind,
    fails: Option<SlotError>,
    got: Vec<String>,
}

fn field(url: &'static str, kind: FieldKind) -> Field {
    Field {
        url,
        title: "Sign in",
        kind,
        fails: None,
        got: Vec::new(),
    }
}

impl Slot for Field {
    fn page(&self) -> Page<'_> {
        Page {
            url: self.url,
            title: self.title,
        }
    }
    fn kind(&self) -> FieldKind {
        self.kind
    }
    fn put(&mut self, value: &str) -> Result<(), SlotError> {
        if let Some(e) = self.fails.take() {
            return Err(e);
        }
        self.got.push(value.to_owned());
        Ok(())
    }
}

fn letter(from: &'static str, text: &'static str, minutes: u64) -> Letter<'static> {
    Letter {
        from: Sender::Address(from),
        subject: "Sign in",
        text,
        age: Some(Duration::from_mins(minutes)),
    }
}

const GITHUB: &str = "GitHub <noreply@github.com>";
const LOGIN: &str = "https://github.com/login/device";
const LOGIN_PAGE: Page<'static> = Page {
    url: LOGIN,
    title: "Sign in",
};

fn one(offer: Offer) -> alfred_pocket::CodeOffer {
    match offer {
        Offer::One(one) => one,
        other => panic!("ждали один код: {other:?}"),
    }
}

#[test]
fn values_reach_the_field_and_nothing_else() {
    let now = Instant::now();
    let disk = Disk::default();
    let mut out: Vec<String> = Vec::new();
    let mut pocket = Pocket::open(Box::new(disk.clone())).unwrap();
    for (part, value) in DATA {
        pocket.remember(part, value).unwrap();
    }
    // После перезапуска данные на месте.
    let mut pocket = Pocket::open(Box::new(disk.clone())).unwrap();
    assert_eq!(pocket.known().count(), DATA.len());

    let label = pocket.take_letter(&letter(GITHUB, "Your code: 482913", 1), now);
    out.push(format!("{label:?} {}", label.as_ref().unwrap()));
    let offer = one(pocket.offer(LOGIN_PAGE, now));
    out.push(format!("{offer:?} {} {}", offer.label(), offer.question()));
    let agreed = offer.clone().owner_agreed();
    out.push(format!("{agreed:?} {pocket:?}"));
    let mut slot = field(LOGIN, FieldKind::Code);
    let filled = pocket.fill_code(agreed, &mut slot, now).unwrap();
    out.push(format!("{filled:?} {filled}"));
    assert_eq!(slot.got, [CODE]);
    let again = pocket.fill_code(offer.owner_agreed(), &mut slot, now);
    out.push(format!("{again:?} {}", again.as_ref().unwrap_err()));
    out.push(pocket.mask("Код 482 913 принят", None).into_owned());

    let shop = Site::of_page("https://shop.example/order").unwrap();
    let mut form = field("https://shop.example/order", FieldKind::Form);
    let ones = Part::ALL.into_iter().map(Mine::One);
    for what in ones.chain([Mine::FullName, Mine::Address]) {
        let what = [Piece::Mine(what)];
        let filled = pocket.fill_mine(&what, &shop, &mut form).unwrap();
        out.push(format!("{filled:?} {filled}"));
    }
    assert_eq!(
        form.got.last().unwrap(),
        "Fantasieweg 77b, 99871 Nirgendstadt"
    );
    // Форма показывает введённое, иногда в своём виде.
    let screen = format!(
        "{}\n0151 5550-1234 PROBE.X@nowhere.example ?m=probe.x%40nowhere.example 1899-12-31 Привет, Пробус!",
        form.got
            .join("\n")
            .replace("Lummerland", "")
            .replace("\n77b\n", "\n")
    );
    out.push(pocket.mask(&screen, Some(&shop)).into_owned());

    let all = out.join("\n").to_lowercase();
    let secrets = DATA.iter().map(|(_, v)| *v);
    for secret in secrets.chain([CODE, "482 913", "5550", "1899", "probe.x"]) {
        assert!(!all.contains(&secret.to_lowercase()), "{secret} в:\n{all}");
    }
    // Чужой текст не портится.
    for text in ["Погода: Nirgendstadt, 77b", "Заказ 4829134"] {
        assert_eq!(pocket.mask(text, None), text);
    }
    // Подпись, которую экран обрезал посреди значения.
    assert_eq!(
        pocket.mask("Google-Konto (probe.x@no…), кнопка", None),
        "Google-Konto ([моя почта]…), кнопка"
    );

    // Дом хозяин мог вписать прямо в улицу.
    let whole = [Piece::Mine(Mine::StreetHouse)];
    for (street, house, put) in [
        ("Fantasieweg 77b", None, Some("Fantasieweg 77b")),
        ("Fantasieweg", None, None),
        ("Fantasieweg", Some("77b"), Some("Fantasieweg 77b")),
    ] {
        pocket.forget(Part::House).unwrap();
        pocket.remember(Part::Street, street).unwrap();
        if let Some(house) = house {
            pocket.remember(Part::House, house).unwrap();
        }
        form.got.clear();
        let got = pocket.fill_mine(&whole, &shop, &mut form);
        assert_eq!(got.is_ok(), put.is_some(), "{street} {house:?}");
        assert_eq!(form.got.last().map(String::as_str), put);
    }

    pocket.forget(Part::Phone).unwrap();
    assert!(
        !disk
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|(p, _)| *p == Part::Phone)
    );
    let phone = [Piece::Mine(Mine::One(Part::Phone))];
    let gone = pocket.fill_mine(&phone, &shop, &mut form);
    assert_eq!(gone, Err(Refused::Unknown(Part::Phone)));

    // Испорченная запись не закрывает остальные и стирается.
    pocket.remember(Part::Phone, BROKEN).unwrap();
    let mut pocket = Pocket::open(Box::new(disk)).unwrap();
    assert_eq!(pocket.unread(), [Part::Phone]);
    assert_eq!(pocket.known().count(), DATA.len() - 1);
    pocket.forget(Part::Phone).unwrap();
    assert_eq!(pocket.unread().len(), 0);
}

#[test]
fn a_code_goes_only_where_the_owner_agreed() {
    let now = Instant::now();
    let mut pocket = Pocket::open(Box::new(Disk::default())).unwrap();
    for (from, text, minutes, want) in [
        (GITHUB, "Your code: 482913", 11, NoCode::Old),
        (GITHUB, "Welcome!", 1, NoCode::Absent),
        (
            "Sparkasse <info@sparkasse.de>",
            "Ihr Code: 482913",
            1,
            NoCode::Money,
        ),
        ("GitHub", "Your code: 482913", 1, NoCode::Sender),
    ] {
        assert_eq!(
            pocket.take_letter(&letter(from, text, minutes), now),
            Err(want)
        );
    }
    assert_eq!(pocket.offer(LOGIN_PAGE, now), Offer::Nothing);

    // Поддельная страница: хозяин видит оба адреса.
    let github = letter(GITHUB, "Your code: 482913", 2);
    pocket.take_letter(&github, now).unwrap();
    let fake = Page {
        url: "https://github.com.evil.example/",
        title: "Sign in",
    };
    let offer = one(pocket.offer(fake, now));
    assert_eq!(offer.same_site(), SameSite::No);
    let question = offer.question();
    assert!(question.contains("github.com, а открыт сайт github.com.evil.example"));

    // Согласие дано на одну страницу и на поле кода.
    let ok = one(pocket.offer(LOGIN_PAGE, now));
    for (url, kind, want) in [
        (
            "https://evil.example/",
            FieldKind::Code,
            Refused::PageChanged,
        ),
        ("http://github.com/", FieldKind::Code, Refused::Unsafe),
        (LOGIN, FieldKind::Other, Refused::WrongField),
        (LOGIN, FieldKind::Form, Refused::WrongField),
    ] {
        let mut slot = field(url, kind);
        let got = pocket.fill_code(ok.clone().owner_agreed(), &mut slot, now);
        assert_eq!(got, Err(want));
        assert_eq!(slot.got, [""; 0]);
    }
    // Поле не далось совсем: можно ещё раз. Напечаталось наполовину: код потрачен.
    let mut slot = field(LOGIN, FieldKind::Code);
    for (fails, left) in [(SlotError::Untouched, true), (SlotError::Partly, false)] {
        slot.fails = Some(fails);
        let got = pocket.fill_code(ok.clone().owner_agreed(), &mut slot, now);
        assert_eq!(got, Err(Refused::Slot));
        assert_eq!(pocket.offer(LOGIN_PAGE, now) != Offer::Nothing, left);
    }
    pocket.take_letter(&github, now).unwrap();
    assert_eq!(
        pocket.offer(LOGIN_PAGE, now),
        Offer::Nothing,
        "то же письмо"
    );

    // Новый код вместо прежнего; через десять минут от письма пропадает.
    let fresh = letter(GITHUB, "Your code: 555777", 0);
    pocket.take_letter(&fresh, now).unwrap();
    let offer = one(pocket.offer(LOGIN_PAGE, now));
    let late = now + CODE_LIFE;
    let got = pocket.fill_code(offer.owner_agreed(), &mut slot, late);
    assert_eq!(got, Err(Refused::Spent));
    assert_eq!(slot.got, [""; 0]);

    // Строка списка: видно только имя. Мозгу его не отдаём, хозяин видит имя и сайт.
    let row = |name| Letter {
        from: Sender::Name(name),
        age: None,
        ..letter("", "Your code: 654321", 0)
    };
    let bank = pocket.take_letter(&row("Volksbank"), late);
    assert_eq!(bank, Err(NoCode::Money));
    let label = pocket.take_letter(&row("noreply@github.com"), late);
    assert_eq!(label.unwrap().to_string(), "[код из письма]");
    let offer = one(pocket.offer(LOGIN_PAGE, late));
    assert_eq!(offer.same_site(), SameSite::Unseen);
    assert_eq!(
        offer.question(),
        "Код из письма от «noreply@github.com», адреса не видно. Открыт сайт github.com. \
         Когда пришло письмо, не видно. Вставить?"
    );

    let card = pocket.remember(Part::Phone, "4111 1111 1111 1111");
    assert_eq!(card, Err(BadValue::Card));
}
