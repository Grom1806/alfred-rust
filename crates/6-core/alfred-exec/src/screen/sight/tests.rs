//! Что из окна становится картинкой: папка, консоль и страница видны, банк и пароли нет.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, Patterns, TextLine, UiElement, UiRect, UiRole,
    UiScript, WindowEyes, WindowFrame,
};
use alfred_domain::{
    ActionId, ActionKind, ActionRequest, AppId, Guard, Held, MouseAct, MouseDo, Origin, Safety,
    SheetPoint, Stand, Target, TurnId, WindowRef,
};

use super::OnShot;
use crate::full::{Alarm, Sign};
use crate::{CancelToken, ExecConfig, Executor, ManualClock, MemoryIntentLog};

type Place = [i32; 4];
type Given = (WindowFrame, Vec<(u16, UiRect)>);
/// Что делает хозяин: `true`, пока окно снимают, `false` сразу после этого.
type Meanwhile = Box<dyn Fn(bool) + Send>;

const WINDOW: Place = [0, 0, 1000, 700];
const PAGE: Place = [0, 100, 1000, 700];
/// Страница, которую можно показать.
const OPEN: (&str, &str) = ("Рецепт борща - Google Chrome", "recepty.example.com/borsch");

const fn rect([left, top, right, bottom]: Place) -> UiRect {
    UiRect {
        left,
        top,
        right,
        bottom,
    }
}

/// Глаза, которые помнят, что ушло картинкой.
#[derive(Default)]
struct Glass {
    /// Слова, которые читаются на кадре.
    written: Vec<(&'static str, Place)>,
    given: Mutex<Option<Given>>,
    /// Сколько раз окно снято и сколько раз собрана картинка.
    taken: AtomicUsize,
    packed: AtomicUsize,
    meanwhile: Mutex<Option<Meanwhile>>,
}

impl Glass {
    fn owner_acts(&self, taking: bool) {
        let meanwhile = self.meanwhile.lock();
        if let Some(act) = &*meanwhile.unwrap_or_else(PoisonError::into_inner) {
            act(taking);
        }
    }
}

impl WindowEyes for Glass {
    fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
        self.owner_acts(true);
        self.taken.fetch_add(1, Ordering::Relaxed);
        Some(WindowFrame {
            rect: rect(WINDOW),
            width: 1000,
            bgrx: vec![255; 1000 * 700 * 4],
        })
    }

    fn numbered(&self, frame: &WindowFrame, tags: &[(u16, UiRect)]) -> Option<Vec<u8>> {
        self.packed.fetch_add(1, Ordering::Relaxed);
        let given = Some((frame.clone(), tags.to_vec()));
        *self.given.lock().unwrap_or_else(PoisonError::into_inner) = given;
        self.owner_acts(false);
        Some(vec![1])
    }

    fn words(&self, frame: &WindowFrame, _: UiRect) -> Vec<TextLine> {
        let all = self.written.iter().map(|(text, place)| TextLine {
            text: (*text).into(),
            rect: rect(*place),
        });
        all.filter(|w| frame.rect.top <= w.rect.top).collect()
    }
}

struct Rig {
    ex: Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>,
    window: (&'static FakeDesktop, WindowRef),
    hands: Arc<FakeUiHands>,
    eyes: Arc<Glass>,
}

fn el(id: i32, name: &str, role: UiRole, place: Place) -> UiElement {
    let mut el = UiElement::new([1, id].into(), name, role, true);
    el.rect = Some(rect(place));
    if role.is_control() {
        el.patterns = Patterns::INVOKE;
    }
    el
}

/// Окно программы `app` из файла `exe` впереди.
fn rig(app: &str, exe: &str, title: &str, all: &[UiElement], eyes: Glass) -> Rig {
    // Стол живёт до конца теста; утечка в тесте безвредна.
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let win = desk.add_window(AppId::new(app).unwrap_or_else(|| unreachable!()));
    desk.set_exe(win, exe).set_foreground(win);
    desk.set_title(win, title);
    let hands = Arc::new(FakeUiHands::new());
    for el in all {
        hands.add(el.clone(), UiScript::Done);
    }
    let eyes = Arc::new(eyes);
    let clock = ManualClock::new();
    let ex = Executor::new(desk, clock, MemoryIntentLog::new(), ExecConfig::default())
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_eyes(Arc::<Glass>::clone(&eyes))
        .with_numbers(true);
    let window = (desk, win);
    Rig {
        ex,
        window,
        hands,
        eyes,
    }
}

/// Chrome с соседней вкладкой, строкой адреса и страницей, на которой стоит `inside`.
fn page((title, address): (&str, &str), inside: &[UiElement], eyes: Glass) -> Rig {
    let mut all = vec![
        el(1, "Соседняя вкладка", UiRole::Tab, [0, 0, 200, 30]),
        el(3, "Адресная строка", UiRole::Edit, [200, 30, 900, 60]),
        el(4, "Страница", UiRole::Document, PAGE),
    ];
    all.extend_from_slice(inside);
    let r = rig("chrome", "chrome.exe", title, &all, eyes);
    let bar = ElementState {
        enabled: true,
        value: Some(address.into()),
        ..ElementState::default()
    };
    r.hands
        .set_state(&[1, 3], bar)
        .set_focused_runtime_id(&[1, 4]);
    r
}

fn link(id: i32, name: &str, top: i32) -> UiElement {
    el(id, name, UiRole::Hyperlink, [20, top, 200, top + 30])
}

/// Таблица, в которой хозяин разрешил всё.
fn all_open() -> Safety {
    let guards = [Guard::Bank, Guard::Secrets, Guard::Chats, Guard::Pay];
    guards
        .into_iter()
        .fold(Safety::STANDARD, |table, g| table.with(g, Stand::Own))
}

impl Rig {
    fn run(&self, kind: ActionKind) -> bool {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        self.ex.execute(&req, &CancelToken::new()).is_success()
    }

    /// Мозг просит снимок. `None`: картинки ему не дали, иначе текст рядом с ней.
    fn look(&self) -> Option<String> {
        self.run(ActionKind::LookImage);
        let mut built = self.ex.look_for("", "");
        self.ex.show_shot(&mut built);
        built.image.is_some().then_some(built.full)
    }

    fn given(&self) -> Given {
        let given = self.eyes.given.lock();
        let given = given.unwrap_or_else(PoisonError::into_inner).clone();
        given.unwrap_or_else(|| unreachable!("картинки не было"))
    }

    /// Закрашено ли на картинке это место.
    fn covered(&self, place: Place) -> bool {
        let part = self.given().0.cut(rect(place));
        let part = part.unwrap_or_else(|| unreachable!("места на картинке нет"));
        part.bgrx.iter().all(|b| *b != 255)
    }
}

fn mouse(act: MouseDo, x: u16, y: u16) -> ActionKind {
    let held = Held::default();
    let path = [SheetPoint { x, y }].into();
    let what = Target::new("место");
    let act = MouseAct {
        act,
        held,
        path,
        mark: None,
        what,
    };
    ActionKind::Mouse { act: Box::new(act) }
}

#[test]
fn folders_and_consoles_are_shown_and_banks_passwords_and_strangers_are_not() {
    let terminal = r"C:\Program Files\WindowsApps\WindowsTerminal.exe";
    for (app, exe, title, seen) in [
        ("notepad", "notepad.exe", "Без имени — Блокнот", true),
        ("explorer", r"C:\Windows\explorer.exe", "Фото", true),
        ("windowsterminal", terminal, "PowerShell", true),
        ("explorer", "explorer.exe", "Пароли", false),
        ("explorer", "explorer.exe", "Sparkasse", false),
        ("keepass", "KeePass.exe", "База", false),
        ("sparkasse", "sparkasse.exe", "Обзор", false),
        ("telegram", "Telegram.exe", "Анна", false),
        // Чужой компьютер и программы, в которых бывает и банк, и переписка.
        ("mstsc", "mstsc.exe", "Сервер", false),
        ("cent", "cent.exe", "Новости", false),
        ("webcord", "WebCord.exe", "# общий", false),
        ("explorer", "iexplore.exe", "Фото", false),
        // Биржа, а не консоль.
        ("terminal64", "terminal64.exe", "Счёт", false),
        ("terminal", "terminal64.exe", "Счёт", false),
    ] {
        for safety in [Safety::STANDARD, all_open()] {
            let written = vec![("Имя", [20, 20, 60, 40])];
            let eyes = Glass {
                written,
                ..Glass::default()
            };
            let mut r = rig(app, exe, title, &[], eyes);
            r.ex.set_safety(safety);
            assert_eq!(r.look().is_some(), seen, "{app} {exe} {title}");
            assert_eq!(r.ex.may_picture(), seen, "{app} {exe} {title}");
        }
    }
}

/// «Посмотри, что тут» и таблица, где разрешено всё, открывают слова окна, а картинку нет.
#[test]
fn neither_his_words_nor_the_table_give_a_picture_of_a_bank_or_a_vault() {
    for (app, exe, title) in [
        ("explorer", "explorer.exe", "Пароли"),
        ("explorer", "explorer.exe", "Sparkasse"),
        ("keepass", "KeePass.exe", "База"),
        ("sparkasse", "sparkasse.exe", "Обзор"),
        ("telegram", "Telegram.exe", "Sparkasse"),
        ("telegram", "KeePass.exe", "Анна"),
        ("mstsc", "mstsc.exe", "Сервер"),
    ] {
        let eyes = Glass {
            written: vec![("Имя", [20, 20, 60, 40])],
            ..Glass::default()
        };
        let mut r = rig(app, exe, title, &[], eyes);
        r.ex.set_safety(all_open());
        r.ex.new_screen_begins("посмотри, что тут");
        r.ex.set_told(Some("посмотри, что тут"), false);
        assert_eq!(r.look(), None, "{app} {title}");
    }
}

#[test]
fn letters_are_shown_when_he_asks_and_codes_in_them_are_covered() {
    let code = [100, 20, 160, 40];
    let hello = [20, 60, 80, 80];
    let written = || {
        vec![
            ("Ваш", [20, 20, 50, 40]),
            ("код:", [55, 20, 95, 40]),
            ("48213", code),
            ("Привет", hello),
        ]
    };
    for (told, written, seen) in [
        (Some("прочитай, что пишет Анна"), written(), true),
        (Some("какая завтра погода"), written(), false),
        // Прочитать картинку нечем: есть ли на ней код, неизвестно.
        (Some("прочитай, что пишет Анна"), Vec::new(), false),
    ] {
        let eyes = Glass {
            written,
            ..Glass::default()
        };
        let mut r = rig("telegram", "Telegram.exe", "Анна", &[], eyes);
        r.ex.set_told(told, false);
        assert_eq!(r.look().is_some(), seen, "{told:?}");
        if seen {
            assert!(r.covered(code) && !r.covered(hello));
            // И без номеров мозг получает закрашенный кадр.
            r.ex = r.ex.with_numbers(false);
            assert!(r.look().is_some() && r.covered(code));
            // Дальше кнопка в этом окне ждёт слова хозяина.
            assert!(r.ex.letters_seen());
        }
    }
}

#[test]
fn a_page_goes_alone_and_is_pressed_by_name() {
    let r = page(OPEN, &[link(5, "Рецепты", 200)], Glass::default());
    let told = r.look().unwrap_or_else(|| unreachable!("страница закрыта"));
    assert!(told.contains("снимок страницы приложен"), "{told}");
    let (frame, tags) = r.given();
    assert_eq!(frame.rect, rect(PAGE));
    let link = rect([20, 200, 200, 230]);
    assert_eq!(tags.iter().map(|t| t.1).collect::<Vec<_>>(), [link]);
    let n = tags[0].0;
    let by_name = OnShot::Press(Target::new("Рецепты"));
    assert_eq!(r.ex.on_shot(&ActionKind::ClickNumber { n }), by_name);
    // Точка в тысячных страницы, а не окна: середина ссылки.
    let point = ActionKind::ClickPoint { x: 110, y: 192 };
    assert_eq!(r.ex.on_shot(&point), by_name);
    for bare in [
        ActionKind::ClickPoint { x: 900, y: 900 },
        ActionKind::ClickNumber { n: n + 7 },
        mouse(MouseDo::Double, 110, 192),
        mouse(MouseDo::Drag, 110, 192),
        mouse(MouseDo::Wheel(-3), 110, 192),
    ] {
        assert_eq!(r.ex.on_shot(&bare), OnShot::Nameless, "{bare:?}");
        assert!(!r.run(bare));
    }
    assert!(r.hands.invoked().is_empty() && r.hands.dragged().is_empty());
}

/// «Подробнее» стоит у каждой новости: нажимается та, на номер которой указал мозг.
#[test]
fn among_equal_names_the_one_he_pointed_at_is_pressed() {
    let news = [link(5, "Подробнее", 200), link(6, "Подробнее", 400)];
    let r = page(OPEN, &news, Glass::default());
    assert!(r.look().is_some());
    let tags = r.given().1;
    let below = tags.iter().find(|t| t.1.top == 400);
    let n = below.unwrap_or_else(|| unreachable!("без номера")).0;
    let OnShot::Press(target) = r.ex.on_shot(&ActionKind::ClickNumber { n }) else {
        unreachable!("у ссылки есть имя")
    };
    assert!(r.run(ActionKind::Press { app: None, target }));
    assert_eq!(r.hands.invoked(), [Box::from([1, 6])]);
}

#[test]
fn a_bank_a_login_a_payment_and_a_private_window_are_never_a_picture() {
    let password = [el(6, "Пароль", UiRole::Edit, [20, 300, 200, 340])];
    let quiz = "moodle.example.com/mod/quiz/attempt.php?attempt=7";
    for (at, inside) in [
        (("Обзор - Google Chrome", "app.n26.com/overview"), &[][..]),
        ((OPEN.0, "shop.example.com/checkout/payment"), &[]),
        (OPEN, &password),
        (("Рецепт борща - Google Chrome (Инкогнито)", OPEN.1), &[]),
        (("Тест - Google Chrome", quiz), &[]),
        (("Главная - Google Chrome", "vault.bitwarden.com"), &[]),
    ] {
        for safety in [Safety::STANDARD, all_open()] {
            let mut r = page(at, inside, Glass::default());
            r.ex.set_safety(safety);
            r.ex.set_told(Some("посмотри, что на этой странице"), false);
            assert_eq!(r.look(), None, "{at:?}");
        }
    }
    // Та же страница, но курсор уже стоит в поле пароля, которого в дереве нет.
    let r = page(OPEN, &[], Glass::default());
    r.hands.set_focused_password(true);
    assert_eq!(r.look(), None);
}

/// Пока окно снимали, хозяин на миг открыл другую вкладку или встал в поле пароля: что на кадре,
/// никто не проверял.
#[test]
fn a_page_changed_while_it_was_taken_is_not_shown() {
    let tab = page(OPEN, &[link(5, "Рецепты", 200)], Glass::default());
    let field = page(OPEN, &[link(5, "Рецепты", 200)], Glass::default());
    let ((desk, window), hands) = (tab.window, Arc::clone(&field.hands));
    let other: Meanwhile = Box::new(move |taking| {
        let mail = "Входящие - Google Chrome";
        desk.set_title(window, if taking { mail } else { OPEN.0 });
    });
    let types: Meanwhile = Box::new(move |taking| {
        hands.set_focused_password(taking);
    });
    for (r, act) in [(tab, other), (field, types)] {
        *r.eyes
            .meanwhile
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(act);
        assert_eq!(r.look(), None);
    }
}

/// Съёмка и сборка картинки это сотня миллисекунд ожидания хозяина: по одной на каждый снимок.
#[test]
fn a_window_is_taken_and_packed_once() {
    let eyes = || Glass {
        written: vec![("Имя", [20, 20, 60, 40])],
        ..Glass::default()
    };
    let item = [el(5, "Отпуск", UiRole::ListItem, [20, 200, 200, 230])];
    let sheet = "Без имени — Блокнот";
    for numbers in [true, false] {
        let windows: [&dyn Fn() -> Rig; 4] = [
            &|| page(OPEN, &[link(5, "Рецепты", 200)], eyes()),
            &|| rig("explorer", "explorer.exe", "Фото", &item, eyes()),
            &|| rig("notepad", "notepad.exe", sheet, &item, eyes()),
            &|| rig("notepad", "notepad.exe", sheet, &[], eyes()),
        ];
        for made in windows {
            let mut r = made();
            r.ex = r.ex.with_numbers(numbers);
            let count = |n: &AtomicUsize| n.load(Ordering::Relaxed);
            // Слова холста читаются отдельно и рядом: в счёт идёт только сама картинка.
            let mut built = r.ex.look_for("", "");
            let before = count(&r.eyes.taken);
            assert!(r.run(ActionKind::LookImage));
            r.ex.show_shot(&mut built);
            assert!(built.image.is_some());
            assert_eq!(count(&r.eyes.taken) - before, 1);
            assert_eq!(count(&r.eyes.packed), 1);
        }
    }
}

/// «Открыть файл» поверх страницы показывает папки хозяина, и снимок окна берёт его вместе с ней.
#[test]
fn a_file_dialog_over_the_page_closes_the_picture() {
    let dialog = "#32770";
    let waits = page(OPEN, &[], Glass::default());
    waits.window.0.set_class(waits.window.1, dialog);
    let mut file = el(9, "Договор.pdf", UiRole::ListItem, [300, 300, 500, 330]);
    file.over = true;
    let lies = page(OPEN, &[file], Glass::default());
    let comes = page(OPEN, &[], Glass::default());
    let (desk, window) = comes.window;
    let opens: Meanwhile = Box::new(move |taking| {
        desk.set_class(window, if taking { dialog } else { "Chrome_WidgetWin_1" });
    });
    *comes
        .eyes
        .meanwhile
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(opens);
    for r in [waits, lies, comes] {
        assert!(!r.run(ActionKind::LookImage));
    }
}

/// Красное окно полного доступа, пока хозяин на него не ответил.
#[derive(Default)]
struct Red(Mutex<Option<Sender<bool>>>);

impl Alarm for Red {
    fn warn(&self, _: &str, _: Duration, _: Duration) -> Option<Box<dyn Sign>> {
        None
    }

    fn full_access(&self, _: bool) {}

    fn ask_full(&self, _: &str, _: &str, _: &str, _: &str) -> Receiver<bool> {
        let (answer, asked) = channel();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        asked
    }
}

/// Полный доступ решает хозяин: пока он решает, мозгу не показывают ничего.
#[test]
fn while_the_red_window_waits_there_are_no_pictures() {
    let eyes = || Glass {
        written: vec![("Имя", [20, 20, 60, 40])],
        ..Glass::default()
    };
    for mut r in [
        page(OPEN, &[], eyes()),
        rig("explorer", "explorer.exe", "Фото", &[], eyes()),
        rig("notepad", "notepad.exe", "Без имени — Блокнот", &[], eyes()),
    ] {
        r.ex = r.ex.with_alarm(Arc::new(Red::default()));
        assert!(r.look().is_some() && r.ex.may_picture());
        assert!(r.run(ActionKind::LookImage));
        r.ex.ask_full();
        assert!(!r.ex.may_picture() && r.ex.take_shot_jpeg().is_none());
        // И не снимают вовсе.
        assert!(!r.run(ActionKind::LookImage));
    }
}

/// Снимок уже снят, а окно стало закрытым раньше, чем его отдали.
#[test]
fn a_picture_taken_before_the_window_was_closed_stays_here() {
    let explorer = Glass {
        written: vec![("Имя", [20, 20, 60, 40])],
        ..Glass::default()
    };
    for (r, title) in [
        (
            page(OPEN, &[], Glass::default()),
            "Входящие - Google Chrome",
        ),
        (
            rig("explorer", "explorer.exe", "Фото", &[], explorer),
            "Пароли",
        ),
    ] {
        assert!(r.run(ActionKind::LookImage));
        let (desk, window) = r.window;
        desk.set_title(window, title);
        assert!(r.ex.take_shot_jpeg().is_none(), "{title}");
    }
}

#[test]
fn a_password_written_on_the_page_is_covered() {
    let place = [20, 200, 300, 230];
    let secret = || el(5, "Пароль: qwerty12", UiRole::Text, place);
    let r = page(OPEN, &[secret(), link(6, "Рецепты", 300)], Glass::default());
    assert!(r.look().is_some());
    assert!(r.covered(place) && !r.covered([20, 300, 200, 330]));
    // Надпись во всю страницу закрывается только вместе с ней.
    let mut whole = secret();
    whole.rect = Some(rect([0, 100, 1000, 690]));
    assert_eq!(page(OPEN, &[whole], Glass::default()).look(), None);
    // Таблица рисует себя сама: о пароле на ней говорит только картинка. Ниже он стоит без подписи.
    let (drawn, again) = ([320, 200, 420, 230], [320, 400, 420, 430]);
    let eyes = Glass {
        written: vec![
            ("Пароль:", [200, 200, 300, 230]),
            ("qwerty12", drawn),
            ("Почта", [20, 300, 200, 330]),
            ("qwerty12", again),
        ],
        ..Glass::default()
    };
    let r = page(OPEN, &[], eyes);
    assert!(r.look().is_some());
    assert!(r.covered(drawn) && r.covered(again) && !r.covered([20, 300, 200, 330]));
}

/// Имя закрытого не уходит и в списке того, что подписано на картинке номерами.
#[test]
fn what_is_covered_is_not_named_beside_the_picture() {
    // Ссылок больше, чем помещается в текст экрана: последнюю называет только список у картинки.
    let place = |n: i32| {
        [
            n % 8 * 120,
            120 + n / 8 * 60,
            n % 8 * 120 + 100,
            160 + n / 8 * 60,
        ]
    };
    let mut all: Vec<UiElement> = (0..60)
        .map(|n| {
            el(
                10 + n,
                &format!("Рецепт номер {n}"),
                UiRole::Hyperlink,
                place(n),
            )
        })
        .collect();
    all.push(el(99, "Пароль: qwerty12", UiRole::Hyperlink, place(60)));
    let told = page(OPEN, &all, Glass::default()).look();
    let told = told.unwrap_or_else(|| unreachable!("страница закрыта"));
    assert!(
        told.contains("«Пароль: •••") && !told.contains("qwerty12"),
        "{told}"
    );
}

/// Закрывается то из одинаковых слов, на месте которого стоят точки.
#[test]
fn the_word_that_was_hidden_is_the_one_covered() {
    for (was, now, closed) in [
        ("CVC 123 этаж 123", "CVC ••• этаж 123", &[1][..]),
        ("Этаж 123\nCVC 123", "Этаж 123\nCVC •••", &[3]),
        ("Пароль: 77 77 77", "Пароль: ••• 77 77", &[1]),
        // Ячейка из двух слов закрыта одними точками, своя почта подписью.
        ("Пароль | синий лес | ok", "Пароль | ••• | ok", &[2, 3]),
        ("Почта anna@a.de тут", "Почта [моя почта] тут", &[1]),
        // Закрытое в кавычках заняло две строки.
        (
            "{\"pwd\":\"a\nb\"} конец",
            "{\"pwd\":\"•••\"} конец",
            &[0, 1],
        ),
        ("Код 5 из 7", "Код 5 из 7", &[]),
    ] {
        assert_eq!(super::closed_words(was, now), closed, "{was}");
    }
    let long = "слово ".repeat(2000);
    let all = super::closed_words(&long, &format!("{long}•••"));
    assert_eq!(all.len(), 2000);
}

/// В папке правая кнопка и протяжка переносят и удаляют, а в консоли вставляют и запускают.
#[test]
fn in_a_folder_the_mouse_only_points() {
    let eyes = Glass {
        written: vec![("Отпуск", [20, 200, 80, 230])],
        ..Glass::default()
    };
    let item = el(5, "Отпуск", UiRole::ListItem, [20, 200, 200, 230]);
    let r = rig("explorer", "explorer.exe", "Фото", &[item], eyes);
    let told = r.look().unwrap_or_else(|| unreachable!("папка закрыта"));
    assert!(told.contains("серым закрашены"), "{told}");
    let by_name = OnShot::Press(Target::new("Отпуск"));
    for (kind, want) in [
        (mouse(MouseDo::Click, 110, 307), by_name),
        (mouse(MouseDo::Double, 110, 307), OnShot::NotHere),
        (mouse(MouseDo::Right, 110, 307), OnShot::NotHere),
        (mouse(MouseDo::Drag, 110, 307), OnShot::NotHere),
        (mouse(MouseDo::Hover, 110, 307), OnShot::AsIs),
        (mouse(MouseDo::Wheel(3), 110, 307), OnShot::AsIs),
        (ActionKind::ClickPoint { x: 900, y: 900 }, OnShot::AsIs),
    ] {
        assert_eq!(r.ex.on_shot(&kind), want, "{kind:?}");
    }
}

/// Пузырь «Сохранить пароль?» лежит поверх страницы, а нарисован самим браузером.
#[test]
fn what_the_browser_lays_over_the_page_is_covered() {
    let bubble = [600, 110, 900, 200];
    let mut all = vec![el(9, "anna@example.com", UiRole::Text, bubble)];
    all.push(link(5, "Рецепты", 300));
    let r = page(OPEN, &all, Glass::default());
    r.hands.set_over(&[1, 9]);
    assert!(r.look().is_some());
    assert!(r.covered(bubble) && !r.covered([20, 300, 200, 330]));
}

/// На странице с текстом пароль стоит в поле: имя поля о нём молчит, а картинка его показала бы.
#[test]
fn a_secret_written_in_a_field_of_a_page_is_covered() {
    let (label, secret, plain) = (
        [20, 200, 300, 230],
        [320, 200, 620, 230],
        [320, 240, 620, 270],
    );
    let text = "Настройки доступа для программ и сайтов. ".repeat(8);
    let all = [
        el(5, "Пароль Wi-Fi:", UiRole::Text, label),
        el(6, "", UiRole::Edit, secret),
        el(7, "Город", UiRole::Edit, plain),
        el(8, &text, UiRole::Text, [20, 300, 900, 400]),
    ];
    // Что в поле, программа говорит не всегда: тогда читается сама картинка.
    for told in [true, false] {
        let on_picture = vec![
            ("Пароль Wi-Fi:", label),
            ("sommer2024", secret),
            ("Бремен", plain),
        ];
        let eyes = Glass {
            written: if told { Vec::new() } else { on_picture },
            ..Glass::default()
        };
        let r = page(OPEN, &all, eyes);
        for (id, value) in [(6, "sommer2024"), (7, "Бремен")] {
            let state = ElementState {
                enabled: true,
                value: told.then(|| value.into()),
                ..ElementState::default()
            };
            r.hands.set_state(&[1, id], state);
        }
        assert!(r.look().is_some());
        assert!(r.covered(secret), "{told}");
        assert!(!told || !r.covered(plain));
    }
}
