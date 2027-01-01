//! «Закрой ютуб»: закрывается одна вкладка сайта, браузер и чужие вкладки целы.

use std::sync::Arc;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, Patterns, UiElement, UiRect, UiRole, UiScript,
    id_by_place,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, Target, TurnId,
    WebTabOp,
};
use alfred_exec::{CancelToken, ExecConfig, Executor, ManualClock, MemoryIntentLog};

fn at(id: i32, name: &str, role: UiRole, (left, top): (i32, i32), width: i32) -> UiElement {
    let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
    e.rect = Some(UiRect {
        left,
        top,
        right: left + width,
        bottom: top + 20,
    });
    e
}

/// Браузер с вкладками; под полосой — «вкладка» самой страницы.
fn close_youtube(titles: &[&str], exe: &str) -> (ActionOutcome, usize) {
    let (out, hands) = close_among(titles, exe, true, false);
    (out, hands.invoked().len())
}

/// `numbered`: дал ли браузер вкладкам свои номера; `deaf`: не говорит, что у него вне страниц.
fn close_among(
    titles: &[&str],
    exe: &str,
    numbered: bool,
    deaf: bool,
) -> (ActionOutcome, Arc<FakeUiHands>) {
    let app = AppId::new("chrome").unwrap_or_else(|| unreachable!());
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let w = desk.add_window(app);
    desk.set_exe(w, exe);
    let hands = Arc::new(FakeUiHands::new());
    for (i, t) in (1..).zip(titles) {
        let x = i * 200;
        let mut tab = at(i, t, UiRole::Tab, (x, 5), 200);
        if !numbered {
            tab.runtime_id = id_by_place(tab.role, tab.rect).unwrap_or_default();
        }
        hands.add(tab, UiScript::Done);
        let b = at(i + 100, "Закрыть", UiRole::Button, (x + 170, 5), 20);
        hands.add(b, UiScript::Removes(i));
    }
    let inner = at(50, "YouTube", UiRole::Tab, (300, 400), 200);
    hands.add(inner, UiScript::Done);
    if deaf {
        hands.go_deaf();
    }
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::WebTab {
            op: WebTabOp::CloseSite(Target::new("ютуб,youtube")),
        },
        origin: Origin::OWNER_VOICE,
    };
    let out = ex.execute(&req, &CancelToken::new());
    assert_eq!(desk.total_closes(), 0, "сам браузер не закрывается");
    (out, hands)
}

#[test]
fn only_the_named_site_tab_is_closed() {
    // Ради вкладок страница не читается; не говорит браузер, что у него вне страниц, читается всё.
    for deaf in [false, true] {
        let (out, hands) = close_among(&["Почта", "Котики - YouTube"], "chrome.exe", true, deaf);
        assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
        assert_eq!(hands.invoked().len(), 1);
        assert_eq!(hands.find_calls() > 0, deaf);
    }
}

#[test]
fn nothing_is_pressed_when_unsure_or_absent() {
    let (out, pressed) = close_youtube(&["А - YouTube", "Б - YouTube"], "chrome.exe");
    assert_eq!(out, ActionOutcome::Ambiguous { candidates: 2 });
    assert_eq!(pressed, 0);
    // Одна страница открыта дважды: названия одинаковы, спросить «какую?» нечем (25.12).
    let twins = [
        "Вкладка \"Кот - YouTube\" использует 90 МБ памяти",
        "Почта",
        "Вкладка \"Кот - YouTube\" использует 1,2 ГБ памяти",
    ];
    let (out, hands) = close_among(&twins, "chrome.exe", true, false);
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert_eq!(hands.invoked(), [vec![103].into_boxed_slice()], "поздняя");
    // Вкладка внутри страницы и окно не браузера не считаются.
    for (tabs, exe) in [(&["Почта"], "chrome.exe"), (&["YouTube"], "code.exe")] {
        let (out, pressed) = close_youtube(tabs, exe);
        assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
        assert_eq!(pressed, 0);
    }
    // Слово из названия группы это не страница.
    let grouped = ["\"Рецепт\" – элемент группы \"YouTube\"", "Почта"];
    let (out, pressed) = close_youtube(&grouped, "chrome.exe");
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert_eq!(pressed, 0);
    // Без номера не узнать, закрылась ли вкладка: на её место встаёт соседняя.
    let titles = ["Котики - YouTube", "Почта"];
    let (out, hands) = close_among(&titles, "firefox.exe", false, false);
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert_eq!(hands.invoked().len(), 0);
}

/// Имя носят и программа, и сайт: закрывается открытое, а из двух то, на что хозяин смотрит.
/// Статья о программе это не она, а соседняя вкладка хозяина остаётся выбранной.
#[test]
fn a_name_of_both_closes_what_is_open() {
    const OWN: &str = "https://web.whatsapp.com/";
    const ARTICLE: &str = "https://ru.wikipedia.org/wiki/WhatsApp";
    // Есть ли окно программы, адрес вкладки с её именем, впереди ли браузер, выбрана ли эта
    // вкладка; закрыта ли она.
    for (window, url, browser_front, chosen, closes_tab) in [
        (false, OWN, false, true, true),
        (false, OWN, false, false, true),
        (false, ARTICLE, false, true, false),
        (false, ARTICLE, true, false, false),
        (true, OWN, true, true, true),
        (true, OWN, false, true, false),
        (true, ARTICLE, true, true, false),
    ] {
        let id = |n: &str| AppId::new(n).unwrap_or_else(|| unreachable!());
        let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
        let own = window.then(|| desk.add_window(id("whatsapp")));
        let chrome = desk.add_window(id("chrome"));
        desk.set_exe(chrome, "chrome.exe");
        desk.set_title(chrome, "(2) WhatsApp - Google Chrome");
        let other = desk.add_window(id("notepad"));
        desk.set_foreground(if browser_front { chrome } else { other });
        let hands = Arc::new(FakeUiHands::new());
        for (i, title, on) in [(1, "(2) WhatsApp", chosen), (2, "Почта", !chosen)] {
            let mut tab = at(i, title, UiRole::Tab, (i * 200, 5), 200);
            tab.patterns = Patterns::SELECT;
            hands.add(tab, UiScript::Done);
            let b = at(i + 100, "Закрыть", UiRole::Button, (i * 200 + 170, 5), 20);
            hands.add(b, UiScript::Removes(i));
            hands.set_state(
                &[i],
                ElementState {
                    selected: Some(on),
                    ..ElementState::default()
                },
            );
        }
        let mut page = at(50, "Страница", UiRole::Document, (0, 100), 900);
        page.patterns = Patterns::VALUE;
        hands.add(page, UiScript::Done);
        hands.set_state(
            &[50],
            ElementState {
                value: Some(url.into()),
                ..ElementState::default()
            },
        );
        let mut ex = Executor::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            ExecConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands));
        ex.set_twins(vec![(id("whatsapp"), "ватсап,whatsapp".to_owned(), OWN)]);
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::CloseApp {
                app: id("whatsapp"),
            },
            origin: Origin::OWNER_VOICE,
        };
        let out = ex.execute(&req, &CancelToken::new());
        let case = (window, url, browser_front, chosen);
        assert_eq!(hands.invoked().len(), usize::from(closes_tab), "{case:?}");
        let done = matches!(out, ActionOutcome::Done { .. });
        assert!(done || !(closes_tab || window), "{case:?} {out:?}");
        let closed = u32::from(own.is_some() && !closes_tab);
        assert_eq!(desk.total_closes(), closed, "{case:?}");
        let mail = hands.state_of(&[2]).and_then(|s| s.selected);
        assert_eq!(mail, Some(!chosen), "{case:?}");
    }
}
