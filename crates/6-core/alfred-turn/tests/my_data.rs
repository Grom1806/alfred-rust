//! «Заполни моими данными» целиком: просьба, вымышленный сайт, слова Альфреда и то, что видит мозг.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use alfred_desktop::{ElementState, FakeDesktop, FakeUiHands, UiElement, UiRect, UiRole, UiScript};
use alfred_domain::{AppId, Origin, WindowRef};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_pocket::{Part, Pocket, Secret, Shelf, ShelfError};
use alfred_turn::{PlanReply, Probe, Rounds, TurnConfig, TurnEngine, TurnInput, TurnReply};

const EDIT: UiRole = UiRole::Edit;
const BUTTON: UiRole = UiRole::Button;

/// Телефона и даты рождения он о себе не вписал.
const DATA: [(Part, &str); 7] = [
    (Part::FirstName, "Пробус"),
    (Part::LastName, "Выдумкин"),
    (Part::Street, "Fantasieweg"),
    (Part::House, "77b"),
    (Part::PostCode, "99871"),
    (Part::City, "Nirgendstadt"),
    (Part::Email, "probe.x@nowhere.example"),
];

#[derive(Clone, Copy)]
struct Page {
    title: &'static str,
    address: &'static str,
    /// Подпись, вид, значение; курсор стоит в первом.
    items: &'static [(&'static str, UiRole, &'static str)],
}

const ORDER: Page = Page {
    title: "Kasse - Google Chrome",
    address: "https://www.shop.example/kasse",
    items: &[
        ("Vorname *", EDIT, ""),
        ("Nachname *", EDIT, ""),
        ("Straße und Hausnummer *", EDIT, ""),
        ("PLZ *", EDIT, ""),
        ("Ort *", EDIT, ""),
        ("E-Mail *", EDIT, ""),
        ("Telefon *", EDIT, ""),
        ("Wunschtermin *", EDIT, ""),
        ("Gutschein", EDIT, ""),
        ("Jetzt kaufen", BUTTON, ""),
    ],
};
const SIGN_UP: Page = Page {
    title: "Newsletter - Google Chrome",
    address: "https://brief.example/",
    items: &[("Suche", EDIT, ""), ("E-Mail", EDIT, "")],
};
const NEWS: Page = Page {
    title: "Новости - Google Chrome",
    address: "https://news.example/heute",
    items: &[("Читать", BUTTON, "")],
};

/// Полка в памяти.
struct Memory(Vec<(Part, String)>);

impl Shelf for Memory {
    fn read(&self, part: Part) -> Result<Option<Secret>, ShelfError> {
        let found = self.0.iter().find(|(p, _)| *p == part);
        Ok(found.map(|(_, v)| Secret::new(v.clone())))
    }
    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError> {
        self.0.push((part, value.to_owned()));
        Ok(())
    }
    fn erase(&mut self, part: Part) -> Result<(), ShelfError> {
        self.0.retain(|(p, _)| *p != part);
        Ok(())
    }
}

struct Rig {
    e: TurnEngine<&'static FakeDesktop, ManualClock, MemoryIntentLog>,
    desk: &'static FakeDesktop,
    ui: Arc<FakeUiHands>,
    window: WindowRef,
}

impl Rig {
    fn new(page: Page) -> Self {
        Self::knowing(&DATA, page)
    }

    fn knowing(data: &[(Part, &str)], page: Page) -> Self {
        let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
        let window = desk.add_window(AppId::new("chrome").unwrap());
        desk.set_foreground(window);
        desk.set_exe(window, "chrome.exe");
        let ui = Arc::new(FakeUiHands::new());
        ui.allow_keys().types_from(desk);
        let shelf = data.iter().map(|(p, v)| (*p, (*v).to_owned())).collect();
        let pocket = Pocket::open(Box::new(Memory(shelf))).unwrap();
        let e = TurnEngine::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&ui))
        .with_pocket(Arc::new(Mutex::new(pocket)));
        let rig = Self {
            e,
            desk,
            ui,
            window,
        };
        rig.show(page);
        rig
    }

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
            put(10 + i, name, *role, value, (150 + 50 * i, 190 + 50 * i));
        }
        self.ui
            .set_focused_runtime_id(&[10])
            .set_focused_password(page.items[0].0 == "Passwort");
    }

    fn say(&mut self, text: &str) -> TurnReply {
        let origin = Origin::OWNER_VOICE;
        self.e
            .handle(TurnInput { text, origin }, &CancelToken::new())
    }

    /// Просьба уходит мозгу, и он отвечает `lines`.
    fn brain(&mut self, wish: &str, lines: &str) -> PlanReply {
        let first = self.say(wish);
        assert_eq!(first.for_brain(wish), Some(wish), "{}", first.text);
        let screen = self.e.screen_context_for(wish);
        assert_clean(&screen.full);
        self.round(lines)
    }

    fn round(&mut self, lines: &str) -> PlanReply {
        let cancel = CancelToken::new();
        self.e
            .run_round([lines], &mut Rounds::default(), &cancel, &mut |_| {})
    }

    /// Что стоит в поле с этой подписью.
    fn value(&self, page: Page, name: &str) -> String {
        let at = page.items.iter().position(|(n, ..)| *n == name).unwrap();
        let id = 10 + i32::try_from(at).unwrap();
        let state = self.ui.state_of(&[id]).unwrap();
        state.value.unwrap_or_default().into()
    }

    fn typed(&self) -> String {
        self.desk.typed().join("|")
    }
}

/// Ни одного значения хозяина в том, что ушло мозгу, в речь или в журнал.
fn assert_clean(text: &str) {
    for (_, value) in DATA {
        assert!(!text.contains(value), "{value}: {text}");
    }
}

const TOLD: &str = "Вписал имя, фамилию, адрес и почту. О себе вы ещё не вписали телефон. Скажите \
    «открой мои данные», там и впишете. Остальное за вами.";

#[test]
fn a_form_is_filled_by_code_and_the_rest_is_left_to_him() {
    for ask in ["заполни форму", "Альфред, впиши сюда мои данные"]
    {
        let mut r = Rig::new(ORDER);
        assert!(matches!(r.e.probe(ask), Probe::Known { .. }), "{ask}");
        let reply = r.say(ask);
        assert!(!reply.needs_brain, "{ask}");
        assert_eq!(reply.text, TOLD);
        assert_clean(&format!("{reply:?}"));
        for (name, want) in [
            ("Vorname *", "Пробус"),
            ("Nachname *", "Выдумкин"),
            ("Straße und Hausnummer *", "Fantasieweg 77b"),
            ("PLZ *", "99871"),
            ("Ort *", "Nirgendstadt"),
            ("E-Mail *", "probe.x@nowhere.example"),
            ("Telefon *", ""),
            ("Gutschein", ""),
        ] {
            assert_eq!(r.value(ORDER, name), want, "{name}");
        }
        // Форму отправляет он сам.
        let keys = r.ui.sent_keys();
        assert!(keys.iter().all(|k| &**k == "ctrl+a"), "{keys:?}");
        assert_eq!(r.ui.invoked().len(), 0);
        // Второй раз вписывать нечего.
        assert!(r.say(ask).text.contains("Скажите «открой мои данные»"));
        assert_eq!(r.desk.typed().len(), 6);
    }
}

#[test]
fn one_datum_goes_where_the_cursor_is_or_where_it_is_asked() {
    let mut r = Rig::new(SIGN_UP);
    assert_eq!(r.say("впиши мою почту").text, "Вписал почту.");
    assert_eq!(r.value(SIGN_UP, "E-Mail"), "probe.x@nowhere.example");
    assert_eq!(r.value(SIGN_UP, "Suche"), "");

    // Улица, индекс и город стоят порознь, а курсор ещё в имени.
    let mut r = Rig::new(ORDER);
    let told = "Вписал адрес. Гляньте, всё ли верно, дальше вы сами.";
    assert_eq!(r.say("впиши мой адрес").text, told);
    assert_eq!(r.typed(), "Fantasieweg 77b|99871|Nirgendstadt");

    // «Введи мою почту» в связке с другим делом раньше печатало эти два слова.
    // Страница, которую мозг видел в прошлом деле, здесь ни при чём.
    let mut r = Rig::new(NEWS);
    r.e.screen_context_for("что нового");
    r.show(ORDER);
    r.say("введи моё имя и нажми Jetzt kaufen");
    assert_eq!(r.typed(), "Пробус");
}

#[test]
fn the_brain_names_a_label_and_the_code_puts_the_value() {
    let mut r = Rig::new(ORDER);
    let plan = r.brain("закажи это на мой адрес", "set форма = [мои данные]\n");
    assert!(plan.pending_consent.is_none(), "{plan:?}");
    assert_eq!(r.value(ORDER, "PLZ *"), "99871");
    assert_clean(&format!("{plan:?}"));
    assert_eq!(plan.text, TOLD);
}

/// Печать оборвалась без него: Альфред не говорит, что хозяин взял мышь, и мозг дальше не пишет.
#[test]
fn a_broken_typing_is_not_blamed_on_him() {
    let told = "Не допечатал имя, проверьте поле. Скажите ещё раз, и я продолжу.";
    let mut r = Rig::new(ORDER);
    r.desk.fail_typing();
    assert_eq!(r.say("заполни форму").text, told);

    let mut r = Rig::new(ORDER);
    r.desk.fail_typing();
    let plan = r.brain("закажи это на мой адрес", "set форма = [мои данные]\n");
    assert_eq!((&*plan.text, plan.more), (told, false), "{plan:?}");
}

#[test]
fn he_is_asked_once_when_he_did_not_ask_for_it() {
    for (answer, typed) in [("да", true), ("нет", false)] {
        let mut r = Rig::new(ORDER);
        let plan = r.brain("закончи это за меня", "set форма = [мои данные]\n");
        assert!(plan.pending_consent.is_some(), "{plan:?}");
        let ask = "Вписать ваши данные на shop.example? Скажите «да».";
        assert_eq!(plan.text, ask);
        assert_eq!(r.typed(), "");
        let reply = r.say(answer);
        assert_eq!(!r.typed().is_empty(), typed, "{}", reply.text);
        if typed {
            assert_eq!(reply.text, TOLD);
        }
    }
}

/// Разрешение только о том сайте, перед которым он просил: на другой мозг зашёл уже сам.
#[test]
fn a_site_he_did_not_mean_is_asked_about() {
    let mut r = Rig::new(NEWS);
    let ask = "закажи мне это на дом";
    r.say(ask);
    r.e.screen_context_for(ask);
    r.show(ORDER);
    let plan = r.round("look\n");
    assert!(plan.more, "{plan:?}");
    r.e.screen_context_round(ask, &Rounds::default());
    let plan = r.round("set форма = [мои данные]\n");
    assert!(plan.pending_consent.is_some(), "{plan:?}");
    assert_eq!(r.typed(), "");
    // А о названном вслух спрашивать нечего.
    let mut r = Rig::new(NEWS);
    let ask = "закажи мне это на shop.example";
    r.say(ask);
    r.e.screen_context_for(ask);
    r.show(ORDER);
    r.e.screen_context_round(ask, &Rounds::default());
    r.round("set форма = [мои данные]\n");
    assert_eq!(r.value(ORDER, "PLZ *"), "99871");
}

/// Туда, куда данные не ставятся, вопроса «да?» нет: он ничего не изменит.
#[test]
fn some_places_never_get_his_data() {
    let page = |title, address, items| Page {
        title,
        address,
        items,
    };
    let form = &ORDER.items[..6];
    for (front, want) in [
        (
            page(
                "Konto - Google Chrome",
                "https://www.sparkasse.de/antrag",
                form,
            ),
            "В банк",
        ),
        (
            page("Kasse - Google Chrome", "http://shop.example/kasse", form),
            "https",
        ),
        (
            page(
                "Kasse - Google Chrome (инкогнито)",
                "https://shop.example/kasse",
                form,
            ),
            "частное окно",
        ),
        (
            page(
                "Chat - Google Chrome",
                "https://chat.example/",
                &[("Напишите сообщение", EDIT, "")],
            ),
            "переписку",
        ),
        (
            page(
                "Login - Google Chrome",
                "https://shop.example/login",
                &[("Passwort", EDIT, "")],
            ),
            "Не вижу",
        ),
    ] {
        let mut r = Rig::new(front);
        let text = r.say("впиши мою почту").text;
        assert!(text.contains(want), "{want}: {text}");
        let plan = r.brain("закончи это за меня", "type [моя почта]\n");
        assert!(plan.pending_consent.is_none(), "{want}: {plan:?}");
        assert_eq!(r.typed(), "", "{want}");
    }
    let mut r = Rig::knowing(&[], ORDER);
    assert!(r.say("заполни форму").text.contains("открой мои данные"));
}

/// После вставки сайт показывает данные сам: мозг видит метки и может нажать то, что так назвал.
#[test]
fn the_brain_sees_labels_where_the_site_shows_his_data() {
    let done = Page {
        title: "Bestätigung - Google Chrome",
        address: "https://www.shop.example/kasse/2",
        items: &[
            ("Bestätigung an probe.x@nowhere.example", BUTTON, ""),
            ("Lieferung: Pробус, 99871 Nirgendstadt", BUTTON, ""),
        ],
    };
    let mut r = Rig::new(ORDER);
    r.say("заполни форму");
    r.show(done);
    let screen = r.e.screen_context_for("что дальше");
    assert_clean(&screen.full);
    assert!(
        screen.full.contains("Bestätigung an [моя почта]"),
        "{}",
        screen.full
    );
    r.round("press Bestätigung an [моя почта]\n");
    assert_eq!(r.ui.invoked(), [Box::from([10])]);
}

/// Курсор стоит в его собственном тексте или в поиске: чужое поле не место для замены.
#[test]
fn his_own_text_around_the_cursor_stays() {
    const NOTE: Page = Page {
        title: "Beschwerde - Google Chrome",
        address: "https://shop.example/hilfe",
        items: &[("Комментарий", EDIT, "Посылка пришла разбитой, пишите на")],
    };
    const FIND: Page = Page {
        title: "Shop - Google Chrome",
        address: "https://shop.example/",
        items: &[("Suche", EDIT, "")],
    };
    let mut r = Rig::new(NOTE);
    let text = r.say("впиши сюда мою почту").text;
    assert_eq!(r.typed(), "probe.x@nowhere.example", "{text}");
    assert!(r.ui.sent_keys().is_empty(), "{:?}", r.ui.sent_keys());
    // То же, когда метку между словами пишет мозг.
    let mut r = Rig::new(NOTE);
    r.brain(
        "добавь туда мою почту для ответа",
        "type  почту [моя почта], спасибо\n",
    );
    assert_eq!(r.typed(), "почту probe.x@nowhere.example, спасибо");
    assert!(r.ui.sent_keys().is_empty(), "{:?}", r.ui.sent_keys());

    let mut r = Rig::new(FIND);
    let text = r.say("впиши мою почту").text;
    assert_eq!(r.typed(), "", "{text}");
}
