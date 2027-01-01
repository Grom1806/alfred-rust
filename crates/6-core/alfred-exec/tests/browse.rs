//! «Листай», «назад», «найди на странице» без дела на сайте: страница в браузере хозяина.

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{
    Desktop, ElementState, FakeDesktop, FakeUiHands, OpenText, UiElement, UiRect, UiRole, UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, Target, TurnId,
    WebScroll,
};
use alfred_exec::{
    CancelToken, Clock, ExecConfig, Executor, FakeWeb, ManualClock, MemoryIntentLog,
};

type Ex = Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>;

struct Rig {
    ex: Ex,
    desk: &'static FakeDesktop,
    hands: Arc<FakeUiHands>,
    web: Arc<FakeWeb>,
}

fn el(id: i32, name: &str, role: UiRole) -> UiElement {
    let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
    e.rect = Some(UiRect {
        left: 0,
        top: 100,
        right: 900,
        bottom: 800,
    });
    e
}

fn rig(exe: &str) -> Rig {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("front").unwrap_or_else(|| unreachable!()));
    desk.set_exe(window, exe);
    desk.set_title(window, "Рецепты");
    desk.set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_keys();
    hands.add(el(1, "Рецепты", UiRole::Document), UiScript::Done);
    hands.set_state(
        &[1],
        ElementState {
            value: Some("https://example.com/".into()),
            ..ElementState::default()
        },
    );
    let web = Arc::new(FakeWeb::new());
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_web(Arc::<FakeWeb>::clone(&web));
    Rig {
        ex,
        desk,
        hands,
        web,
    }
}

impl Rig {
    fn run(&self, kind: ActionKind) -> ActionOutcome {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::OWNER_VOICE,
        };
        self.ex.execute(&req, &CancelToken::new())
    }
}

const DOWN: ActionKind = ActionKind::WebScroll {
    dir: WebScroll::Down,
};

#[test]
fn the_page_of_the_owner_moves_and_not_the_one_of_alfred() {
    let r = rig("chrome.exe");
    // Ничего не сдвинулось: «пролистал» не говорится.
    assert!(!matches!(r.run(DOWN), ActionOutcome::Done { .. }));
    let r = rig("chrome.exe");
    r.hands
        .add_late(3, el(2, "Дальше", UiRole::Text), UiScript::Done);
    assert!(matches!(r.run(DOWN), ActionOutcome::Done { .. }));
    // Страница осталась прежней: назад не вернулись.
    assert!(matches!(
        r.run(ActionKind::WebBack),
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    assert_eq!(r.hands.sent_keys().last().map(|k| &**k), Some("alt+left"));
    // Впереди таблица: листается она.
    let table = rig("excel.exe");
    table
        .hands
        .add_late(1, el(2, "Строка 40", UiRole::Text), UiScript::Done);
    assert!(matches!(table.run(DOWN), ActionOutcome::Done { .. }));
    assert_eq!(table.hands.ops().len(), 1);
    assert!(r.web.calls().is_empty() && table.web.calls().is_empty());
}

/// Страница называет, докуда пролистана: по этому видно, сдвинулась ли она, и читать её тысячи мест
/// незачем. У края листать некуда, и ждать там нечего.
#[test]
fn a_page_that_tells_its_place_is_scrolled_without_being_read() {
    let to = |dir| ActionKind::WebScroll { dir };
    for (dir, from, at, waits) in [
        (WebScroll::Down, 0, 100_000, 0),
        (
            WebScroll::Down,
            ElementState::BOTTOM,
            ElementState::BOTTOM,
            0,
        ),
        (WebScroll::Bottom, 500_000, ElementState::BOTTOM, 0),
        (WebScroll::Top, 500_000, 0, 0),
        (WebScroll::Up, 0, 0, 0),
        // Приняла прокрутку и осталась на месте не у края: «пролистал» не говорится.
        (WebScroll::Down, 500_000, 500_000, 2000),
    ] {
        let r = rig("chrome.exe");
        let state = ElementState {
            scrolled: Some(from),
            ..ElementState::default()
        };
        r.hands.set_state(&[1], state);
        if waits > 0 {
            r.hands.ignore_ops();
        }
        let out = r.run(to(dir));
        let good = match &out {
            ActionOutcome::Done { .. } => from != at,
            ActionOutcome::AlreadyDone { .. } => from == at && waits == 0,
            _ => waits > 0,
        };
        assert!(good, "{dir:?} {from}: {out:?}");
        assert_eq!(r.hands.state_of(&[1]).and_then(|s| s.scrolled), Some(at));
        let spent = r.ex.clock().now().as_millis();
        assert!((waits..waits + 100).contains(&spent), "{dir:?} {spent}");
        assert_eq!(r.hands.find_calls(), 0, "страница целиком не читается");
    }
}

#[test]
fn a_window_with_nothing_to_scroll_gets_no_key() {
    let r = rig("game.exe");
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_keys();
    let r = Rig {
        ex: r.ex.with_hands(Arc::<FakeUiHands>::clone(&hands)),
        ..r
    };
    assert!(!r.run(DOWN).is_success());
    assert_eq!(hands.sent_keys(), Vec::<Box<str>>::new());
    assert_eq!(r.web.calls().len(), 0);
}

#[test]
fn words_are_typed_only_into_the_search_bar_that_appeared() {
    let find = || ActionKind::FindOnPage {
        text: Target::new("соль"),
    };
    // Курсор стоит в форме, которую дерево отдаёт не сразу, а строка поиска не открылась.
    for finds in 0..4 {
        let r = rig("chrome.exe");
        r.hands
            .add_late(finds, el(5, "Комментарий", UiRole::Edit), UiScript::Done)
            .set_focused_runtime_id(&[5])
            .set_focused_element("Комментарий", UiRole::Edit);
        assert!(!r.run(find()).is_success());
        assert_eq!(r.desk.typed(), Vec::<Box<str>>::new());
    }

    // Курсор перешёл в поле, которое стояло на странице и раньше: это не строка поиска.
    let r = rig("chrome.exe");
    let field = || el(5, "Комментарий", UiRole::Edit);
    r.hands
        .add(field(), UiScript::Done)
        .set_focused_runtime_id(&[1])
        .bring_on_key(field(), UiScript::Done);
    assert!(!r.run(find()).is_success());
    assert_eq!(r.desk.typed(), Vec::<Box<str>>::new());

    // Число пришло после набора; пришло вместе со строкой, столько же нашло прошлое слово; стояло на
    // самой странице и о слове не говорит.
    for (count, late, good) in [
        ("1/4", 6, true),
        ("0/0", 6, false),
        ("1/4", 2, true),
        ("1 из 4", 0, false),
    ] {
        let r = rig("chrome.exe");
        r.hands
            .bring_on_key(el(7, "Найти", UiRole::Edit), UiScript::Done)
            .set_focused_runtime_id(&[1])
            .add_late(late, el(8, count, UiRole::Text), UiScript::Done);
        let out = r.run(find());
        assert_eq!(out.is_success(), good, "{count} {late}: {out:?}");
        assert_eq!(r.desk.typed(), vec!["соль".into()]);
    }
}

/// Слова стоят в тексте самой страницы: она их и показывает, без строки поиска, клавиш и набора. Нет их:
/// хозяину отвечают сразу, а шаг мозга ищет ещё и строкой поиска, та видит и рамки внутри страницы.
#[test]
fn words_of_the_page_are_shown_without_the_search_bar() {
    let owner = Origin::OWNER_VOICE;
    let brain = Origin::Model { foreign_seen: true };
    for (word, origin, shown, keys) in [
        ("соль", owner, true, 0),
        ("соль", brain, true, 0),
        ("сахар", owner, false, 0),
        ("сахар", brain, false, 1),
    ] {
        let r = rig("chrome.exe");
        let window = r.desk.foreground().ok().flatten();
        let text = OpenText {
            text: "Рецепты. Соль и перец.".into(),
            selected: false,
            cut: false,
        };
        r.hands
            .set_focused_runtime_id(&[1])
            .set_open_text(window.unwrap_or_else(|| unreachable!()), text);
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::FindOnPage {
                text: Target::new(word),
            },
            origin,
        };
        let out = r.ex.execute(&req, &CancelToken::new());
        assert_eq!(out.is_success(), shown, "{word} {origin:?}: {out:?}");
        let absent = matches!(out, ActionOutcome::Failed(FailReason::NotFound));
        assert_eq!(absent, !shown && keys == 0, "{word} {origin:?}: {out:?}");
        assert_eq!(r.hands.sent_keys().len(), keys, "{word} {origin:?}");
        assert_eq!(r.hands.find_calls() > 0, keys > 0, "{word} {origin:?}");
        assert_eq!(r.desk.typed(), Vec::<Box<str>>::new());
    }
}

/// Строка поиска стоит у самого браузера: дальше на неё и на число смотрят без страницы, а число
/// со страницы за ответ не принимается.
#[test]
fn the_search_looks_at_the_browser_and_not_at_the_whole_page() {
    let bar = |id: i32, name: &str, role| {
        let mut e = el(id, name, role);
        e.rect = Some(UiRect {
            left: id * 50,
            top: 40,
            right: id * 50 + 40,
            bottom: 60,
        });
        e
    };
    // Короткое слово Chrome ищет не сразу: до того в строке может стоять число прошлого слова. Ноль
    // бывает на миг, пока ответила только рамка с рекламой. Взгляд мимо страницы оборвался посреди
    // дела: дальше читается всё окно.
    for (word, count, outside, hears, least) in [
        ("соль", "2/7", true, 99, Some(250)),
        ("соль", "0/0", true, 99, Some(600)),
        ("км", "2/7", true, 99, Some(650)),
        ("соль", "2/7", false, 99, None),
        ("соль", "2/7", true, 2, Some(250)),
        ("соль", "2/7", true, 0, Some(250)),
    ] {
        let r = rig("chrome.exe");
        r.hands.go_deaf_after(hears);
        let place = if outside { bar } else { el };
        r.hands
            .bring_on_key(bar(7, "Найти", UiRole::Edit), UiScript::Done)
            .set_focused_runtime_id(&[1])
            .add_late(4, place(8, count, UiRole::Text), UiScript::Done);
        let began = r.ex.clock().now();
        let out = r.run(ActionKind::FindOnPage {
            text: Target::new(word),
        });
        let what = format!("{word} {count} {outside} {hears}: {out:?}");
        assert_eq!(
            out.is_success(),
            least.is_some() && count != "0/0",
            "{what}"
        );
        let absent = matches!(out, ActionOutcome::Failed(FailReason::NotFound));
        assert_eq!(absent, count == "0/0", "{what}");
        assert_eq!(r.desk.typed(), vec![word.into()]);
        assert_eq!(r.hands.find_calls() == 1, hears == 99, "{what}");
        if let Some(least) = least.map(Duration::from_millis) {
            let spent = r.ex.clock().now().saturating_sub(began);
            let most = least + Duration::from_millis(200);
            assert!((least..most).contains(&spent), "{what} {spent:?}");
        }
    }
}

/// Статью открыли новой вкладкой: прошлого у неё нет, и «назад» возвращает в прежнюю вкладку.
#[test]
fn back_from_a_new_tab_returns_to_the_tab_that_was_left() {
    let tab = |id: i32, name: &str| {
        let mut e = UiElement::new(vec![id].into_boxed_slice(), name, UiRole::Tab, true);
        e.rect = Some(UiRect {
            left: id * 100,
            top: 5,
            right: id * 100 + 90,
            bottom: 25,
        });
        e
    };
    let open = |r: &Rig, id: i32| {
        let state = r.hands.state_of(&[id]);
        state.is_some_and(|s| s.selected == Some(true))
    };
    let site = || ActionKind::OpenSite {
        site: Target::new("example.com/salt"),
    };
    // Прежняя вкладка одна; ушли из неё давно; их две похожих; её уже закрыли.
    for (tabs, minutes, good) in [
        (&["Почта", "Рецепты", "Соль"][..], 40, true),
        (&["Почта", "Рецепты", "Соль"][..], 90, false),
        (&["Рецепты", "Рецепты", "Соль"][..], 1, false),
        (&["Почта", "Погода", "Соль"][..], 1, false),
    ] {
        for greyed in [true, false] {
            let r = rig("chrome.exe");
            let window = r.desk.foreground().ok().flatten();
            let window = window.unwrap_or_else(|| unreachable!());
            r.desk.set_title(window, "Рецепты - Google Chrome");
            for (id, name) in (11..).zip(tabs) {
                r.hands.add(tab(id, name), UiScript::Done);
            }
            let mut arrow = tab(20, "Назад");
            arrow.role = UiRole::Button;
            arrow.enabled = !greyed;
            r.hands.add(arrow, UiScript::Done);
            assert!(r.run(site()).is_success());
            r.ex.clock().sleep(Duration::from_mins(minutes));
            r.desk.set_title(window, "Соль - Google Chrome");
            r.hands.set_state(
                &[13],
                ElementState {
                    selected: Some(true),
                    ..ElementState::default()
                },
            );

            let began = r.ex.clock().now();
            let out = r.run(ActionKind::WebBack);
            assert_eq!(out.is_success(), good, "{tabs:?} {greyed}: {out:?}");
            assert_eq!((open(&r, 12), open(&r, 13)), (good, !good), "{tabs:?}");
            // Стрелка погашена: ждать прошлую страницу незачем, даже если увёл сюда не Альфред.
            assert_eq!(r.hands.sent_keys().is_empty(), greyed);
            let spent = r.ex.clock().now().saturating_sub(began);
            assert_eq!(spent < Duration::from_millis(200), greyed, "{spent:?}");
            assert_eq!(r.hands.find_calls(), 0, "страница целиком не читается");
        }
    }
}

/// Часы, с которыми меняется страница.
struct Later<F>(ManualClock, F);

impl<F: Fn(Duration) + Send + Sync> Clock for Later<F> {
    fn now(&self) -> Duration {
        self.0.now()
    }
    fn sleep(&self, d: Duration) {
        self.0.sleep(d);
        (self.1)(self.now());
    }
}

/// «Назад», пока страница ещё открывается: заголовок и адрес придут к ней сами, и это не возврат.
#[test]
fn a_page_that_has_just_come_is_not_taken_for_the_earlier_one() {
    let r = rig("chrome.exe");
    let window = r.desk.foreground().ok().flatten();
    let window = window.unwrap_or_else(|| unreachable!());
    r.hands.set_state(&[1], ElementState::default());
    let (desk, hands) = (r.desk, Arc::clone(&r.hands));
    let clock = Later(ManualClock::new(), move |now: Duration| {
        if now >= Duration::from_millis(200) {
            desk.set_title(window, "Соль");
            let value = Some("https://example.com/salt".into());
            let state = ElementState {
                value,
                ..ElementState::default()
            };
            hands.set_state(&[1], state);
        }
    });
    let ex = Executor::new(r.desk, clock, MemoryIntentLog::new(), ExecConfig::default())
        .with_hands(Arc::<FakeUiHands>::clone(&r.hands));
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::WebBack,
        origin: Origin::OWNER_VOICE,
    };
    let out = ex.execute(&req, &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Failed(_)), "{out:?}");
    assert_eq!(r.hands.sent_keys(), vec!["alt+left".into()]);
}

/// Прошлая страница пришла, когда у открытой другой адрес. Пока она грузится, адреса у неё нет или он
/// пустой. Браузер, который без страниц не читается, смотрят целиком, и погашенная кнопка «Назад» на
/// самой странице о прошлом вкладки не говорит.
#[test]
fn back_ends_when_the_earlier_page_has_come() {
    for deaf in [false, true] {
        let r = rig("chrome.exe");
        let mut on_page = el(2, "Назад", UiRole::Button);
        on_page.enabled = false;
        r.hands.add(on_page, UiScript::Done);
        if deaf {
            r.hands.go_deaf();
        }
        let hands = Arc::clone(&r.hands);
        let clock = Later(ManualClock::new(), move |now: Duration| {
            let value = match now.as_millis() {
                0..100 => Some("https://example.com/".into()),
                100..200 => None,
                200..400 => Some("".into()),
                _ => Some("https://example.com/past".into()),
            };
            let state = ElementState {
                value,
                ..ElementState::default()
            };
            hands.set_state(&[1], state);
        });
        let ex = Executor::new(r.desk, clock, MemoryIntentLog::new(), ExecConfig::default())
            .with_hands(Arc::<FakeUiHands>::clone(&r.hands));
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::WebBack,
            origin: Origin::OWNER_VOICE,
        };
        let out = ex.execute(&req, &CancelToken::new());
        assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
        let spent = ex.clock().now().as_millis();
        assert!((400..500).contains(&spent), "{spent}");
        assert_eq!(r.hands.find_calls() > 0, deaf);
    }
}
