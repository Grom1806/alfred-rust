//! Много вкладок сразу: открытая и закреплённые целы, вопрос страницы останавливает.

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{
    Desktop, ElementState, FakeDesktop, FakeUiHands, UiElement, UiHands, UiQuery, UiRect, UiRole,
    UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppCmd, AppId, FailReason, Origin, Proof,
    Reversibility, TabSide, Target, TurnId, WebTabOp, WindowRef,
};
use alfred_exec::{
    CancelToken, Clock, Detail, ExecConfig, Executor, FakeWeb, ManualClock, MemoryIntentLog,
    TabsReport,
};

type Ex = Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>;

fn at(id: i32, role: UiRole, left: i32, width: i32) -> UiElement {
    let name = if role == UiRole::Tab {
        "Страница"
    } else {
        "Закрыть"
    };
    let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
    e.rect = Some(UiRect {
        left,
        top: 5,
        right: left + width,
        bottom: 25,
    });
    e
}

struct Rig {
    ex: Ex,
    hands: Arc<FakeUiHands>,
    window: WindowRef,
}

/// Пять вкладок 1..=5, у всех, кроме `pinned`, есть кнопка; `asks` при закрытии спрашивает.
fn rig(active: i32, pinned: &[i32], asks: i32, exe: &str) -> Rig {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("web").unwrap_or_else(|| unreachable!()));
    desk.set_exe(window, exe);
    desk.set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_keys();
    for i in 1..=5 {
        hands.add(at(i, UiRole::Tab, i * 200, 200), UiScript::Done);
        if !pinned.contains(&i) {
            let script = if i == asks {
                UiScript::OpensDialog { title_len: 9 }
            } else {
                UiScript::Removes(i)
            };
            hands.add(at(i + 100, UiRole::Button, i * 200 + 170, 20), script);
        }
    }
    hands.set_state(
        &[active],
        ElementState {
            enabled: true,
            selected: Some(true),
            ..ElementState::default()
        },
    );
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    Rig { ex, hands, window }
}

impl Rig {
    fn act(&self, kind: ActionKind) -> ActionOutcome {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::OWNER_VOICE,
        };
        self.ex.execute(&req, &CancelToken::new())
    }

    fn run(&self, op: WebTabOp) -> (ActionOutcome, Option<TabsReport>) {
        let out = self.act(ActionKind::WebTab { op });
        let report = match self.ex.take_detail() {
            Some(Detail::Tabs(r)) => Some(r),
            _ => None,
        };
        (out, report)
    }

    fn left(&self) -> Vec<i32> {
        let tabs = self
            .hands
            .find(self.window, &UiQuery::new("", Some(UiRole::Tab)));
        tabs.unwrap_or_default()
            .iter()
            .map(|t| t.runtime_id[0])
            .collect()
    }

    fn open(&self, id: i32) -> bool {
        self.hands
            .state_of(&[id])
            .is_some_and(|s| s.selected == Some(true))
    }
}

fn report(count: usize, pinned: usize) -> TabsReport {
    TabsReport {
        count,
        pinned,
        ..TabsReport::default()
    }
}

#[test]
fn the_open_and_the_pinned_tabs_stay() {
    for (side, left, count, pinned) in [
        (TabSide::Others, vec![1, 3], 3, 1),
        (TabSide::Right, vec![1, 2, 3], 2, 0),
        (TabSide::Left, vec![1, 3, 4, 5], 1, 1),
    ] {
        let r = rig(3, &[1], 0, "chrome.exe");
        let (out, said) = r.run(WebTabOp::CloseMany(side));
        assert!(out.is_success(), "{side:?} {out:?}");
        assert_eq!(
            (r.left(), said),
            (left, Some(report(count, pinned))),
            "{side:?}"
        );
        assert!(r.open(3), "{side:?}");
    }
}

#[test]
fn a_tab_that_asks_stops_everything() {
    let r = rig(3, &[], 4, "chrome.exe");
    let (out, said) = r.run(WebTabOp::CloseMany(TabSide::Others));
    assert!(!out.is_success());
    assert_eq!((r.left(), said), (vec![1, 2, 3, 4], Some(report(1, 0))));
}

#[test]
fn nothing_is_closed_when_unsure() {
    // Не браузер; браузер, где не видно, какая вкладка открыта.
    for (active, exe) in [(3, "code.exe"), (99, "chrome.exe")] {
        let r = rig(active, &[], 0, exe);
        let (out, _) = r.run(WebTabOp::CloseMany(TabSide::Others));
        assert!(!out.is_success());
        assert_eq!(r.left().len(), 5);
    }
}

#[test]
fn as_many_tabs_come_back_as_were_closed() {
    let r = rig(3, &[], 0, "firefox.exe");
    assert!(r.run(WebTabOp::CloseMany(TabSide::Right)).0.is_success());
    for i in [10, 11, 12] {
        r.hands
            .bring_on_key(at(i, UiRole::Tab, i * 200, 200), UiScript::Done);
    }
    let (out, said) = r.run(WebTabOp::Reopen);
    assert!(out.is_success(), "{out:?}");
    assert_eq!(
        (r.left(), said),
        (vec![1, 2, 3, 12, 11], Some(report(2, 0)))
    );
    assert!(r.open(3), "открытая вкладка снова впереди");
    // Счёт кончился: дальше по одной, а когда нечего, так и говорим.
    assert_eq!(r.run(WebTabOp::Reopen).1, Some(report(1, 0)));
    assert!(!r.run(WebTabOp::Reopen).0.is_success());
}

#[test]
fn swap_brings_back_the_tab_closed_before_this_one() {
    let r = rig(3, &[], 0, "chrome.exe");
    r.hands
        .bring_on_key(at(12, UiRole::Tab, 2400, 200), UiScript::Done);
    let (out, _) = r.run(WebTabOp::Swap);
    assert!(out.is_success(), "{out:?}");
    assert_eq!(r.left(), [1, 2, 4, 5, 12]);
    assert!(r.open(12));
    // Возвращать нечего: эту вкладку не закрываем.
    let r = rig(3, &[], 0, "chrome.exe");
    assert!(!r.run(WebTabOp::Swap).0.is_success());
    assert_eq!(r.left().len(), 5);
    assert_eq!(r.ex.desktop().total_closes(), 0);
}

#[test]
fn a_plain_tab_request_goes_to_the_browser_in_front() {
    let r = rig(3, &[1], 0, "firefox.exe");
    let (out, _) = r.run(WebTabOp::Close);
    assert!(out.is_success(), "{out:?}");
    assert_eq!(r.left(), [1, 2, 4, 5]);
    // Закреплённая остаётся.
    let r = rig(1, &[1], 0, "firefox.exe");
    assert!(!r.run(WebTabOp::Close).0.is_success());
    assert_eq!(r.left().len(), 5);

    let r = rig(3, &[], 0, "chrome.exe");
    assert!(!r.run(WebTabOp::New).0.is_success(), "вкладка не появилась");
    r.hands
        .bring_on_key(at(10, UiRole::Tab, 2000, 200), UiScript::Done);
    assert!(r.run(WebTabOp::New).0.is_success());
    assert!(r.open(10));

    // Впереди не браузер: не закрываем, а новая вкладка открывается у хозяина.
    let mut r = rig(3, &[], 0, "code.exe");
    let web = Arc::new(FakeWeb::new());
    r.ex = r.ex.with_web(Arc::<FakeWeb>::clone(&web));
    assert!(!r.run(WebTabOp::Close).0.is_success());
    assert_eq!(web.calls().len(), 0);
    assert!(r.run(WebTabOp::New).0.is_success());
    assert!(r.run(WebTabOp::Switch(Target::new("почта"))).0.is_success());
    assert_eq!(web.calls(), ["blank", "tab switch почта"]);
    assert_eq!((r.left().len(), r.hands.sent_keys().len()), (5, 0));

    // «Закрой вкладку в эдже», а впереди другой браузер: его вкладка не закрывается.
    let mut r = rig(3, &[], 0, "chrome.exe");
    r.ex = r.ex.with_web(Arc::new(FakeWeb::new()));
    let browser = alfred_domain::WebBrowser::Edge;
    r.ex.begin_round(true);
    assert!(r.act(ActionKind::UseBrowser { browser }).is_success());
    assert!(!r.run(WebTabOp::Close).0.is_success());
    assert_eq!(r.left().len(), 5);
}

#[test]
fn switching_looks_at_the_browser_in_front() {
    let go = |query: &str| {
        let r = rig(3, &[], 0, "chrome.exe");
        for (id, title) in [(6, "(3) Котики - YouTube"), (7, "Почта"), (8, "Почта Анны")]
        {
            let mut tab = at(id, UiRole::Tab, id * 200, 200);
            tab.name = title.into();
            r.hands.add(tab, UiScript::Done);
        }
        let out = r.run(WebTabOp::Switch(Target::new(query))).0;
        (out, (1..=8).filter(|i| r.open(*i)).collect::<Vec<_>>())
    };
    for (query, id) in [
        ("2", 2),
        ("ютуб,youtube", 6),
        ("почта", 7),
        ("анны", 8),
        ("коти", 6),
        ("с котиками", 6),
        ("почта анны про отпуск", 8),
    ] {
        let (out, open) = go(query);
        assert!(out.is_success(), "{query}: {out:?}");
        assert_eq!(open, [id], "{query}");
    }
    // Подходят все пять: следующая за открытой, и сказано, сколько их.
    let r = rig(5, &[], 0, "chrome.exe");
    for open in [1, 2] {
        let (_, said) = r.run(WebTabOp::Switch(Target::new("страница")));
        assert_eq!(said, Some(report(5, 0)));
        assert!(r.open(open), "{open}");
    }
    let (out, open) = go("банк");
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert_eq!(open, [3]);
}

/// «Закрой его и открой новую вкладку» 25.12: мозг написал `cmd chrome new_tab`. По голым клавишам ему
/// не видно, что вкладка есть, и он открыл бы вторую.
#[test]
fn a_tab_command_of_the_browser_sees_the_tab() {
    let r = rig(3, &[], 0, "chrome.exe");
    r.hands
        .bring_on_key(at(10, UiRole::Tab, 2000, 200), UiScript::Done);
    let command = |app: &str| {
        r.act(ActionKind::AppCommand {
            cmd: Box::new(AppCmd {
                app: Some(app.into()),
                command: "new_tab".into(),
                arg: None,
                risk: Reversibility::default(),
            }),
        })
    };
    assert!(!command("firefox").is_success(), "впереди другой браузер");
    let ActionOutcome::Done { evidence } = command("chrome") else {
        unreachable!("вкладка появилась")
    };
    assert_eq!(evidence.proof, Proof::StateRead);
    assert_eq!((r.left().len(), r.hands.sent_keys().len()), (6, 1));
}

/// Впереди редактор: вкладка находится в окне позади, оно выходит вперёд, и дело идёт дальше в нём.
#[test]
fn a_tab_is_found_in_a_window_behind() {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let app = |n: &str| AppId::new(n).unwrap_or_else(|| unreachable!());
    let browser = desk.add_window(app("chrome"));
    desk.set_exe(browser, "chrome.exe");
    let editor = desk.add_window(app("notepad"));
    desk.set_foreground(editor);
    let hands = Arc::new(FakeUiHands::new());
    let mut tab = at(6, UiRole::Tab, 200, 200);
    tab.name = "Погода в Берлине".into();
    hands.add(tab, UiScript::Done);
    let ex: Ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    ex.turn_events(true);
    let run = |id, kind| {
        let req = ActionRequest {
            id: ActionId::new(id),
            turn: TurnId::new(1),
            kind,
            origin: Origin::OWNER_VOICE,
        };
        ex.execute(&req, &CancelToken::new())
    };
    let op = WebTabOp::Switch(Target::new("с погодой"));
    let out = run(1, ActionKind::WebTab { op });
    assert!(out.is_success(), "{out:?}");
    assert_eq!(desk.foreground(), Ok(Some(browser)));
    let text = Target::new("привет");
    let typed = run(2, ActionKind::TypeText { text });
    assert!(typed.is_success(), "{typed:?}");
}

/// Названная местом закрывается она, а открытая остаётся открытой; закреплённая цела.
#[test]
fn a_tab_is_closed_by_its_place_in_the_strip() {
    let close = |active: i32, place: &str| {
        let r = rig(active, &[2], 0, "chrome.exe");
        let out = r.run(WebTabOp::CloseSite(Target::new(place))).0;
        (out.is_success(), r.left(), r.open(active))
    };
    assert_eq!(close(3, "1"), (true, vec![2, 3, 4, 5], true));
    assert_eq!(close(3, "last"), (true, vec![1, 2, 3, 4], true));
    assert_eq!(close(3, "2"), (false, vec![1, 2, 3, 4, 5], true));
    assert_eq!(close(3, "9"), (false, vec![1, 2, 3, 4, 5], true));
    // Открытая закрывается своим путём.
    assert_eq!(close(3, "3").1, [1, 2, 4, 5]);

    let go = |active: i32, place: &str| {
        let r = rig(active, &[], 0, "chrome.exe");
        let out = r.run(WebTabOp::Switch(Target::new(place))).0;
        assert!(out.is_success(), "{place}: {out:?}");
        (1..=5).filter(|i| r.open(*i)).collect::<Vec<_>>()
    };
    assert_eq!(go(3, "next"), [4]);
    assert_eq!(go(5, "next"), [1]);
    assert_eq!(go(1, "prev"), [5]);
    assert_eq!(go(2, "last"), [5]);
}

#[test]
fn while_the_work_is_on_a_site_the_tab_is_alfreds() {
    let mut r = rig(3, &[], 0, "chrome.exe");
    let web = Arc::new(FakeWeb::new());
    r.ex = r.ex.with_web(Arc::<FakeWeb>::clone(&web));
    let act = |kind| {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::OWNER_VOICE,
        };
        r.ex.execute(&req, &CancelToken::new())
    };
    let close = || ActionKind::WebTab {
        op: WebTabOp::Close,
    };
    r.ex.turn_events(true);
    let found = act(ActionKind::ClickText {
        text: Target::new("Войти"),
    });
    assert!(found.is_success());
    assert!(act(ActionKind::WebBack).is_success());
    assert!(act(close()).is_success());
    assert_eq!(r.left().len(), 5, "вкладки хозяина целы");
    assert!(web.calls().iter().any(|c| c == "tab close"));
    r.ex.turn_events(false);
    // Следующая просьба: снова вкладка перед хозяином.
    r.ex.turn_events(true);
    assert!(act(close()).is_success());
    assert_eq!(r.left(), [1, 2, 4, 5]);
}

#[test]
fn tabs_of_the_page_are_not_the_browsers() {
    // Полный экран: полосы браузера нет, а у страницы свои «вкладки».
    let r = rig(3, &[], 0, "chrome.exe");
    let mut page = at(50, UiRole::Document, 0, 2000);
    page.rect = Some(UiRect {
        left: 0,
        top: 0,
        right: 2000,
        bottom: 1000,
    });
    r.hands.add(page, UiScript::Done);
    for op in [WebTabOp::Close, WebTabOp::CloseMany(TabSide::Others)] {
        assert!(!r.run(op).0.is_success());
    }
    assert!(!r.run(WebTabOp::Switch(Target::new("2"))).0.is_success());
    assert_eq!(r.left().len(), 5);
    assert!(r.open(3));
}

#[test]
fn a_scrolled_frame_does_not_hide_the_strip() {
    let r = rig(3, &[], 0, "chrome.exe");
    // Страница под полосой, а её прокрученная рамка выше и больше самой страницы.
    for (id, top, bottom) in [(50, 90, 1000), (51, -300, 3000)] {
        let mut page = at(id, UiRole::Document, 0, 2000);
        page.rect = Some(UiRect {
            left: 0,
            top,
            right: 2000,
            bottom,
        });
        r.hands.add(page, UiScript::Done);
    }
    assert!(r.run(WebTabOp::Close).0.is_success());
    assert_eq!(r.left(), [1, 2, 4, 5]);
}

/// С последней вкладкой закрывается окно: по слову хозяина и когда на странице ничего не набрано.
#[test]
fn the_last_tab_goes_only_when_nothing_typed_is_lost() {
    for (field, typed, owner, goes) in [
        ("Комментарий", Some(""), true, true),
        ("Поиск", Some("рецепт"), true, true),
        ("Комментарий", Some("Дорогая Анна"), true, false),
        ("Комментарий", None, true, false),
        ("Комментарий", Some(""), false, false),
    ] {
        let r = rig(1, &[], 0, "chrome.exe");
        for i in 2..=5 {
            let button = at(i + 100, UiRole::Button, 0, 20);
            let gone = r.hands.invoke(r.window, &button, Duration::from_secs(1));
            assert!(gone.is_ok());
        }
        let under = |id, role, name: &str| {
            let mut e = at(id, role, 0, 900);
            e.name = name.into();
            e.rect = Some(UiRect {
                left: 0,
                top: 100,
                right: 900,
                bottom: 700,
            });
            e
        };
        r.hands
            .add(under(50, UiRole::Document, "Страница"), UiScript::Done);
        r.hands.add(under(51, UiRole::Edit, field), UiScript::Done);
        r.hands.set_state(
            &[51],
            ElementState {
                enabled: true,
                value: typed.map(Into::into),
                ..ElementState::default()
            },
        );
        let origin = if owner {
            Origin::OWNER_VOICE
        } else {
            Origin::Model {
                foreign_seen: false,
            }
        };
        let close = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::WebTab {
                op: WebTabOp::Close,
            },
            origin,
        };
        let out = r.ex.execute(&close, &CancelToken::new());
        assert_eq!(out.is_success(), goes, "{field} {typed:?} {owner} {out:?}");
    }
}

/// Мозг следующей строкой пишет в открытую вкладку, поэтому похожая или одна из нескольких ему не
/// открывается: текст лёг бы в чужой документ.
#[test]
fn the_brain_gets_only_the_tab_it_named() {
    let go = |query: &str, front: &str| {
        let r = rig(3, &[], 0, front);
        r.ex.desktop().set_title(r.window, "Страница - Chrome");
        for (id, title) in [
            (6, "Отчёт июнь"),
            (7, "Смета май"),
            (8, "Смета июнь"),
            (9, "Входящие (3) - Почта"),
        ] {
            let mut tab = at(id, UiRole::Tab, id * 200, 200);
            tab.name = title.into();
            r.hands.add(tab, UiScript::Done);
        }
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::WebTab {
                op: WebTabOp::Switch(Target::new(query)),
            },
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        let out = r.ex.execute(&req, &CancelToken::new());
        let told = match r.ex.take_detail() {
            Some(Detail::Aside(names)) => names.expose().to_owned(),
            _ => String::new(),
        };
        (out, told)
    };
    // Промах приносит мозгу названия открытых, похожие первыми, а личные вкладки не называет.
    let (out, told) = go("отчёт май", "chrome.exe");
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    let first = told.strip_prefix("открыты вкладки: ").unwrap_or_default();
    assert!(first.starts_with("Отчёт июнь; Смета май"), "{told}");
    assert!(!told.contains("Почта"), "{told}");
    let (out, told) = go("смета", "chrome.exe");
    assert_eq!(out, ActionOutcome::Ambiguous { candidates: 2 });
    assert!(told.contains("Смета май; Смета июнь"), "{told}");
    let (out, told) = go("смету май", "chrome.exe");
    assert!(out.is_success() && told.is_empty(), "{out:?} {told}");
}

/// Кнопка самого браузера, сделанная страницей, стоит в полосе и страницей сайта не считается.
#[test]
fn a_small_page_among_the_browser_buttons_does_not_hide_the_strip() {
    let r = rig(3, &[], 0, "chrome.exe");
    for (id, top, bottom) in [(50, 5, 25), (51, 90, 1000)] {
        let mut page = at(id, UiRole::Document, 1500, 200);
        page.rect = Some(UiRect {
            left: 1500,
            top,
            right: 1700,
            bottom,
        });
        r.hands.add(page, UiScript::Done);
    }
    assert!(r.run(WebTabOp::Close).0.is_success());
    assert_eq!(r.left(), [1, 2, 4, 5]);
}

/// Вкладки сбоку: открыть можно, а чья рядом кнопка, не видно, поэтому не закрываем.
#[test]
fn tabs_beside_the_page_are_opened_and_never_closed() {
    let r = rig(3, &[], 0, "chrome.exe");
    let mut page = at(50, UiRole::Document, 0, 2000);
    page.rect = Some(UiRect {
        left: 0,
        top: 0,
        right: 2000,
        bottom: 1000,
    });
    r.hands.add(page, UiScript::Done);
    let mut side = at(9, UiRole::Tab, -200, 200);
    side.name = "Отпуск".into();
    r.hands.add(side, UiScript::Done);
    assert!(!r.run(WebTabOp::Close).0.is_success());
    let go = WebTabOp::Switch(Target::new("отпуск"));
    assert!(r.run(go).0.is_success());
    assert!(r.open(9));
    assert_eq!(r.left().len(), 6);
}

/// Спящая страница называет место от самого верха окна, а вкладки браузер отдаёт вне её.
#[test]
fn a_sleeping_page_that_claims_the_whole_window_does_not_hide_the_strip() {
    let tab_over = |r: &Rig| {
        let mut page = at(50, UiRole::Document, 0, 2000);
        page.rect = Some(UiRect {
            left: 0,
            top: 0,
            right: 2000,
            bottom: 1000,
        });
        r.hands.add(page, UiScript::Done);
        let all = r.hands.find(r.window, &UiQuery::new("", None));
        for el in all.unwrap_or_default() {
            r.hands.set_over(&el.runtime_id);
        }
    };
    let r = rig(3, &[], 0, "chrome.exe");
    tab_over(&r);
    assert!(r.run(WebTabOp::Switch(Target::new("2"))).0.is_success());
    assert!(r.open(2));
    assert!(r.run(WebTabOp::Close).0.is_success());
    assert_eq!(r.left(), [1, 3, 4, 5]);
}

/// Браузер, который своих вкладок не называет: видно только заголовок окна, а вкладки меняют клавиши.
struct Deaf {
    clock: ManualClock,
    desk: &'static FakeDesktop,
    hands: Arc<FakeUiHands>,
    window: WindowRef,
    tabs: &'static [&'static str],
}

impl Deaf {
    /// Оставшиеся вкладки и какая открыта.
    fn now(&self) -> (Vec<&'static str>, usize) {
        let (mut tabs, mut at) = (self.tabs.to_vec(), 0);
        for key in self.hands.sent_keys() {
            let n = tabs.len();
            at = match &*key {
                "ctrl+pagedown" => (at + 1) % n,
                "ctrl+pageup" => (at + n - 1) % n,
                "ctrl+9" => n - 1,
                "ctrl+w" => {
                    tabs.remove(at);
                    at.min(n.saturating_sub(2))
                }
                key => key[5..].parse::<usize>().map_or(at, |n| n - 1),
            };
        }
        (tabs, at)
    }

    fn at(&self) -> usize {
        self.now().1
    }
}

impl Clock for Deaf {
    fn now(&self) -> Duration {
        self.clock.now()
    }
    fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
        let (tabs, at) = Self::now(self);
        let title = format!("{} - Google Chrome", tabs[at]);
        self.desk.set_title(self.window, &title);
    }
}

#[test]
fn without_a_strip_the_keys_walk_and_the_title_tells_where() {
    const TABS: &[&str] = &[
        "Новая вкладка",
        "Новая вкладка",
        "Смета май",
        "Отчёт",
        "Смета июнь",
    ];
    // Пустых вкладок подряд бывает много: это ещё не весь круг.
    const NEW: &[&str] = &[
        "Почта",
        "Новая вкладка",
        "Новая вкладка",
        "Новая вкладка",
        "Новая вкладка",
        "Отчёт",
    ];
    let brain = Origin::Model {
        foreign_seen: false,
    };
    let owner = Origin::OWNER_VOICE;
    for (tabs, query, origin, there, ok) in [
        (TABS, "отчёт", owner, 3, true),
        (TABS, "2", owner, 1, false),
        (TABS, "3", owner, 2, true),
        (TABS, "last", owner, 4, true),
        (TABS, "рецепт", owner, 0, false),
        (TABS, "отчёт", brain, 3, true),
        (TABS, "смета", brain, 0, false),
        (&["Отчёт"], "рецепт", owner, 0, false),
        (NEW, "отчёт", owner, 5, true),
        (NEW, "рецепт", owner, 0, false),
        (&["Новая вкладка"; 5], "рецепт", owner, 0, false),
    ] {
        let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
        let window = desk.add_window(AppId::new("web").unwrap_or_else(|| unreachable!()));
        desk.set_exe(window, "chrome.exe");
        desk.set_foreground(window);
        let title = format!("{} - Google Chrome", tabs[0]);
        desk.set_title(window, &title);
        let hands = Arc::new(FakeUiHands::new());
        hands.allow_keys();
        let see = || Deaf {
            clock: ManualClock::new(),
            desk,
            hands: Arc::clone(&hands),
            window,
            tabs,
        };
        let ex = Executor::new(desk, see(), MemoryIntentLog::new(), ExecConfig::default())
            .with_hands(Arc::<FakeUiHands>::clone(&hands));
        let act = |op, origin| {
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::WebTab { op },
                origin,
            };
            ex.execute(&req, &CancelToken::new())
        };
        let out = act(WebTabOp::Switch(Target::new(query)), origin);
        assert_eq!(
            (see().at(), out.is_success()),
            (there, ok),
            "{query} {out:?}"
        );
        // И назвать можно хотя бы открытую.
        assert!(act(WebTabOp::List, owner).is_success());
    }
}

/// Видео во весь экран: полосы нет, а открытую вкладку называет заголовок окна.
#[test]
fn without_a_strip_only_the_open_tab_is_closed() {
    const TWO: &[&str] = &["Кот - YouTube", "Почта"];
    const ONE: &[&str] = &["Кот - YouTube"];
    let brain = Origin::Model {
        foreign_seen: false,
    };
    let owner = Origin::OWNER_VOICE;
    let site = |names: &str| WebTabOp::CloseSite(Target::new(names));
    let all = |names: &str| WebTabOp::CloseAll(Target::new(names));
    // Чьё дело, впереди ли браузер; закрыта ли вкладка.
    for (tabs, op, origin, front, closed) in [
        (TWO, WebTabOp::Close, owner, true, true),
        (TWO, WebTabOp::Close, brain, true, true),
        (TWO, site("ютуб,youtube"), owner, true, true),
        (TWO, site("ютуб,youtube"), owner, false, true),
        (TWO, all("youtube"), owner, false, true),
        (TWO, site("почта"), owner, false, false),
        // Последняя закрылась бы вместе с окном, а набрано ли что на странице, не видно.
        (ONE, WebTabOp::Close, owner, true, false),
        (ONE, WebTabOp::Close, brain, true, false),
        (ONE, all("youtube"), owner, true, false),
    ] {
        let id = |n: &str| AppId::new(n).unwrap_or_else(|| unreachable!());
        let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
        let window = desk.add_window(id("chrome"));
        desk.set_exe(window, "chrome.exe");
        desk.set_title(window, &format!("{} - Google Chrome", tabs[0]));
        let other = desk.add_window(id("notepad"));
        let ahead = if front { window } else { other };
        desk.set_foreground(ahead);
        let hands = Arc::new(FakeUiHands::new());
        hands.allow_keys();
        let see = || Deaf {
            clock: ManualClock::new(),
            desk,
            hands: Arc::clone(&hands),
            window,
            tabs,
        };
        let ex = Executor::new(desk, see(), MemoryIntentLog::new(), ExecConfig::default())
            .with_hands(Arc::<FakeUiHands>::clone(&hands));
        let said = format!("{op:?} {origin:?} {front}");
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::WebTab { op },
            origin,
        };
        let out = ex.execute(&req, &CancelToken::new());
        assert_eq!(out.is_success(), closed, "{said}: {out:?}");
        let left = if closed { &tabs[1..] } else { tabs };
        assert_eq!(Deaf::now(&see()), (left.to_vec(), 0), "{said}");
        assert_eq!(desk.foreground(), Ok(Some(ahead)), "{said}");
        if out == ActionOutcome::Failed(FailReason::NotFound) {
            let blind = matches!(ex.take_detail(), Some(Detail::Tabs(r)) if r.blind);
            assert!(blind, "{said}: видны были не все вкладки");
        }
    }
}

/// Только что открытый браузер первый раз отвечает без вкладок.
#[test]
fn a_strip_that_comes_late_is_waited_for() {
    for op in [WebTabOp::Close, WebTabOp::Switch(Target::new("2"))] {
        let r = rig(3, &[], 0, "chrome.exe");
        let all = r.hands.find(r.window, &UiQuery::new("", None));
        let late = FakeUiHands::new();
        late.allow_keys();
        for el in all.unwrap_or_default() {
            let id = el.runtime_id[0];
            late.add_late(4, el, UiScript::Removes(id - 100));
        }
        late.set_state(
            &[3],
            ElementState {
                enabled: true,
                selected: Some(true),
                ..ElementState::default()
            },
        );
        let late = Arc::new(late);
        let r = Rig {
            ex: r.ex.with_hands(Arc::<FakeUiHands>::clone(&late)),
            hands: late,
            window: r.window,
        };
        assert!(r.run(op).0.is_success());
        assert_eq!(r.hands.sent_keys().len(), 0);
    }
}

/// Спящее частное окно первый раз отвечает без кнопок: его вкладки всё равно не называются.
#[test]
fn a_private_window_that_wakes_late_is_not_named() {
    let r = rig(3, &[], 0, "chrome.exe");
    let late = FakeUiHands::new();
    let mut mark = at(90, UiRole::Button, 1800, 40);
    mark.name = "Инкогнито".into();
    late.add_late(4, mark, UiScript::Done);
    let all = r.hands.find(r.window, &UiQuery::new("", None));
    for el in all.unwrap_or_default() {
        late.add_late(4, el, UiScript::Done);
    }
    let late = Arc::new(late);
    let r = Rig {
        ex: r.ex.with_hands(Arc::<FakeUiHands>::clone(&late)),
        hands: late,
        window: r.window,
    };
    r.ex.desktop()
        .set_title(r.window, "Подарок - Google Chrome");
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::WebTab { op: WebTabOp::List },
        origin: Origin::OWNER_VOICE,
    };
    r.ex.execute(&req, &CancelToken::new());
    // Открыто только частное окно: называть нечего.
    let named = matches!(r.ex.take_detail(), Some(Detail::TabList(_)));
    assert!(!named);
}
