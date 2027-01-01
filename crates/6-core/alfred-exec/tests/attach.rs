//! Файл хозяина в форму на странице его браузера.

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{
    DIALOG, ElementState, FakeDesktop, FakeUiHands, UiElement, UiOp, UiRect, UiRole, UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, Target, TurnId,
    WebAppOp, WindowRef,
};
use alfred_exec::{
    CancelToken, Clock, Detail, ExecConfig, Executor, FakeFiles, ManualClock, MemoryIntentLog,
    another_way,
};

const ADDRESS: i32 = 2;
const FIELD: i32 = 3;
const SUBMIT: i32 = 4;
const NAME: i32 = 21;
const OPEN: i32 = 22;
const CANCEL: i32 = 23;

/// Windows вокруг страницы: нажатое поле файла открывает окно выбора, а его «Открыть» закрывает.
struct Around {
    time: ManualClock,
    desk: &'static FakeDesktop,
    hands: Arc<FakeUiHands>,
    chooser: WindowRef,
    /// Страница показывает выбранный файл.
    shows: bool,
}

fn part(id: i32, name: &str, role: UiRole, top: i32) -> UiElement {
    let mut e = UiElement::new([id].into(), name, role, true);
    e.rect = Some(UiRect {
        left: 0,
        top,
        right: 900,
        bottom: if role == UiRole::Document {
            800
        } else {
            top + 30
        },
    });
    e
}

fn value(text: &str) -> ElementState {
    ElementState {
        value: Some(text.into()),
        ..ElementState::default()
    }
}

impl Clock for Around {
    fn now(&self) -> Duration {
        self.time.now()
    }
    fn sleep(&self, d: Duration) {
        self.time.sleep(d);
        let pressed = |id: i32| self.hands.invoked().iter().any(|i| **i == [id]);
        let done = pressed(OPEN) || pressed(CANCEL);
        let class = if pressed(FIELD) && !done {
            DIALOG
        } else {
            "gone"
        };
        self.desk.set_class(self.chooser, class);
        if pressed(OPEN) && self.shows {
            self.hands.set_state(&[FIELD], value("Сочинение.docx"));
        }
    }
}

/// Что вышло, подробность, что нажато и что вписано в окно выбора.
type Told = (ActionOutcome, Option<Detail>, Vec<i32>, Option<String>);

fn attach(url: &str, file: &str, place: &str, shows: bool) -> Told {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let app = || AppId::new("front").unwrap_or_else(|| unreachable!());
    let window = desk.add_window(app());
    let chooser = desk.add_sibling(window, app());
    desk.set_exe(window, "chrome.exe")
        .set_exe(chooser, "chrome.exe");
    desk.set_title(window, "Задание 5 - Google Chrome");
    desk.set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    for e in [
        part(1, "Задание 5", UiRole::Document, 100),
        part(ADDRESS, "Адресная строка", UiRole::Edit, 40),
        part(FIELD, "Работа", UiRole::Button, 200),
        part(SUBMIT, "Отправить", UiRole::Button, 300),
    ] {
        hands.add(e, UiScript::Done);
    }
    for (id, number, role) in [
        (NAME, "1148", UiRole::Edit),
        (OPEN, "1", UiRole::Button),
        (CANCEL, "2", UiRole::Button),
    ] {
        let mut e = part(id, "", role, 900);
        e.automation_id = number.into();
        hands.add(e, UiScript::Done);
    }
    hands.set_state(&[1], value(url));
    hands.set_state(&[ADDRESS], value(url));
    hands.set_state(&[FIELD], value("Файл не выбран"));
    let clock = Around {
        time: ManualClock::new(),
        desk,
        hands: Arc::clone(&hands),
        chooser,
        shows,
    };
    let files = FakeFiles::with_names(&["Сочинение.docx", "мои пароли.txt"]);
    let ex = Executor::new(desk, clock, MemoryIntentLog::new(), ExecConfig::default())
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_files(Arc::new(files));
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::WebApp {
            op: Box::new(WebAppOp::Attach {
                file: Target::new(file),
                place: Target::new(place),
            }),
        },
        origin: Origin::OWNER_VOICE,
    };
    let out = ex.execute(&req, &CancelToken::new());
    let pressed = hands.invoked().iter().map(|id| id[0]).collect();
    let put = hands.ops().into_iter().find_map(|(_, op)| match op {
        UiOp::SetValue(text) => Some(text.to_string()),
        _ => None,
    });
    (out, ex.take_detail(), pressed, put)
}

fn why(out: &ActionOutcome) -> &str {
    match out {
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => detail,
        _ => "",
    }
}

const HOMEWORK: &str = "https://school.example/tasks/5";

#[test]
fn a_file_goes_into_the_form_and_the_owner_sends_it() {
    let (out, detail, pressed, put) = attach(HOMEWORK, "сочинение", "", true);
    assert!(out.is_success(), "{out:?}");
    assert_eq!(detail, Some(Detail::Attached("Сочинение.docx".into())));
    assert_eq!(pressed, [FIELD, OPEN], "«Отправить» не нажато");
    assert_eq!(put.as_deref(), Some(r"C:\Дом\Сочинение.docx"));
    // Страница файла не показала: «приложил» не говорится, и второй раз он не прикладывается.
    let (out, ..) = attach(HOMEWORK, "сочинение", "", false);
    assert!(
        why(&out).contains("не вижу") && !another_way(why(&out)),
        "{out:?}"
    );
}

#[test]
fn what_is_closed_stays_untouched() {
    for (url, file, place) in [
        ("https://web.whatsapp.com/", "сочинение", ""),
        ("https://mail.google.com/mail/u/0/", "сочинение", ""),
        ("https://online.sberbank.ru/", "сочинение", ""),
        ("http://school.example/tasks/5", "сочинение", ""),
        (HOMEWORK, "пароли", ""),
        (HOMEWORK, "сочинение", "Отправить"),
    ] {
        let (out, _, pressed, put) = attach(url, file, place, true);
        assert!(
            !why(&out).is_empty() && !another_way(why(&out)),
            "{url} {out:?}"
        );
        assert!(pressed.is_empty() && put.is_none(), "{url} {place}");
    }
}
