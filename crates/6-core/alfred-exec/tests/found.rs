//! Поиск и его результаты в браузере хозяина.

use std::sync::Arc;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, OpenText, UiElement, UiRect, UiRole, UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, ResultPick,
    TableOp, Target, TurnId, WebAppOp, WebEngine,
};
use alfred_exec::{
    Answer, CancelToken, Detail, ExecConfig, Executor, FakeWeb, ManualClock, MemoryIntentLog,
};

struct Rig {
    ex: Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>,
    hands: Arc<FakeUiHands>,
    web: Arc<FakeWeb>,
}

/// Впереди браузер хозяина с этим адресом и ссылками.
fn rig(address: &str, links: &[(&str, &str)]) -> Rig {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("front").unwrap_or_else(|| unreachable!()));
    desk.set_exe(window, "chrome.exe");
    desk.set_title(window, "Поиск");
    desk.set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    let add = |id: i32, name: &str, role, value: &str| {
        let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
        e.rect = Some(UiRect {
            left: 0,
            top: 100 * id,
            right: 900,
            // Ссылки лежат внутри страницы.
            bottom: if id == 1 { 900 } else { 100 * id + 80 },
        });
        hands.add(e, UiScript::Done);
        let value = Some(value.into());
        hands.set_state(
            &[id],
            ElementState {
                value,
                ..ElementState::default()
            },
        );
    };
    add(1, "Поиск", UiRole::Document, address);
    for (id, (name, href)) in (2..).zip(links) {
        add(id, name, UiRole::Hyperlink, href);
    }
    let text = "Войти Анна\nРецепт блинов\nТри яйца и мука.\nБлины бабушки\nНа кефире.";
    hands.set_open_text(
        window,
        OpenText {
            text: text.into(),
            selected: false,
            cut: false,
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
    Rig { ex, hands, web }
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
    fn search(&self) -> Option<Detail> {
        let out = self.run(ActionKind::WebSearch {
            engine: WebEngine::Google,
            query: Target::new("блины рецепт"),
        });
        assert!(out.is_success(), "{out:?}");
        self.ex.take_detail()
    }
}

const PAGE: &str = "https://www.google.com/search?q=%D0%B1%D0%BB%D0%B8%D0%BD%D1%8B+%D1%80%D0%B5%D1%86%D0%B5%D0%BF%D1%82&hl=ru";
const LINKS: [(&str, &str); 4] = [
    ("Картинки", "https://www.google.com/search?q=x&tbm=isch"),
    ("Рецепт блинов eda.example", "https://eda.example/blini"),
    ("Блины бабушки dom.example", "https://dom.example/b"),
    ("Блины за час hour.example", "https://hour.example/"),
];

/// 24.12 мозг искал одно и то же дважды: выдача ему не возвращалась.
#[test]
fn the_brain_gets_what_the_owner_sees_and_a_choice_opens_at_the_owner() {
    let r = rig(PAGE, &LINKS);
    let Some(found @ Detail::Results(_)) = r.search() else {
        panic!("выдача не прочитана");
    };
    let Answer::Foreign(told) = found.answer() else {
        panic!("выдача это чужой текст");
    };
    let told = told.expose();
    assert!(told.contains("2) Блины бабушки"), "{told}");
    assert!(told.contains("Три яйца и мука."), "{told}");
    assert!(
        !told.contains("Анна") && !told.contains("Картинки"),
        "{told}"
    );
    let second = |n| ActionKind::OpenResult {
        pick: ResultPick::Nth(n),
    };
    assert!(r.run(second(2)).is_success());
    // Впереди уже другая страница: «открой третий» всё ещё о той выдаче.
    let value = Some("https://dom.example/b".into());
    r.hands.set_state(
        &[1],
        ElementState {
            value,
            ..ElementState::default()
        },
    );
    assert!(r.run(second(3)).is_success());
    assert_eq!(
        r.web.calls(),
        [
            "search google блины рецепт",
            "open https://dom.example/b",
            "open https://hour.example/"
        ]
    );
}

/// Прочитать не вышло: поиск открыт один раз, и мозг знает, что второй не нужен.
#[test]
fn an_unreadable_search_is_not_repeated() {
    for address in ["https://www.google.com/sorry/index", "https://eda.example/"] {
        let r = rig(address, &LINKS);
        let told = r.search().map(|d| d.answer());
        assert!(
            matches!(&told, Some(Answer::Local(t)) if t.contains("второй раз не ищи")),
            "{told:?}"
        );
        let out = r.run(ActionKind::OpenResult {
            pick: ResultPick::Nth(1),
        });
        assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
        assert_eq!(r.web.calls().len(), 1);
    }
}

/// Рабочий сайт в окне Альфреда остаётся на месте, только если страница названа. Таблица и форма без
/// имени это то, на что смотрит хозяин.
#[test]
fn work_without_a_named_page_goes_where_the_owner_looks() {
    let form = |page: &str| WebAppOp::Form {
        page: Target::new(page),
        fields: Box::default(),
        save: true,
    };
    for (op, stays) in [
        (form("Товары"), true),
        (form(""), false),
        (WebAppOp::Table(TableOp::Find(Target::new("Иванов"))), false),
    ] {
        let r = rig("https://other.example/list", &[]);
        let _ = r.run(ActionKind::WebApp { op: Box::new(op) });
        let calls = format!("{:?}", r.web.calls());
        assert!(calls.contains("work https://other.example/list"), "{calls}");
        assert_eq!(calls.contains("or stay"), stays, "{calls}");
    }
}
