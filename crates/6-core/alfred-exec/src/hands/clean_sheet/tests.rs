//! Новый текст не ложится в запись, которая уже была открыта.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, NewSheet};
use alfred_domain::{
    ActionId, ActionKind, ActionRequest, AppCmd, AppId, Channel, Origin, Reversibility, Target,
    TextEdit, TurnId,
};

use super::*;
use crate::{ExecConfig, ManualClock, MemoryIntentLog};

const OLD: &str = "Пароль от дачи\nКупить хлеб";

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

struct Stand {
    ex: Exec,
    desk: FakeDesktop,
    hands: Arc<FakeUiHands>,
    window: WindowRef,
    steps: u64,
}

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap()
}

impl Stand {
    /// Программа `name` открыта позади другой, в ней `text`; хозяин начал просьбу.
    fn with(name: &str, text: &str) -> Self {
        let desk = FakeDesktop::new();
        let window = desk.add_window(app(name));
        desk.set_title(window, "дача.txt – Блокнот")
            .set_foreground(desk.add_window(app("excel")));
        let hands = Arc::new(FakeUiHands::new());
        hands
            .set_field(desk.clone(), window, text)
            .set_focused_element("Текстовый редактор", UiRole::Document)
            .allow_keys();
        let (clock, log) = (ManualClock::new(), MemoryIntentLog::new());
        let ex = Executor::new(desk.clone(), clock, log, ExecConfig::default());
        let ex = ex.with_hands(Arc::<FakeUiHands>::clone(&hands));
        ex.turn_events(true);
        Self {
            ex,
            desk,
            hands,
            window,
            steps: 0,
        }
    }

    fn step(&mut self, kind: ActionKind) -> ActionOutcome {
        self.steps += 1;
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let req = ActionRequest {
            id: ActionId::new(self.steps),
            turn: TurnId::new(1),
            kind,
            origin,
        };
        self.ex.execute(&req, &CancelToken::new())
    }

    fn open(&mut self, name: &str) {
        let out = self.step(ActionKind::OpenApp { app: app(name) });
        assert!(out.is_success(), "{out:?}");
    }

    fn write(&mut self, text: &str) -> ActionOutcome {
        let text = Target::new(text);
        self.step(ActionKind::TypeText { text })
    }

    fn text(&self, window: WindowRef) -> String {
        let field = self.hands.field_text(window, READ).unwrap();
        field.text.into()
    }

    /// Сколько раз просили новый лист.
    fn asked(&self) -> usize {
        let keys = self.hands.sent_keys();
        keys.iter().filter(|k| &***k == "ctrl+n").count()
    }

    fn told(&self) -> bool {
        matches!(self.ex.take_detail(), Some(Detail::NewSheet))
    }
}

#[test]
fn new_text_goes_to_a_new_sheet_and_the_old_one_stays() {
    let mut s = Stand::with("notepad", OLD);
    s.open("notepad");
    // Ширина окна и чтение места набора не меняют.
    s.step(ActionKind::MaximizeApp {
        app: app("notepad"),
    });
    assert!(s.write("список гостей").is_success());
    assert!(s.told());
    assert_eq!(s.text(s.window), "список гостей");
    assert_eq!(s.hands.sheets_behind(), [OLD]);
    // Дальше та же просьба пишет туда же.
    assert!(s.write(": Аня").is_success());
    assert!(!s.told());
    assert_eq!(s.text(s.window), "список гостей: Аня");
    assert_eq!(s.asked(), 1);
}

/// Пустой лист, строка поиска, чужая переписка, браузер, окно, в которое сама просьба уже нажала:
/// везде как раньше, где стоит курсор.
#[test]
fn everywhere_else_the_text_goes_where_the_cursor_is() {
    let typed_there = |mut s: Stand, name: &str, was: &str, before: &[ActionKind]| {
        s.open(name);
        for kind in before {
            s.step(kind.clone());
        }
        assert!(s.write("привет").is_success(), "{name} {before:?}");
        assert_eq!(s.text(s.window), format!("{was}привет"), "{name}");
        assert_eq!((s.asked(), s.told()), (0, false), "{name} {before:?}");
    };
    typed_there(Stand::with("notepad", " \n"), "notepad", " \n", &[]);
    typed_there(Stand::with("telegram", OLD), "telegram", OLD, &[]);
    typed_there(Stand::with("chrome", OLD), "chrome", OLD, &[]);
    let focus = [ActionKind::FocusApp {
        app: app("notepad"),
    }];
    typed_there(Stand::with("notepad", OLD), "notepad", OLD, &focus);
    let electron = Stand::with("notepad", OLD);
    electron
        .desk
        .set_class(electron.window, "Chrome_WidgetWin_1");
    typed_there(electron, "notepad", OLD, &[]);
    let search = Stand::with("notepad", "хлеб");
    search.hands.set_focused_element("Найти", UiRole::Edit);
    typed_there(search, "notepad", "хлеб", &[]);
}

/// «Допиши туда»: конец прежнего текста, а не новый лист.
#[test]
fn adding_to_the_end_still_adds_to_the_old_text() {
    let mut s = Stand::with("notepad", OLD);
    s.open("notepad");
    let edit = Box::new(TextEdit::at_the_end("молоко"));
    assert!(s.step(ActionKind::EditText { edit }).is_success());
    assert_eq!(s.text(s.window), format!("{OLD}\nмолоко"));
    assert_eq!(s.asked(), 0);
}

/// Нового листа нет: в прежний текст не ложится ничего, и со второй попытки тоже.
#[test]
fn without_a_new_sheet_the_old_text_is_not_touched() {
    for new in [NewSheet::Nothing, NewSheet::Asks] {
        let mut s = Stand::with("notepad", OLD);
        s.hands.on_new_sheet(new);
        s.open("notepad");
        for _ in 0..2 {
            assert_eq!(s.write("привет"), taken(), "{new:?}");
            assert_eq!(s.hands.dialog_in_focus(), Ok(None), "вопрос отменён");
        }
        assert_eq!(s.text(s.window), OLD);
        assert!(s.hands.sheets_behind().is_empty() && !s.told());
    }
}

/// Word даёт новому документу своё окно: дальше дело идёт в нём.
#[test]
fn a_new_document_in_its_own_window_is_ours() {
    let mut s = Stand::with("word", OLD);
    s.hands.on_new_sheet(NewSheet::Window);
    s.open("word");
    for text in ["раз", " два"] {
        let out = s.write(text);
        assert!(out.is_success(), "{text}: {out:?}");
        // Хозяин щёлкнул в новом документе: он уже наш, а не открытый щелчком.
        s.desk.owner_touches(0, 1);
    }
    let new = s.desk.foreground().unwrap().unwrap();
    assert_ne!(new, s.window);
    assert_eq!(s.text(new), "раз два");
    assert_eq!(s.hands.sheets_behind(), [OLD]);
}

/// Длинную запись целиком не прочитать, но она есть.
#[test]
fn a_note_too_long_to_read_is_still_a_note() {
    let mut s = Stand::with("notepad", OLD);
    s.hands.field_too_long();
    s.open("notepad");
    assert!(s.write("привет").is_success());
    assert_eq!(s.text(s.window), "привет");
    assert_eq!(s.hands.sheets_behind(), [OLD]);
}

/// Набор оборвался на новом листе: вторая попытка идёт на него же, а не на третий.
#[test]
fn a_typing_that_broke_off_goes_on_at_the_same_sheet() {
    let mut s = Stand::with("notepad", OLD);
    s.open("notepad");
    s.desk.fail_typing();
    assert!(!s.write("список гостей").is_success());
    s.hands.rewrite_field("список");
    s.write(" гостей");
    assert_eq!(s.asked(), 1);
}

/// Только что запущенный Блокнот возвращает прежние вкладки чуть позже самого окна.
#[test]
fn a_note_that_comes_back_after_the_launch_is_seen() {
    let mut s = Stand::with("excel", "");
    s.desk
        .install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    s.open("notepad");
    let window = s.desk.find_app(&app("notepad")).unwrap()[0];
    s.desk.set_foreground(window);
    s.hands
        .set_field(s.desk.clone(), window, "")
        .field_comes_after(1, OLD);
    assert!(s.write("привет").is_success());
    assert_eq!(s.text(window), "привет");
    assert_eq!(s.hands.sheets_behind(), [OLD]);
}

/// Начало просьбы сделал код, а печатает мозг: просьба та же. Следующая просьба уже другая.
#[test]
fn the_rest_of_the_same_request_remembers_the_opening() {
    for (same, asked) in [(true, 1), (false, 0)] {
        let mut s = Stand::with("notepad", OLD);
        s.open("notepad");
        s.ex.turn_events(false);
        if same {
            s.ex.same_request();
        }
        s.ex.begin_round(true);
        assert!(s.write("привет").is_success());
        assert_eq!(s.asked(), asked, "та же просьба: {same}");
        s.ex.end_rounds();
    }
    // Остаток у просьбы один: дальше «напиши» снова пишет туда, где стоит курсор.
    let mut s = Stand::with("notepad", OLD);
    s.open("notepad");
    s.ex.turn_events(false);
    s.ex.same_request();
    s.ex.begin_round(true);
    s.ex.end_rounds();
    s.ex.turn_events(true);
    assert!(s.write("привет").is_success());
    assert_eq!(s.asked(), 0);
}

/// «Открой блокнот и вставь»: скопированное тоже новый текст.
#[test]
fn a_paste_takes_a_new_sheet_too() {
    let mut s = Stand::with("notepad", OLD);
    s.open("notepad");
    let cmd = AppCmd {
        app: None,
        command: "paste".into(),
        arg: None,
        risk: Reversibility::Reversible,
    };
    let out = s.step(ActionKind::AppCommand { cmd: Box::new(cmd) });
    assert!(out.is_success(), "{out:?}");
    assert_eq!(s.hands.sent_keys(), ["ctrl+n".into(), "ctrl+v".into()]);
    assert!(s.told());
}
