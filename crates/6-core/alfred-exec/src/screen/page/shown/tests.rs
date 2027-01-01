//! Что из окна браузера доходит до мозга: с закрытой страницы ни слова, с открытой только своё.

use std::sync::Arc;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, OpenText, UiElement, UiRect, UiRole, UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Origin, PAGE_MARK, Target, TurnId,
    WindowRef,
};

use crate::{
    CancelToken, Clock, ExecConfig, Executor, FakeFiles, FakeWeb, FrontPage, ManualClock,
    MemoryIntentLog, ScreenBuilt, StaleScreen,
};

/// Номера элементов: строка адреса и поле на странице.
const BAR: i32 = 3;
const FIELD: i32 = 6;

/// Страница, о которой мозгу можно рассказать.
const OPEN: (&str, &str) = ("Рецепт борща - Google Chrome", "recepty.example.com/borsch");

struct Rig {
    ex: Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>,
    desk: &'static FakeDesktop,
    hands: Arc<FakeUiHands>,
    win: WindowRef,
}

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn at(id: i32, name: &str, role: UiRole, place: [i32; 4]) -> UiElement {
    let [left, top, right, bottom] = place;
    let mut el = UiElement::new([1, id].into(), name, role, true);
    el.rect = Some(UiRect {
        left,
        top,
        right,
        bottom,
    });
    el
}

fn says(value: &str) -> ElementState {
    ElementState {
        enabled: true,
        value: Some(value.into()),
        ..ElementState::default()
    }
}

/// Chrome впереди: соседняя вкладка, закладка и строка адреса, под ними страница с кнопкой и
/// полем, в поле курсор. `before` стоит в дереве раньше страницы.
fn rig(title: &str, address: &str, before: &[UiElement]) -> Rig {
    rig_awake_after(0, title, address, before)
}

/// То же, но страница приходит в дерево лишь после `looks` взглядов на окно.
fn rig_awake_after(looks: usize, title: &str, address: &str, before: &[UiElement]) -> Rig {
    // Стол живёт до конца теста; утечка в тесте безвредна.
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let win = desk.add_window(app("chrome"));
    desk.set_exe(win, "chrome.exe").set_foreground(win);
    if !title.is_empty() {
        desk.set_title(win, title);
    }
    let window = [
        at(1, "Соседняя вкладка", UiRole::Tab, [0, 0, 200, 30]),
        at(2, "Закладка хозяина", UiRole::Button, [0, 60, 150, 90]),
        at(BAR, "Адресная строка", UiRole::Edit, [200, 30, 900, 60]),
    ];
    let page = [
        at(4, "Страница", UiRole::Document, [0, 100, 1000, 700]),
        at(5, "Кнопка страницы", UiRole::Button, [20, 200, 200, 240]),
        at(FIELD, "Поле страницы", UiRole::Edit, [20, 300, 200, 340]),
    ];
    let hands = Arc::new(FakeUiHands::new());
    for el in before.iter().cloned().chain(window) {
        hands.add(el, UiScript::Done);
    }
    for el in page {
        if looks == 0 {
            hands.add(el, UiScript::Done);
        } else {
            hands.add_late(looks, el, UiScript::Done);
        }
    }
    hands
        .set_state(&[1, BAR], says(address))
        .set_focused_runtime_id(&[1, FIELD])
        .set_focused_element("Поле страницы", UiRole::Edit);
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    Rig {
        ex,
        desk,
        hands,
        win,
    }
}

/// Все пути экрана к мозгу: первый запрос, `look`, следующий круг и запрос, пока хозяин говорит.
fn screens(r: &Rig) -> Vec<ScreenBuilt> {
    let mut all = vec![
        r.ex.build_screen_for("открой блокнот"),
        r.ex.look_for("", ""),
        r.ex.look_for("закладка", "закладка"),
        r.ex.round_screen("вкладка"),
    ];
    r.ex.read_ahead(false);
    all.push(r.ex.build_screen());
    all
}

/// Мозгу ушли одни счётчики, и ни один номер с этого экрана не нажать.
fn shut(r: &Rig, s: &ScreenBuilt) -> bool {
    s.full == s.redacted && s.elements == 0 && r.ex.resolve_screen_ref(1) == Err(StaleScreen)
}

#[test]
fn a_page_that_is_private_or_of_unknown_owner_gives_only_counts() {
    let mut open = Vec::new();
    for (title, address) in [
        ("Обзор - Google Chrome", "app.n26.com/overview"),
        ("Главная - Google Chrome", "app.revolut.com/home"),
        ("Umsätze - Google Chrome", "banking.ing.de/umsaetze"),
        ("Termine - Google Chrome", "www.doctolib.de/termine"),
        ("Главная - Google Chrome", "www.gosuslugi.ru/main"),
        ("Группа А - Google Chrome", "teams.microsoft.com/v2/"),
        ("Договор - Google Chrome", "docs.google.com/document/d/1"),
        ("Анна - Google Chrome", "web.whatsapp.com"),
        ("Мои покупки - Google Chrome", "shop.example.com/orders"),
        ("Рецепт борща - Google Chrome (Инкогнито)", OPEN.1),
        ("Новая вкладка - Google Chrome", ""),
        ("Новая вкладка - Google Chrome", "chrome://new-tab-page"),
        // В строке слова поиска: чья страница, неизвестно.
        (OPEN.0, "борщ со сметаной"),
        // Заголовок не прочитан.
        ("", OPEN.1),
    ] {
        let r = rig(title, address, &[]);
        for (path, s) in screens(&r).iter().enumerate() {
            if !shut(&r, s) {
                open.push(format!("{title} {address}, путь {path}: {}", s.full));
            }
        }
    }
    assert_eq!(open, Vec::<String>::new());
}

/// Запись на курс, внешний аккумулятор и новость о банке закрывались от просьбы хозяина по одному
/// слову заголовка. Вход выдаёт поле пароля, банк и общий вход выдаёт адрес.
#[test]
fn a_word_in_the_title_alone_does_not_close_a_page() {
    let password = [at(9, "Passwort", UiRole::Edit, [20, 360, 200, 400])];
    for (title, address, field, seen) in [
        (
            "Anmeldung zum Sprachkurs – VHS",
            "www.vhs.example/kurs",
            false,
            true,
        ),
        (
            "Свободный вход в музеи",
            "afisha.example/museum",
            false,
            true,
        ),
        (
            "Commerzbank: Aktie steigt",
            "news.example/boerse",
            false,
            true,
        ),
        (
            "Powerbank im Test",
            "www.powerbank-test.example/",
            false,
            true,
        ),
        ("Кошелек кожаный", "shop.example/product/1", false, true),
        ("Anmelden", "shop.example/start", true, false),
        ("Anmelden", "login.shop.example/", false, false),
        ("Commerzbank", "www.commerzbank.de/", false, false),
        ("Мой кошелёк: остаток", "shop.example/start", false, false),
    ] {
        let before: &[UiElement] = if field { &password } else { &[] };
        let r = rig(&format!("{title} - Google Chrome"), address, before);
        for wish in ["открой блокнот", "нажми кнопку на странице"]
        {
            let s = r.ex.build_screen_for(wish);
            let page = s.full.contains("Кнопка страницы");
            assert_eq!(page, seen, "{title}, {wish}: {}", s.full);
        }
    }
}

/// Chrome рассказывает о странице, только когда его спросили, и просыпается не сразу. Не
/// проснулся вовсе: просьба всё равно идёт дальше, без её кнопок.
#[test]
fn a_page_that_comes_late_is_waited_for() {
    let r = rig_awake_after(2, OPEN.0, OPEN.1, &[]);
    let s = r.ex.build_screen_for("открой блокнот");
    assert!(s.full.contains("Кнопка страницы"), "{}", s.full);

    let r = rig_awake_after(4, OPEN.0, OPEN.1, &[]);
    r.hands.set_open_text(
        r.win,
        OpenText {
            text: "Свёклу натереть.".into(),
            selected: false,
            cut: false,
        },
    );
    let read = r.ex.front_page("о чём эта статья", false);
    assert!(
        matches!(&read, Some(FrontPage::Read { screen: s, .. }) if s.full.contains("Свёклу")),
        "{read:?}"
    );

    let r = rig_awake_after(99, OPEN.0, OPEN.1, &[]);
    assert_eq!(r.ex.build_screen_for("открой блокнот").elements, 0);
}

/// Свой шаг открыл сайт: заголовок уже новый, а сама страница приходит позже. 24.12 мозг вместо неё
/// четыре раза из четырёх прочёл «страница закрыта». Личная страница ждать не заставляет.
#[test]
fn a_site_just_opened_is_waited_for_and_not_called_closed() {
    const BANK: (&str, &str) = ("Обзор - Google Chrome", "app.n26.com/overview");
    for (looks, page, stopped, says, waited) in [
        (20, OPEN, false, "Кнопка страницы", 1..5),
        (9999, OPEN, false, "страница сайта ещё грузится", 6..8),
        (9999, OPEN, true, "страница сайта ещё грузится", 0..2),
        (0, BANK, false, "страница закрыта", 0..1),
    ] {
        let mut r = rig_awake_after(looks, "Новая вкладка - Google Chrome", page.1, &[]);
        let stop = CancelToken::new();
        r.ex.stop_with(&stop);
        let open = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::OpenSite {
                site: Target::new(page.1),
            },
            origin: Origin::OWNER_VOICE,
        };
        r.ex.begin_round(true);
        assert!(r.ex.aim_before(&open.kind).is_ok());
        r.ex.aim_after(&open, &ActionOutcome::Unknown, None);
        r.ex.end_round(true);
        r.desk.set_title(r.win, page.0);
        if stopped {
            stop.cancel();
        }
        // Конец круга уже видел новую вкладку: что её открыл свой шаг, от этого не забывается.
        assert!(r.ex.still_ours());
        let s = r.ex.round_screen("переведи текст страницы");
        let took = r.ex.clock.now().as_secs();
        assert!(waited.contains(&took), "{took} с: {}", s.full);
        assert!(s.full.contains(says), "{looks}: {}", s.full);
        for text in [&s.full, &s.redacted] {
            assert_eq!(text.contains("закрыта"), page == BANK, "{looks}: {text}");
        }
        // Страницы может и не быть вовсе: второй раз мозг за ней не посылают.
        let again = r.ex.round_screen("переведи текст страницы").full;
        assert!(!again.contains("ещё грузится"), "{looks}: {again}");
    }
}

/// Не PDF ли это и о чём страница: на оба вопроса отвечает окно, прочитанное, пока хозяин говорил.
#[test]
fn a_page_question_takes_the_window_read_during_speech() {
    let r = rig(OPEN.0, OPEN.1, &[]);
    r.hands.set_open_text(
        r.win,
        OpenText {
            text: "Свёклу натереть.".into(),
            selected: false,
            cut: false,
        },
    );
    let wish = "о чём эта статья";
    r.ex.read_ahead(false);
    assert!(!r.ex.asks_front_pdf(wish, false));
    let read = r.ex.front_page(wish, false);
    assert!(matches!(read, Some(FrontPage::Read { .. })), "{read:?}");
    assert_eq!((r.hands.outside_calls(), r.hands.find_calls()), (1, 0));
}

/// PDF, открытый в браузере, читается с диска; «стоп» прерывает чтение, и мозгу не уходит ничего.
#[test]
fn a_pdf_in_the_browser_is_read_until_the_owner_says_stop() {
    let mut r = rig(
        "договор.pdf - Google Chrome",
        "file:///C:/d/договор.pdf",
        &[],
    );
    r.ex =
        r.ex.with_files(Arc::new(FakeFiles::with_names(&["договор.pdf"])));
    let wish = "о чём этот документ";
    let stop = CancelToken::new();
    r.ex.stop_with(&stop);
    let read = r.ex.front_page(wish, false);
    assert!(
        matches!(&read, Some(FrontPage::Read { screen: s, .. }) if s.full.contains("5 января")),
        "{read:?}"
    );
    stop.cancel();
    let read = r.ex.front_page(wish, false);
    assert!(matches!(read, Some(FrontPage::Refused(_))), "{read:?}");
    // Недосказанная фраза чтения не начинает, об обычной странице это не касается.
    assert!(r.ex.asks_front_pdf(wish, false));
    assert!(!rig(OPEN.0, OPEN.1, &[]).ex.asks_front_pdf(wish, false));
}

#[test]
fn an_ordinary_page_shows_its_own_names_and_nothing_around_it() {
    let lower = at(7, "Поле ниже края", UiRole::Edit, [20, 900, 200, 940]);
    let r = rig(OPEN.0, OPEN.1, &[lower]);
    for s in screens(&r) {
        let (before, page) = s.full.split_once(PAGE_MARK).unwrap_or((&s.full, ""));
        assert!(!before.contains("Рецепт"), "{}", s.full);
        assert!(page.starts_with("\nокно: «Рецепт борща"), "{}", s.full);
        assert!(page.contains("#1 кнопка «Кнопка страницы»"), "{}", s.full);
        assert!(page.contains("в фокусе: #2 поле «Поле страницы»"));
        for around in ["Соседняя", "Закладка", "Адресная", "ниже края", "example"]
        {
            assert!(!s.full.contains(around), "{around}: {}", s.full);
        }
        assert_eq!(r.ex.resolve_screen_ref(1).as_deref(), Ok("Кнопка страницы"));
    }
    // Курсор на закладке или в поле страницы, уехавшем при прокрутке: страница видна, они нет.
    for (id, name) in [(2, "Закладка хозяина"), (7, "Поле ниже края")] {
        r.hands
            .set_focused_runtime_id(&[1, id])
            .set_focused_element(name, UiRole::Button);
        let s = r.ex.build_screen();
        assert!(s.full.contains("Кнопка страницы"), "{name}: {}", s.full);
        assert!(!s.full.contains(name), "{}", s.full);
    }
    // Курсор в строке адреса: подсказки с адресами хозяина лежат поверх страницы.
    r.hands
        .set_state(&[1, 4], says("https://recepty.example.com/borsch"))
        .set_focused_runtime_id(&[1, BAR]);
    assert!(shut(&r, &r.ex.build_screen()));
}

/// Со страницы читается только видимое, но поле пароля закрывает её и за краем экрана.
#[test]
fn only_what_is_on_screen_is_read_and_a_password_below_it_still_shuts_the_page() {
    let r = rig(OPEN.0, OPEN.1, &[]);
    for s in screens(&r) {
        assert!(s.full.contains("Кнопка страницы"), "{}", s.full);
    }
    assert_eq!(r.hands.find_calls(), 0, "вся страница не читается");
    r.hands
        .add_below(at(7, "Пароль", UiRole::Edit, [20, 900, 200, 940]));
    for s in screens(&r) {
        assert!(shut(&r, &s), "{}", s.full);
    }
}

/// Боковая панель с закладками тоже документ и стоит в дереве раньше страницы.
#[test]
fn a_side_panel_is_not_taken_for_the_page() {
    let panel = [
        at(10, "Панель", UiRole::Document, [1000, 100, 1300, 700]),
        at(
            11,
            "Статья на потом",
            UiRole::Button,
            [1010, 150, 1290, 200],
        ),
        at(12, "Поиск", UiRole::ComboBox, [1010, 110, 1290, 140]),
    ];
    let r = rig(OPEN.0, OPEN.1, &panel);
    r.hands.set_state(&[1, 10], says("chrome://read-later.top"));
    // Свой адрес страница называет не всегда.
    for own in ["", "https://recepty.example.com/borsch"] {
        r.hands.set_state(&[1, 4], says(own));
        let s = r.ex.build_screen();
        assert!(s.full.contains("Кнопка страницы"), "{own}: {}", s.full);
        assert!(!s.full.contains("на потом"), "{own}: {}", s.full);
    }
    // Хозяин набирает в поле браузера сбоку: подсказки ложатся поверх страницы.
    r.hands.set_focused_runtime_id(&[1, 12]);
    assert!(shut(&r, &r.ex.build_screen()));
    r.hands.set_focused_runtime_id(&[1, FIELD]);
    // Самой страницы в снимке нет: о панели мозг не узнаёт.
    r.hands.set_state(&[1, 4], says("chrome://newtab"));
    let s = r.ex.build_screen();
    assert!(!s.full.contains("Кнопка") && !s.full.contains("на потом"));
    // Вместо панели вторая страница: о которой речь, неизвестно.
    r.hands.set_state(&[1, 10], says("https://app.n26.com/"));
    r.hands
        .set_state(&[1, 4], says("https://recepty.example.com/"));
    assert!(shut(&r, &r.ex.build_screen()));
}

/// Вкладка сменилась, пока экран собирался; число: столько раз хозяин при этом щёлкнул.
struct Switched(&'static FakeDesktop, WindowRef, u32);

impl crate::DrawHands for Switched {
    fn edits(&self, _: &AppId) -> bool {
        self.0.set_title(self.1, "Другая - Google Chrome");
        self.0.owner_touches(0, self.2);
        false
    }

    fn draw(
        &self,
        _: Option<&AppId>,
        _: bool,
        _: &str,
        _: &dyn Fn() -> bool,
    ) -> Result<crate::Drew, crate::HandsError> {
        Ok(crate::Drew::Stopped)
    }
}

/// Прочитанное под чужим заголовком не уходит никогда. Посреди дела та, что встала теперь, читается
/// заново: 24.12 мозг получал «имена скрыты» о сайте, который сам открыл, и терял на этом круг.
/// Вкладку, на которую щёлкнул хозяин, мозгу не показывают.
#[test]
fn a_page_changed_while_the_screen_was_built_is_not_told() {
    for clicked in [0, 1] {
        let mut r = rig(OPEN.0, OPEN.1, &[]);
        let switched = Switched(r.desk, r.win, clicked);
        r.ex = r.ex.with_draw(Arc::new(switched));
        let s = r.ex.build_screen();
        assert!(shut(&r, &s), "{}", s.full);
        r.desk.set_title(r.win, OPEN.0);
        let s = r.ex.round_screen("вкладка");
        assert_eq!(shut(&r, &s), clicked == 1, "{}", s.full);
        let new = s.full.contains("окно: «Другая") && s.full.contains("Кнопка страницы");
        assert_eq!(new, clicked == 0, "{}", s.full);
        assert!(!s.full.contains("Рецепт"), "{}", s.full);
    }
}

#[test]
fn the_text_of_a_closed_page_is_refused_aloud() {
    let r = rig("Обзор - Google Chrome", "app.n26.com/overview", &[]);
    r.hands.set_open_text(
        r.win,
        OpenText {
            text: "Остаток 100".into(),
            selected: true,
            cut: false,
        },
    );
    let s = r.ex.build_screen_for("переведи выделенное");
    assert!(s.full.contains("страница закрыта"), "{}", s.full);
    assert!(s.redacted.contains("страница закрыта"), "{}", s.redacted);
    assert!(!s.full.contains("Остаток") && !s.full.contains("Обзор"));
    assert_eq!(r.hands.open_calls(), 0);
}

/// Пузырь браузера и окно расширения лежат в рамке страницы и приходят вместе с её окном, но ей не
/// принадлежат (проверено на настоящем Chrome 23.12).
#[test]
fn what_lies_over_the_page_is_not_shown() {
    let over = [
        at(
            20,
            "Сохранить пароль ivan?",
            UiRole::Text,
            [600, 120, 900, 150],
        ),
        at(21, "Сохранить", UiRole::Button, [600, 160, 700, 190]),
        at(22, "Хранилище", UiRole::Document, [600, 200, 900, 500]),
        at(
            23,
            "ivan на сайте банка",
            UiRole::ListItem,
            [610, 210, 890, 240],
        ),
    ];
    let r = rig(OPEN.0, OPEN.1, &[]);
    for el in over {
        r.hands.add_over(el);
    }
    for s in screens(&r) {
        for own in ["ivan", "Сохранить", "Хранилище"] {
            assert!(!s.full.contains(own), "{own}: {}", s.full);
        }
    }
    assert!(r.ex.build_screen().full.contains("Кнопка страницы"));
    // Чьи это элементы, программа не сказала.
    r.hands.go_deaf();
    for s in screens(&r) {
        assert!(shut(&r, &s), "{}", s.full);
    }
}

/// Текст для вопроса о странице берётся из неё самой, а не из того, что в фокусе или раньше в дереве.
#[test]
fn the_text_is_asked_from_the_page_itself() {
    for wish in ["о чём эта статья", "переведи выделенное"] {
        let r = rig(OPEN.0, OPEN.1, &[]);
        r.hands.set_open_text(
            r.win,
            OpenText {
                text: "Сварить свёклу".into(),
                selected: true,
                cut: false,
            },
        );
        assert!(r.ex.front_page(wish, false).is_some() || r.ex.build_screen_for(wish).elements > 0);
        assert_eq!(r.hands.open_from().as_deref(), Some(&[1, 4][..]), "{wish}");
    }
}

/// Конец круга уже прочёл окно: `look` не читает его второй раз. Своё нажатие страницу меняет, и
/// после него она читается заново.
#[test]
fn a_look_takes_the_window_read_at_the_end_of_the_round() {
    for pressed in [false, true] {
        let r = rig(OPEN.0, OPEN.1, &[]);
        let _ = r.ex.build_screen_for("открой блокнот");
        if pressed {
            let press = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::Press {
                    app: None,
                    target: Target::new("Кнопка страницы"),
                },
                origin: Origin::OWNER_VOICE,
            };
            let done = r.ex.execute(&press, &CancelToken::new());
            assert!(done.is_success(), "{done:?}");
        }
        assert!(r.ex.page_goes_on());
        let reads = r.hands.outside_calls();
        assert!(r.ex.look_for("", "").full.contains("Кнопка страницы"));
        assert_eq!(r.hands.outside_calls() - reads, usize::from(pressed));
    }
}

/// Страницу этого экрана уже прочитали и проверили: ради выделенного окно второй раз не читается.
/// Лента соцсети читается заново: переписка открывается в ней без нового адреса.
#[test]
fn the_selection_is_taken_from_the_page_already_checked() {
    let feed = ("Лента - Google Chrome", "vk.com/feed");
    for ((title, address), reads) in [(OPEN, 1), (feed, 2)] {
        for selected in [true, false] {
            let r = rig(title, address, &[]);
            let text = "Сварить свёклу".into();
            let cut = false;
            r.hands.set_open_text(
                r.win,
                OpenText {
                    text,
                    selected,
                    cut,
                },
            );
            let s = r.ex.build_screen_for("переведи выделенное");
            assert_eq!(s.full.contains("Сварить свёклу"), selected, "{}", s.full);
            assert!(selected || s.full.contains("только отдельной просьбой"));
            assert_eq!(r.hands.outside_calls(), reads, "{address}");
        }
    }
}

/// Вкладка самого Альфреда: личная не видна, у обычной отрезан хвост адреса с ключами входа.
#[test]
fn the_own_tab_is_shown_without_private_sites_and_address_tails() {
    const STUDIED: &str = "сайт изучен: Записи, Медиа";
    for (title, url, site, seen) in [
        (
            "Рецепты",
            "https://recepty.example.com/list?token=SECRET#key",
            "",
            Some("вкладка браузера: «Рецепты» https://recepty.example.com/list\n"),
        ),
        ("Обзор", "https://app.n26.com/overview", "", None),
        ("Договор", "https://docs.google.com/document/d/1", "", None),
        ("Заказы", "https://shop.example.com/orders", "", None),
        // Админка, которой хозяин велел учиться, личная по адресу и всё равно видна.
        (
            "Записи",
            "https://shop.example.com/wp-admin/edit.php?post=7",
            STUDIED,
            Some("вкладка браузера: «Записи» https://shop.example.com/wp-admin/edit.php\n"),
        ),
        ("Обзор", "https://app.n26.com/overview", STUDIED, None),
    ] {
        // Впереди блокнот и закрытая страница: своя вкладка видна в обоих случаях.
        for front in ["notepad", "chrome"] {
            let r = rig("Обзор - Google Chrome", "app.n26.com/overview", &[]);
            if front == "notepad" {
                let win = r.desk.add_window(app(front));
                r.desk.set_title(win, "Без имени — Блокнот");
                r.desk.set_foreground(win);
            }
            let web = FakeWeb::new().with_tab(title, url).with_labels("Подпись");
            let ex = r.ex.with_web(Arc::new(web.with_site(site)));
            let s = ex.build_screen();
            let mark = format!("{PAGE_MARK}\n{}", seen.unwrap_or_default());
            assert_eq!(s.full.contains(&mark), seen.is_some(), "{}", s.full);
            for name in [PAGE_MARK, "Подпись", title] {
                assert_eq!(s.full.contains(name), seen.is_some(), "{url}: {}", s.full);
            }
            assert!(!s.full.contains("SECRET") && !s.full.contains("post=7"));
            assert!(!s.redacted.contains("Подпись"), "{}", s.redacted);
        }
    }
}

/// Документ, чат с ИИ, настройки, лента и переписка видны, когда хозяин просит о самой странице. Слова мозга
/// в `look` их не открывают, банк, вход и ключи закрыты и по просьбе.
#[test]
fn a_page_of_the_owners_work_opens_only_for_the_owners_words() {
    let sees = |r: &Rig, wish: &str| r.ex.build_screen_for(wish).full.contains("Кнопка страницы");
    for address in [
        "docs.google.com/document/d/1",
        "chatgpt.com/c/1",
        "github.com/settings/appearance",
        "vk.com/feed",
        "x.com/home",
        "mail.google.com/mail/u/0",
        "vk.com/im?sel=1",
        "shop.example.com/settings/profile",
    ] {
        let mut r = rig("Сочинение - Google Chrome", address, &[]);
        for wish in ["допиши абзац", "нажми кнопку на этой странице"]
        {
            assert!(sees(&r, wish), "{address}: {wish}");
        }
        for wish in ["какая завтра погода", "напиши Анне, что это не так"]
        {
            assert!(!sees(&r, wish), "{address}: {wish}");
        }
        let look = |r: &Rig| {
            r.ex.look_for("эта страница", "эта страница")
                .full
                .contains("Кнопка")
        };
        r.ex.set_told(Some("какая завтра погода"), true);
        assert!(!look(&r), "{address}");
        r.ex.set_told(Some("поправь этот документ"), true);
        assert!(look(&r), "{address}");
    }
    for address in [
        "app.n26.com/overview",
        "accounts.google.com/v3",
        "github.com/settings/tokens",
        "github.com/settings/auth/recovery-codes",
        "app.trading212.com/dashboard",
    ] {
        let r = rig("Сочинение - Google Chrome", address, &[]);
        assert!(!sees(&r, "что тут написано на этой странице"), "{address}");
    }
}

/// Пока хозяин говорил, в соцсети открылась переписка: её коды прячутся, хотя окно прочитано раньше.
#[test]
fn a_chat_opened_during_speech_is_seen_as_a_chat() {
    let r = rig("Новости - Google Chrome", "vk.com/feed", &[]);
    r.ex.read_ahead(false);
    r.ex.asks_front_pdf("о чём эта страница", false);
    r.hands.add(
        at(9, "Сообщение", UiRole::Edit, [20, 600, 900, 640]),
        UiScript::Done,
    );
    r.hands.set_open_text(
        r.win,
        OpenText {
            text: "Анна: код подтверждения 482913, никому не говори".into(),
            selected: false,
            cut: false,
        },
    );
    let read = r.ex.front_page("о чём эта страница", false);
    assert!(!format!("{read:?}").contains("482913"), "{read:?}");
}

/// Окно прочли, пока страниц в нём было две, а спросили, когда осталась одна: поля её тогда не
/// читались, и поле пароля на ней всё равно закрывает её.
#[test]
fn a_page_left_alone_after_the_window_was_read_still_shuts_by_its_password() {
    let wish = "о чём эта страница";
    for password in [false, true] {
        let side = at(20, "Рядом", UiRole::Document, [1000, 100, 1400, 700]);
        let r = rig(OPEN.0, OPEN.1, &[side]);
        r.hands
            .set_state(&[1, 20], says("https://other.example.com/"));
        if password {
            r.hands.add(
                at(7, "Пароль", UiRole::Edit, [20, 400, 200, 440]),
                UiScript::Done,
            );
        }
        let text = OpenText {
            text: "Сварить свёклу".into(),
            selected: false,
            cut: false,
        };
        r.hands.set_open_text(r.win, text);
        r.ex.read_ahead(false);
        std::thread::sleep(std::time::Duration::from_millis(50));
        r.hands.set_state(&[1, 20], says("chrome://read-later/"));
        let read = r.ex.front_page(wish, false);
        assert_eq!(
            matches!(read, Some(FrontPage::Read { .. })),
            !password,
            "{read:?}"
        );
    }
}
