//! Снимок окна открыт там же, где и слова: страница, папка, окно, о котором просьба. 25.12 хозяин
//! разрешил картинку «кроме банка и паролей». Нажимается на ней по имени, как словами.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, Patterns, TextLine, UiElement, UiRect, UiRole,
    UiScript, WindowEyes, WindowFrame,
};
use alfred_domain::{AppId, Channel, Origin, WindowRef};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog, ScreenBuilt};
use alfred_turn::{Rounds, TurnConfig, TurnEngine, TurnInput};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;
type Place = [i32; 4];

const WISH: &str = "разберись тут и сделай как надо";

struct Photo;

impl WindowEyes for Photo {
    fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
        Some(WindowFrame {
            rect: rect([0, 0, 400, 300]),
            width: 400,
            bgrx: vec![255; 400 * 300 * 4],
        })
    }

    fn numbered(&self, _: &WindowFrame, _: &[(u16, UiRect)]) -> Option<Vec<u8>> {
        Some(vec![1])
    }

    fn words(&self, _: &WindowFrame, _: UiRect) -> Vec<TextLine> {
        let text = "Слово".into();
        let rect = rect([10, 200, 60, 220]);
        vec![TextLine { text, rect }]
    }
}

const fn rect([left, top, right, bottom]: Place) -> UiRect {
    UiRect {
        left,
        top,
        right,
        bottom,
    }
}

fn el(id: i32, name: &str, role: UiRole, place: Place) -> UiElement {
    let mut el = UiElement::new([5, id].into(), name, role, true);
    el.rect = Some(rect(place));
    if role.is_control() {
        el.patterns = Patterns::INVOKE;
    }
    el
}

/// Окно программы `app` впереди, хозяин попросил о нём.
fn rig(app: &str, title: &str, all: &[UiElement]) -> (Engine, Arc<FakeUiHands>) {
    rig_for(WISH, app, title, all)
}

fn rig_for(wish: &str, app: &str, title: &str, all: &[UiElement]) -> (Engine, Arc<FakeUiHands>) {
    let (mut e, hands) = said(wish, app, title, all);
    e.screen_context_for(wish);
    (e, hands)
}

/// Первый экран мозга по просьбе `wish`.
fn first(wish: &str, app: &str, title: &str, all: &[UiElement]) -> ScreenBuilt {
    said(wish, app, title, all).0.screen_context_for(wish)
}

/// То же, но мозг ещё ничего не видел.
fn said(wish: &str, app: &str, title: &str, all: &[UiElement]) -> (Engine, Arc<FakeUiHands>) {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new(app).unwrap());
    d.set_title(w, title).set_exe(w, &format!("{app}.exe"));
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    for el in all {
        hands.add(el.clone(), UiScript::Done);
    }
    let bar = ElementState {
        enabled: true,
        value: Some(title.split(" | ").next().unwrap().into()),
        ..ElementState::default()
    };
    hands
        .set_state(&[5, 2], bar)
        .set_focused_runtime_id(&[5, 3]);
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_eyes(Arc::new(Photo))
    .with_numbers(true);
    say(&mut e, wish);
    (e, hands)
}

/// Хозяин говорит `text`, код делает, что понял.
fn say(e: &mut Engine, text: &str) {
    let origin = Origin::Owner {
        channel: Channel::Text,
    };
    e.handle(TurnInput { text, origin }, &CancelToken::new());
}

/// Chrome со страницей `address`, на которой стоит ссылка.
fn chrome(address: &str) -> (Engine, Arc<FakeUiHands>) {
    let title = format!("{address} | Рецепт борща - Google Chrome");
    let all = [
        el(1, "Соседняя вкладка", UiRole::Tab, [0, 0, 90, 20]),
        el(2, "Адресная строка", UiRole::Edit, [0, 20, 400, 40]),
        el(3, "Страница", UiRole::Document, [0, 50, 400, 300]),
        el(4, "Рецепты", UiRole::Hyperlink, [10, 60, 110, 80]),
    ];
    rig("chrome", &title, &all)
}

/// Мозг пишет `lines` и видит следующий экран.
fn next(e: &mut Engine, rounds: &mut Rounds, lines: &str) -> ScreenBuilt {
    let reply = e.run_round([lines], rounds, &CancelToken::new(), &mut |_| {});
    assert!(reply.more, "{lines}: {reply:?}");
    e.screen_context_round(WISH, rounds).unwrap()
}

/// Номер, под которым элемент стоит в тексте экрана.
fn number_of(screen: &str, name: &str) -> String {
    let line = screen.lines().find(|l| l.contains(&format!("«{name}»")));
    let line = line.unwrap_or_else(|| panic!("нет «{name}»: {screen}"));
    let before = line.split(&format!("«{name}»")).next().unwrap();
    let digits = |w: &&str| w.trim_matches('#').chars().all(|c| c.is_ascii_digit());
    let found = before.split_whitespace().rev().find(digits).unwrap();
    found.trim_matches('#').to_owned()
}

#[test]
fn the_brain_sees_the_page_and_presses_what_has_a_name_on_it() {
    let (mut e, hands) = chrome("recepty.example.com/borsch");
    let mut rounds = Rounds::default();
    let screen = next(&mut e, &mut rounds, "look image\n");
    assert!(screen.image.is_some(), "{}", screen.full);
    assert!(screen.full.contains("снимок страницы приложен"));
    assert!(!screen.full.contains("Соседняя вкладка"));
    let bare = next(&mut e, &mut rounds, "click 900 900 пустое место\n").full;
    assert!(bare.contains("a bare place is not"), "{bare}");
    assert!(hands.invoked().is_empty() && hands.dragged().is_empty());
    let n = number_of(&screen.full, "Рецепты");
    let press = format!("click #{n} рецепты\n");
    let cancel = CancelToken::new();
    e.run_round([&*press], &mut rounds, &cancel, &mut |_| {});
    assert_eq!(hands.invoked(), [Box::from([5, 4])]);
}

#[test]
fn a_step_that_failed_brings_the_picture_of_a_page_and_of_a_folder() {
    let (mut page, _) = chrome("recepty.example.com/borsch");
    let item = el(1, "Отпуск", UiRole::ListItem, [10, 60, 110, 80]);
    let (mut folder, _) = rig("explorer", "Фото", &[item]);
    for e in [&mut page, &mut folder] {
        let mut rounds = Rounds::default();
        let screen = next(e, &mut rounds, "press Печать\n");
        assert!(screen.image.is_some(), "{}", screen.full);
        // Шаги удались: слов о таком окне хватает.
        let screen = next(e, &mut Rounds::default(), "look\n");
        assert!(screen.image.is_none(), "{}", screen.full);
    }
}

#[test]
fn a_bank_stays_closed_for_the_picture_too() {
    let (mut bank, _) = chrome("app.n26.com/overview");
    let (mut vault, _) = rig("keepass", "База", &[]);
    for e in [&mut bank, &mut vault] {
        let screen = next(e, &mut Rounds::default(), "look image\n");
        assert!(screen.image.is_none(), "{}", screen.full);
    }
}

/// Программа молчит о своих кнопках. Просьба об этом окне: снимок уходит с первым же вопросом, раньше
/// на него тратился целый круг. О другом: только подсказка, а о закрытом окне и её нет.
#[test]
fn a_silent_window_is_shown_at_once_when_he_means_it() {
    let hint = "`look image` покажет окно";
    for (wish, app) in [
        ("что на этой картинке", "photoviewer"),
        ("помоги пройти этот уровень", "chess"),
        ("какого цвета тут машина", "photoviewer"),
        (WISH, "claude"),
    ] {
        let screen = first(wish, app, "Рабочее окно", &[]);
        assert!(screen.image.is_some(), "{wish}: {}", screen.full);
        assert!(!screen.full.contains(hint));
    }
    let other = "посоветуй подарок для сестры";
    let screen = first(other, "photoviewer", "Рабочее окно", &[]);
    assert!(screen.image.is_none() && screen.full.contains(hint));
    let screen = first(other, "claude", "Рабочее окно", &[]);
    assert!(screen.image.is_none() && !screen.full.contains(hint));
}

/// Страница, которая рисует себя сама, показывается так же, а банк нет.
#[test]
fn a_silent_page_is_shown_at_once_and_a_bank_is_not() {
    for (address, seen) in [("example.org/game", true), ("sparkasse.de/konto", false)] {
        let title = format!("{address} | Поле - Google Chrome");
        let all = [
            el(2, "Адресная строка", UiRole::Edit, [0, 20, 400, 40]),
            el(3, "Страница", UiRole::Document, [0, 50, 400, 300]),
        ];
        let screen = first("что мне делать с этой фигурой", "chrome", &title, &all);
        assert_eq!(screen.image.is_some(), seen, "{address}: {}", screen.full);
    }
}

/// Кнопку искал уже код и не нашёл: сколько бы ни было других, мозгу сразу и картинка. Просьба, где
/// код в этом окне ничего не искал, обходится словами.
#[test]
fn what_the_code_did_not_find_goes_to_the_brain_with_the_picture() {
    let names = [
        "Файл",
        "Правка",
        "Вид",
        "Окно",
        "Справка",
        "Назад",
        "Дальше",
    ];
    let all: Vec<_> = (0..)
        .zip(names)
        .map(|(i, name)| {
            el(
                i + 1,
                name,
                UiRole::Button,
                [10 + i * 50, 10, 50 + i * 50, 30],
            )
        })
        .collect();
    let advice = "посоветуй, что тут выбрать";
    for (wish, seen) in [
        ("нажми играть", true),
        ("открой калькулятор", false),
        (advice, false),
    ] {
        let screen = first(wish, "launcher", "Рабочее окно", &all);
        assert_eq!(screen.image.is_some(), seen, "{wish}: {}", screen.full);
    }
    // До мозга та просьба не дошла, а следующая уже о другом.
    let (mut e, _) = said("нажми играть", "launcher", "Рабочее окно", &all);
    say(&mut e, advice);
    assert!(e.screen_context_for(advice).image.is_none());
}

/// 24.12 он не видел окна Claude Code. Теперь видит, а согласие в нём по-прежнему даёт хозяин.
#[test]
fn the_window_of_another_ai_is_seen_and_its_consent_stays_his() {
    let allow = [el(1, "Always allow", UiRole::Button, [10, 60, 110, 80])];
    // Об окне сказано прямо, а во второй раз о нём спросил мозг: оно стояло перед хозяином.
    for wish in [WISH, "ему что-нибудь от меня нужно"] {
        let (mut e, hands) = rig_for(wish, "claude", "Рабочее окно", &allow);
        let mut rounds = Rounds::default();
        let screen = next(&mut e, &mut rounds, "look image\n");
        assert!(screen.image.is_some(), "{wish}: {}", screen.full);
        let n = number_of(&screen.full, "Always allow");
        let screen = next(&mut e, &mut rounds, &format!("click #{n} allow\n"));
        assert!(screen.full.contains("gives another AI permission"));
        assert_eq!(hands.invoked().len(), 0);
    }
}
