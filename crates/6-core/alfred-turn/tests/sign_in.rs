//! Вход на вымышленном сайте: пароль подставил браузер, Альфред только ставит курсор и жмёт `Enter`.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, UiElement, UiOp, UiRect, UiRole, UiScript,
};
use alfred_domain::{AppId, Channel, Origin, Reversibility, WindowRef};
use alfred_domain::{WebEngine, WebScroll};
use alfred_exec::{
    CancelToken, Clock, ForeignText, HandsError, ManualClock, MemoryIntentLog, Opened, WebHands,
};
use alfred_pocket::{Part, Pocket, Secret, Shelf, ShelfError};
use alfred_turn::{CodeClick, Probe, TurnConfig, TurnEngine, TurnInput};

const EDIT: UiRole = UiRole::Edit;
const BUTTON: UiRole = UiRole::Button;

#[derive(Clone, Copy)]
struct Page {
    title: &'static str,
    address: &'static str,
    /// Подпись, вид, значение; курсор браузер ставит в первое поле.
    items: &'static [(&'static str, UiRole, &'static str)],
}

const NEWS: Page = Page {
    title: "Новости - Google Chrome",
    address: "https://news.example/heute",
    items: &[("Войти", BUTTON, "")],
};
const PASSWORD: Page = Page {
    title: "Вход - Google Chrome",
    address: "https://github.com/login",
    items: &[
        ("Пароль", EDIT, "тайна"),
        ("Почта", EDIT, "kunde@example.org"),
        ("Войти", BUTTON, ""),
    ],
};
const NAME: Page = Page {
    items: &[("Почта", EDIT, "kunde@example.org"), ("Далее", BUTTON, "")],
    ..PASSWORD
};
const NO_NAME: Page = Page {
    items: &[("Почта", EDIT, ""), ("Далее", BUTTON, "")],
    ..PASSWORD
};
const CODE: Page = Page {
    items: &[("Код из письма", EDIT, ""), ("Далее", BUTTON, "")],
    ..PASSWORD
};
const START: Page = Page {
    title: "GitHub - Google Chrome",
    address: "https://github.com/",
    items: &[("Sign in", UiRole::Hyperlink, "")],
};
const HOME: Page = Page {
    title: "Мои проекты - Google Chrome",
    address: "https://github.com/dashboard",
    items: &[("Новый проект", BUTTON, "")],
};

/// Сайт отвечает следующей страницей на `Enter` и на нажатую ссылку.
struct Site {
    desk: &'static FakeDesktop,
    ui: Arc<FakeUiHands>,
    window: WindowRef,
    next: Mutex<Vec<Page>>,
    steps: Mutex<usize>,
    owner_moves: bool,
}

impl Site {
    fn show(&self, page: Page) {
        self.desk.set_title(self.window, page.title);
        self.ui.clear();
        let put = |id: i32, name: &str, role, value: &str, (top, bottom)| {
            let mut el = UiElement::new([id].into(), name, role, true);
            el.rect = Some(UiRect {
                left: 10,
                top,
                right: 900,
                bottom,
            });
            let state = ElementState {
                enabled: true,
                value: Some(value.into()),
                ..ElementState::default()
            };
            self.ui.add(el, UiScript::Done).set_state(&[id], state);
        };
        put(1, "Страница", UiRole::Document, page.address, (100, 900));
        for (i, (name, role, value)) in (0..).zip(page.items) {
            put(10 + i, name, *role, value, (200 + 50 * i, 240 + 50 * i));
        }
        // Почта открывается второй вкладкой.
        let mail = page.address.contains("mail.");
        for (id, name, left) in [(50, CODE.title, 10), (51, page.title, 400)] {
            if id == 50 || mail {
                let name = name.trim_end_matches(" - Google Chrome");
                let mut tab = UiElement::new([id].into(), name, UiRole::Tab, true);
                let rect = |left, right| UiRect {
                    left,
                    top: 5,
                    right,
                    bottom: 25,
                };
                tab.rect = Some(rect(left, left + 300));
                let state = ElementState {
                    selected: Some(mail == (id == 51)),
                    ..ElementState::default()
                };
                self.ui.add(tab, UiScript::Done).set_state(&[id], state);
                let mut shut = UiElement::new([id + 10].into(), "Закрыть", BUTTON, true);
                shut.rect = Some(rect(left + 270, left + 290));
                self.ui.add(shut, UiScript::Removes(id));
            }
        }
        self.ui
            .set_focused_runtime_id(&[10])
            .set_focused_password(page.items[0].0 == "Пароль");
    }

    fn answer(&self) {
        let done = self.ui.sent_keys().len() + self.ui.invoked().len();
        let mut steps = self.steps.lock().unwrap();
        let mut next = self.next.lock().unwrap();
        if done > *steps && !next.is_empty() {
            *steps = done;
            self.show(next.remove(0));
        }
    }
}

impl WebHands for Site {
    fn show_owner(&self, _: &str) -> Result<(), HandsError> {
        let mut next = self.next.lock().unwrap();
        if next.is_empty() {
            return Err(HandsError::Unavailable);
        }
        self.desk.set_foreground(self.window);
        self.show(next.remove(0));
        if self.owner_moves {
            self.desk.owner_touches(0, 1);
        }
        Ok(())
    }
    fn show(&self, _: &str) -> Result<Opened, HandsError> {
        Err(HandsError::Unavailable)
    }
    fn search(&self, _: WebEngine, _: &str) -> Result<Opened, HandsError> {
        Err(HandsError::Unavailable)
    }
    fn read_page(&self, _: usize) -> Result<ForeignText, HandsError> {
        Err(HandsError::Unavailable)
    }
    fn back(&self) -> Result<(), HandsError> {
        Err(HandsError::Unavailable)
    }
    fn scroll(&self, _: WebScroll) -> Result<bool, HandsError> {
        Err(HandsError::Unavailable)
    }
    fn click_text(&self, _: &str, _: Reversibility) -> Result<(), HandsError> {
        Err(HandsError::Unavailable)
    }
}

/// Данных хозяина в кармане нет, коды он держит в памяти.
struct Bare;

impl Shelf for Bare {
    fn read(&self, _: Part) -> Result<Option<Secret>, ShelfError> {
        Ok(None)
    }
    fn write(&mut self, _: Part, _: &str) -> Result<(), ShelfError> {
        Ok(())
    }
    fn erase(&mut self, _: Part) -> Result<(), ShelfError> {
        Ok(())
    }
}

struct SiteClock(ManualClock, Arc<Site>);

impl Clock for SiteClock {
    fn now(&self) -> Duration {
        self.0.now()
    }
    fn sleep(&self, d: Duration) {
        self.0.sleep(d);
        self.1.answer();
    }
}

type Engine = TurnEngine<&'static FakeDesktop, SiteClock, MemoryIntentLog>;

/// Впереди `front`, дальше сайт показывает `next`.
fn rig(front: Page, next: &[Page], owner_moves: bool) -> (Engine, Arc<Site>) {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("chrome").unwrap());
    desk.set_foreground(window);
    desk.set_exe(window, "chrome.exe");
    let ui = Arc::new(FakeUiHands::new());
    ui.allow_keys();
    let site = Arc::new(Site {
        desk,
        ui: Arc::<FakeUiHands>::clone(&ui),
        window,
        next: Mutex::new(next.to_vec()),
        steps: Mutex::default(),
        owner_moves,
    });
    site.show(front);
    let e = TurnEngine::new(
        desk,
        SiteClock(ManualClock::new(), Arc::<Site>::clone(&site)),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(ui)
    .with_web(Arc::<Site>::clone(&site))
    .with_pocket(Arc::new(Mutex::new(Pocket::open(Box::new(Bare)).unwrap())));
    (e, site)
}

/// Что сказал Альфред и какие клавиши нажал.
fn say(e: &mut Engine, site: &Site, text: &str, channel: Channel) -> (String, String) {
    let origin = Origin::Owner { channel };
    let reply = e.handle(TurnInput { text, origin }, &CancelToken::new());
    assert!(!reply.needs_brain, "{text}");
    let journal = format!("{reply:?}{:?}", site.ui.ops());
    assert!(!journal.contains("тайна") && !journal.contains("kunde"));
    (reply.text, site.ui.sent_keys().join(" "))
}

#[test]
fn a_saved_password_is_sent_by_a_real_key_and_only_once() {
    let ask = "зайди в мой аккаунт на github.com";
    let (mut e, site) = rig(NEWS, &[START, NAME, PASSWORD, HOME], false);
    assert!(matches!(e.probe(ask), Probe::Known { .. }));
    let (text, keys) = say(&mut e, &site, ask, Channel::Voice);
    assert_eq!((&*text, &*keys), ("Вошёл.", "enter enter"));
    let focused = |(_, op): &(_, UiOp)| matches!(op, UiOp::Focus);
    assert!(site.ui.ops().iter().all(focused), "{:?}", site.ui.ops());

    // Сайт называют и словом, в любом падеже.
    for ask in [
        "зайди на гитхаб в мой аккаунт",
        "войди в мой аккаунт на гитхабе",
    ] {
        assert!(matches!(e.probe(ask), Probe::Known { .. }), "{ask}");
    }
    assert!(matches!(e.probe("войди в шкаф"), Probe::Unknown));

    for (front, next, want, sent) in [
        (PASSWORD, vec![], "не впустил", "enter"),
        (PASSWORD, vec![PASSWORD], "не впустил", "enter"),
        (PASSWORD, vec![CODE], "просит код", "enter"),
        (NO_NAME, vec![], "Выберите аккаунт", "down"),
        (HOME, vec![], "уже вошли", ""),
    ] {
        let (mut e, site) = rig(front, &next, false);
        let (text, keys) = say(&mut e, &site, "войди в мой аккаунт", Channel::Voice);
        assert!(text.contains(want), "{want}: {text}");
        assert_eq!(keys, sent, "{want}");
    }
}

#[test]
fn a_bank_a_private_window_a_remote_request_and_the_owners_hand_stop_it() {
    let bank = Page {
        title: "Online-Banking - Google Chrome",
        address: "https://www.sparkasse.de/login",
        ..PASSWORD
    };
    let private = Page {
        title: "Вход - Google Chrome (инкогнито)",
        ..PASSWORD
    };
    for (front, channel, want) in [
        (bank, Channel::Voice, "банк"),
        (private, Channel::Voice, "частное окно"),
        (PASSWORD, Channel::Remote, "за компьютером"),
    ] {
        let (mut e, site) = rig(front, &[HOME], false);
        let (text, keys) = say(&mut e, &site, "залогинься", channel);
        assert!(text.contains(want), "{want}: {text}");
        assert_eq!(keys, "", "{want}");
    }
    let (mut e, site) = rig(NEWS, &[PASSWORD, HOME], true);
    let (text, keys) = say(&mut e, &site, "войди на github.com", Channel::Voice);
    assert_eq!((&*text, &*keys), ("Вижу, вы взялись сами. Не мешаю.", ""));
}

const LIST: Page = Page {
    title: "Поиск - Почта - Google Chrome",
    address: "https://mail.google.com/mail/u/0/#search/x",
    items: &[(
        "не прочитано, GitHub, Подтвердите вход, 14:32, Здравствуйте",
        UiRole::Hyperlink,
        "",
    )],
};
const LETTER: Page = Page {
    title: "Подтвердите вход - Почта - Google Chrome",
    items: &[("Ваш код для входа: 482913", UiRole::Text, "")],
    ..LIST
};

#[test]
fn a_mailed_code_is_put_in_only_after_yes_and_is_never_told() {
    let ask = "достань код из почты";
    let origin = |channel| Origin::Owner { channel };
    for (answer, channel, typed) in [
        ("да", Channel::Voice, "482913"),
        ("вставь", Channel::Voice, "482913"),
        ("нет", Channel::Voice, ""),
        ("да", Channel::Remote, ""),
    ] {
        let (mut e, site) = rig(CODE, &[LIST, LETTER, CODE], false);
        let mut told = String::new();
        for (text, channel) in [(ask, Channel::Voice), (answer, channel), ("да", channel)] {
            let origin = origin(channel);
            let reply = e.handle(TurnInput { text, origin }, &CancelToken::new());
            if text == ask {
                let question = reply.aloud().unwrap_or_default();
                assert!(
                    question.ends_with("Вставить?"),
                    "{}: {question}",
                    reply.text
                );
                assert!(question.contains("GitHub") && !reply.text.contains("GitHub"));
                assert!(e.awaiting_consent());
                assert_eq!(site.desk.typed().concat(), "");
                told.push_str(&question);
            }
            told = format!("{told}{reply:?}");
        }
        assert!(!told.contains("482913"), "{told}");
        assert_eq!(site.desk.typed().concat(), typed, "{answer} {channel:?}");
        assert_eq!(site.ui.sent_keys().len(), 0);
    }
}

/// Список писем: каждое одной строкой, как в почте.
macro_rules! list {
    ($($letter:literal),*) => {
        Page { items: &[$(($letter, UiRole::Hyperlink, "")),*], ..LIST }
    };
}

#[test]
fn a_code_is_looked_for_in_the_letter_of_the_open_site_first() {
    const BANK: &str = "Это код банка или оплаты, его вводите сами.";
    let steam = Page {
        title: "Steam - Google Chrome",
        address: "https://store.steampowered.com/login",
        ..CODE
    };
    let ask = |e: &mut Engine| {
        let origin = Origin::Owner {
            channel: Channel::Voice,
        };
        let text = "достань код из почты";
        let reply = e.handle(TurnInput { text, origin }, &CancelToken::new());
        reply.aloud().unwrap_or(reply.text)
    };
    let bank = list!(
        "Sparkasse, Zahlung, 14:33, Ihr Code 111111",
        "GitHub, Вход, 14:32, Код 482913"
    );
    let other = list!(
        "Steam, Вход, 14:33, Код 111111",
        "GitHub, Новости, 14:32, Привет",
        "GitHub, Вход, 14:31, Код 482913"
    );
    let unread = list!(
        "Steam, Вход, 14:33, Код 111111",
        "GitHub, Вход, 14:32, Привет"
    );
    let paid = list!(
        "Steam, Вход, 14:33, Код 111111",
        "GitHub, Payment, 14:32, Code 482913"
    );
    for (next, want) in [
        (&[bank, CODE][..], "«GitHub»"),
        (&[other, CODE], "«GitHub»"),
        (&[unread, LETTER, CODE], "«GitHub»"),
        (&[paid, CODE], BANK),
    ] {
        let (mut e, _) = rig(CODE, next, false);
        let told = ask(&mut e);
        assert!(told.contains(want), "{told}");
    }
    // Код, взятый для другого сайта, лежит в кармане, но спрашивают здесь о новом.
    let next = [
        list!("GitHub, Вход, 14:32, Код 482913"),
        CODE,
        list!("Steam, Вход, 14:36, Код 111111"),
        steam,
    ];
    let (mut e, site) = rig(CODE, &next, false);
    assert!(ask(&mut e).contains("«GitHub»"));
    site.show(steam);
    let told = ask(&mut e);
    assert!(told.contains("«Steam»"), "{told}");
}

/// Спросить код на `front`, ответить `answers`: что напечатано и что прозвучало.
fn code_asked(front: Page, next: &[Page], app: Option<&str>, answers: &[&str]) -> (String, String) {
    let (mut e, site) = rig(front, next, false);
    if let Some(exe) = app {
        let window = site.desk.add_window(AppId::new("game").unwrap());
        site.desk.set_exe(window, exe);
        site.desk.set_title(window, "Подтвердите вход");
        site.desk.set_foreground(window);
    }
    let mut told = String::new();
    for text in ["достань код из почты"].iter().chain(answers) {
        let origin = Origin::Owner {
            channel: Channel::Voice,
        };
        let reply = e.handle(TurnInput { text, origin }, &CancelToken::new());
        told = format!("{told}\n{}", reply.aloud().unwrap_or(reply.text));
        site.answer();
    }
    (site.desk.typed().concat(), told)
}

#[test]
fn of_several_codes_the_newest_of_this_place_goes_in_and_a_strange_one_is_chosen() {
    let twice = list!(
        "GitHub, Вход, 14:33, Код 222222",
        "GitHub, Вход, 14:31, Код 111111"
    );
    // Новый код в начале письма не виден: старый вместо него не берётся.
    let hidden = list!(
        "GitHub 2, Код для входа, 14:33, Здравствуйте",
        "GitHub, Вход, 14:31, Код 111111"
    );
    let chain = Page {
        items: &[
            ("GitHub", UiRole::Text, ""),
            ("Код 111111", UiRole::Text, ""),
            ("GitHub", UiRole::Text, ""),
            ("Код 222222", UiRole::Text, ""),
        ],
        ..LETTER
    };
    let strange = list!(
        "Steam, Вход, 14:33, Код 333333",
        "Discord, Вход, 14:32, Код 444444",
        "Steam, Вход, 14:31, Код 111111"
    );
    let steam = Some("steam.exe");
    for (next, app, answers, typed) in [
        (&[twice, CODE][..], None, &["да"][..], "222222"),
        (&[hidden, chain, CODE], None, &["да"], "222222"),
        (&[strange, CODE], None, &["да"], ""),
        (&[strange, CODE], None, &["да", "от дискорда"], "444444"),
        (&[strange, CODE], None, &["второй"], "444444"),
        (&[strange, CODE], None, &["стим"], "333333"),
        (&[strange, CODE], steam, &["да"], "333333"),
    ] {
        let (put, told) = code_asked(CODE, next, app, answers);
        assert_eq!(put, typed, "{answers:?} {app:?}: {told}");
        assert!(
            !told.contains("333333") && !told.contains("222222"),
            "{told}"
        );
    }
}

#[test]
fn a_sign_in_goes_on_to_the_code_and_the_window_shows_and_puts_it() {
    let list = list!("GitHub, Вход, 14:32, Код 482913");
    let (mut e, site) = rig(PASSWORD, &[CODE, list, CODE], false);
    let (text, _) = say(&mut e, &site, "войди в мой аккаунт", Channel::Voice);
    assert!(text.contains("Код нашёл"), "{text}");
    let card = e.code_card().unwrap();
    assert_eq!((&*card.place, card.rows.len()), ("github.com", 1));
    assert!(card.rows[0].ours);
    let mut shown = String::new();
    assert!(e.show_code(0, |code| shown.push_str(code)));
    assert_eq!(shown, "482913");
    assert!(e.code_click(CodeClick::Put(0)).text.starts_with("Вставил"));
    assert_eq!(site.desk.typed().concat(), "482913");
    assert_eq!(e.code_card(), None);
}

#[test]
fn a_no_is_a_no_and_a_letter_that_names_the_site_only_in_its_subject_counts() {
    let nameless = list!("noreply, Your GitHub code, 14:33, Code 222222");
    let net = list!("Net, Вход, 14:33, Код 333333");
    for (letters, answer, typed) in [(nameless, "да", "222222"), (net, "нет", "")] {
        let (put, told) = code_asked(CODE, &[letters, CODE], None, &[answer]);
        assert_eq!(put, typed, "{told}");
    }
    // Письмо не о входе остаётся непрочитанным.
    let private = list!("Мама, Ужин, 14:33, приходи к семи");
    let (mut e, site) = rig(CODE, &[private, CODE], false);
    let (told, _) = say(&mut e, &site, "достань код из почты", Channel::Voice);
    assert!(told.contains("Свежего письма"), "{told}");
    assert!(!site.ui.invoked().iter().any(|i| **i == [10]));
}
