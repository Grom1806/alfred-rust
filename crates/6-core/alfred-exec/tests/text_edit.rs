//! Правка куска открытого текста: блокнот на поддельном столе.

use std::sync::Arc;

use alfred_desktop::UiHands;
use alfred_desktop::{Desktop as _, FakeDesktop, FakeRoom, FakeUiHands};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppCmd, AppId, Channel, FailReason,
    NewFile, Origin, Proof, Reversibility, Target, TextEdit, TurnId,
};
use alfred_exec::{
    CancelToken, Detail, ExecConfig, Executor, FakeFiles, ManualClock, MemoryIntentLog,
};
use std::time::Duration;

const LIST: &str = "Молоко\nПозвонить врачу\nКупить хлеб\nКупить сыр";

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

fn setup(app: &str) -> (Exec, Arc<FakeUiHands>, impl Fn() -> String) {
    let desk = FakeDesktop::new();
    let window = desk.add_window(AppId::new(app).unwrap_or_else(|| unreachable!()));
    desk.set_title(window, "список.txt – Блокнот")
        .set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    hands.set_field(desk.clone(), window, LIST).allow_keys();
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    let field = Arc::clone(&hands);
    let text = move || {
        let read = field.field_text(window, Duration::ZERO);
        read.map_or_else(|e| e.to_string(), |f| f.text.into())
    };
    (ex, hands, text)
}

fn ask(ex: &Exec, id: u64, kind: ActionKind) -> ActionOutcome {
    let req = ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(id),
        kind,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    ex.execute(&req, &CancelToken::new())
}

fn edit(find: &str, with: &str, line: bool, nth: Option<u16>) -> ActionKind {
    ActionKind::EditText {
        edit: Box::new(TextEdit {
            find: Target::new(find),
            with: Target::new(with),
            line,
            nth,
        }),
    }
}

#[test]
fn a_line_goes_and_comes_back() {
    let (ex, _, text) = setup("notepad");
    let out = ask(&ex, 1, edit("врачу", "", true, None));
    assert!(out.is_success(), "{out:?}");
    assert_eq!(text(), "Молоко\nКупить хлеб\nКупить сыр");
    let out = ask(&ex, 2, ActionKind::UndoLast);
    assert!(out.is_success(), "{out:?}");
    assert_eq!(text(), LIST);
}

/// «Допиши в конец»: в только что открытом файле курсор стоит в начале, и набор разорвал бы первую
/// строку.
#[test]
fn new_lines_go_to_the_end_wherever_the_cursor_is() {
    let add = |text: &str| ActionKind::EditText {
        edit: Box::new(TextEdit::at_the_end(text)),
    };
    for (was, want) in [
        (
            LIST,
            "Молоко\nПозвонить врачу\nКупить хлеб\nКупить сыр\nчай\nсахар",
        ),
        ("Молоко\n", "Молоко\nчай\nсахар\n"),
        ("\n", "чай\nсахар\n"),
        ("", "чай\nсахар"),
        // Последняя строка только кончается теми же буквами.
        ("молочай\nсахар", "молочай\nсахар\nчай\nсахар"),
    ] {
        let (ex, hands, text) = setup("notepad");
        hands.rewrite_field(was);
        assert!(ask(&ex, 1, add("чай\nсахар")).is_success());
        assert_eq!(text(), want);
        // Мозг повторил строку: второй раз она не ложится.
        let again = ask(&ex, 2, add("чай\nсахар"));
        assert!(
            matches!(again, ActionOutcome::AlreadyDone { .. }),
            "{again:?}"
        );
        assert_eq!(text(), want);
        assert!(ask(&ex, 3, ActionKind::UndoLast).is_success());
        assert_eq!(text(), was);
    }
    let (ex, _, text) = setup("chrome");
    let out = ask(&ex, 1, add("чай"));
    let no_end = |detail: &str| detail == alfred_exec::NO_END;
    assert!(
        matches!(&out, ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if no_end(detail)),
        "{out:?}"
    );
    assert_eq!(text(), LIST);
}

#[test]
fn two_places_ask_which_one() {
    let (ex, _, text) = setup("notepad");
    let out = ask(&ex, 1, edit("купить", "взять", false, None));
    assert_eq!(out, ActionOutcome::Ambiguous { candidates: 2 });
    assert_eq!(text(), LIST);
    assert!(matches!(ex.take_detail(), Some(Detail::Aside(_))));
    assert!(ask(&ex, 2, edit("купить", "взять", false, Some(2))).is_success());
    assert_eq!(text(), "Молоко\nПозвонить врачу\nКупить хлеб\nВзять сыр");
}

/// «Поправь в файле список», а потом «верни как было»: прежним становится и сам файл. Но то, что
/// хозяин дописал после, в файл само не ложится.
#[test]
fn a_saved_edit_comes_back_in_the_file_too() {
    let save = || ActionKind::AppCommand {
        cmd: Box::new(AppCmd {
            app: None,
            command: "save".into(),
            arg: None,
            risk: Reversibility::Reversible,
        }),
    };
    for (saves, apart, added, again, proof) in [
        (true, false, "", 1, Proof::StateRead),
        // «Сохрани» отдельной просьбой: вернуть просят всё ту же правку.
        (true, true, "", 1, Proof::StateRead),
        (false, false, "", 0, Proof::StateRead),
        (true, false, "\nЕщё своё", 0, Proof::PartBack),
        (true, true, "\nЕщё своё", 0, Proof::PartBack),
    ] {
        let (ex, hands, text) = setup("notepad");
        assert!(ask(&ex, 1, edit("врачу", "маме", false, None)).is_success());
        if apart {
            ex.new_request();
        }
        if saves {
            ask(&ex, 2, save());
        }
        hands.rewrite_field(&format!("{}{added}", text()));
        let before = hands.sent_keys().len();
        let out = ask(&ex, 3, ActionKind::UndoLast);
        let said = matches!(&out, ActionOutcome::Done { evidence } if evidence.proof == proof);
        assert!(said, "{saves} {apart} {added}: {out:?}");
        assert_eq!(text(), format!("{LIST}{added}"));
        let sent = hands.sent_keys();
        let to_file = sent[before..].iter().filter(|key| &***key == "ctrl+s");
        assert_eq!(to_file.count(), again, "{sent:?}");
    }
}

#[test]
fn undo_keeps_what_the_owner_wrote_since() {
    let (ex, hands, text) = setup("notepad");
    assert!(ask(&ex, 1, edit("врачу", "маме", false, None)).is_success());
    hands.rewrite_field("Другое");
    let out = ask(&ex, 2, ActionKind::UndoLast);
    assert!(matches!(out, ActionOutcome::Failed(_)), "{out:?}");
    assert_eq!(text(), "Другое");
}

#[test]
fn a_page_in_a_browser_is_left_alone() {
    let (ex, _, text) = setup("chrome");
    let out = ask(&ex, 1, edit("врачу", "", true, None));
    assert!(
        matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
        "{out:?}"
    );
    assert_eq!(text(), LIST);
}

/// Честный стол, на котором меряют мозг: его Блокнот правится так же, и дальше в нём пишут там же.
#[test]
fn the_bench_notepad_changes_too() {
    let desk = FakeDesktop::new();
    let window = desk.add_window(AppId::new("notepad").unwrap_or_else(|| unreachable!()));
    desk.set_foreground(window);
    let room = Arc::new(FakeRoom::new(desk.clone()));
    room.put_sheet(window, "список.txt", LIST, true);
    let clock = ManualClock::new();
    let ex = Executor::new(desk, clock, MemoryIntentLog::new(), ExecConfig::default())
        .with_hands(Arc::<FakeRoom>::clone(&room));
    let text = || room.sheet_text(window).unwrap_or_default();
    assert!(ask(&ex, 1, edit("врачу", "", true, None)).is_success());
    assert_eq!(text(), "Молоко\nКупить хлеб\nКупить сыр");
    assert!(ask(&ex, 2, edit("молоко", "творог", false, None)).is_success());
    assert_eq!(text(), "Творог\nКупить хлеб\nКупить сыр");
    assert!(ask(&ex, 3, ActionKind::UndoLast).is_success());
    assert_eq!(text(), "Молоко\nКупить хлеб\nКупить сыр");
}

/// «Сохрани это в папку биология»: текст переписывает код, а не мозг (проба 25.12).
#[test]
fn the_whole_open_text_goes_into_a_new_file_as_it_is() {
    let save = || ActionKind::WriteFile {
        file: Box::new(NewFile {
            name: Target::new("пчёлы"),
            folder: Target::new("загрузки"),
            text: Target::new(NewFile::OPEN),
        }),
    };
    for (app, saved) in [("notepad", true), ("chrome", false)] {
        let files = Arc::new(FakeFiles::with_names(&[]));
        let (ex, _, _) = setup(app);
        let ex = ex.with_files(Arc::<FakeFiles>::clone(&files));
        let out = ask(&ex, 1, save());
        assert_eq!(out.is_success(), saved, "{app}: {out:?}");
        let wrote = files.calls().iter().any(|c| c.ends_with(LIST));
        assert_eq!(wrote, saved, "{app}: {:?}", files.calls());
    }
}

/// «Сохрани это в ту папку под следующим номером»: ради номера дело открыло папку, и впереди встала
/// она, а «это» осталось там, где хозяин просил (25.12, настоящий Claude). Поиск папки не текст.
#[test]
fn this_is_the_text_he_asked_about_though_a_folder_came_in_front() {
    for (asked_in, saved) in [("notepad", true), ("chrome", false), ("explorer", false)] {
        let files = Arc::new(FakeFiles::with_names(&[]));
        let (ex, _, _) = setup(asked_in);
        let ex = ex.with_files(Arc::<FakeFiles>::clone(&files));
        let _ = ex.stood(ex.desktop().foreground().unwrap_or(None));
        let folder = ex
            .desktop()
            .add_window(AppId::new("explorer").unwrap_or_else(|| unreachable!()));
        ex.desktop().set_foreground(folder);
        let kind = ActionKind::WriteFile {
            file: Box::new(NewFile {
                name: Target::new("тур 3"),
                folder: Target::new("викторина"),
                text: Target::new(NewFile::OPEN),
            }),
        };
        let out = ask(&ex, 1, kind);
        assert_eq!(out.is_success(), saved, "{asked_in}: {out:?}");
        let calls = files.calls();
        let wrote = calls.iter().any(|c| c.ends_with(LIST));
        assert_eq!(
            (wrote, calls.len()),
            (saved, usize::from(saved)),
            "{calls:?}"
        );
    }
}
