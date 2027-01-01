#![allow(clippy::assert_is_empty)]

//! Команды программ из пакетов: клавиши, палитра, аргумент, доказательство, отказы.

use std::path::PathBuf;
use std::sync::Arc;

use alfred_app_maps::{AppMap, MapNode, MapStore};
use alfred_desktop::{Desktop, FakeDesktop, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppCmd, AppId, Channel, FailReason, Origin,
    PlanKey, Proof, Target, TurnId, WebScroll, WindowRef,
};
use alfred_exec::{
    CancelToken, ExecConfig, Executor, GAME, IntentLog, ManualClock, MemoryIntentLog,
};

type Exec = Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn req(app: Option<&str>, command: &str, arg: Option<&str>) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::AppCommand {
            cmd: Box::new(AppCmd {
                app: app.map(Into::into),
                command: command.into(),
                arg: arg.map(Target::new),
                risk: alfred_domain::Reversibility::default(),
            }),
        },
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

/// Окно с исполняемым файлом `exe` впереди.
fn setup(exe: &str, keys: bool) -> (Exec, Arc<FakeUiHands>, WindowRef, &'static FakeDesktop) {
    let d: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let w = d.add_window(app("some-app"));
    d.set_foreground(w);
    d.set_exe(w, exe);
    let hands = Arc::new(FakeUiHands::new());
    if keys {
        hands.allow_keys();
    }
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    (ex, hands, w, d)
}

fn run(ex: &Exec, r: &ActionRequest) -> ActionOutcome {
    ex.execute(r, &CancelToken::new())
}

fn proof(o: &ActionOutcome) -> Option<Proof> {
    match o {
        ActionOutcome::Done { evidence } => Some(evidence.proof),
        _ => None,
    }
}

#[test]
fn hotkey_command_is_sent_with_the_sent_proof() {
    let (ex, hands, _w, _d) = setup("Code.exe", true);
    let out = run(&ex, &req(Some("vscode"), "toggle_terminal", None));
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    assert_eq!(hands.sent_keys(), vec!["ctrl+backtick".into()]);
}

#[test]
fn go_line_sends_keys_types_the_number_and_confirms() {
    let (ex, hands, _w, d) = setup("code.exe", true);
    let out = run(&ex, &req(None, "go_line", Some("120")));
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    assert_eq!(hands.sent_keys(), vec!["ctrl+g".into(), "enter".into()]);
    assert_eq!(d.typed(), vec!["120".into()]);
}

#[test]
fn a_bad_argument_sends_nothing() {
    let (ex, hands, _w, d) = setup("code.exe", true);
    for arg in [Some("12; rm"), None, Some("")] {
        let out = run(&ex, &req(None, "go_line", arg));
        assert!(
            matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
            "{out:?}"
        );
    }
    assert!(hands.sent_keys().is_empty() && d.typed().is_empty());
}

#[test]
fn palette_command_opens_types_the_title_and_confirms() {
    let (ex, hands, _w, d) = setup("code.exe", true);
    let out = run(&ex, &req(None, "reload_window", None));
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    assert_eq!(
        hands.sent_keys(),
        vec!["ctrl+shift+p".into(), "enter".into()]
    );
    assert_eq!(d.typed(), vec!["Developer: Reload Window".into()]);
}

#[test]
fn video_command_uses_a_bare_key_and_cursor_inherits_vs_code() {
    let (ex, hands, _w, _d) = setup("Adobe Premiere Pro.exe", true);
    assert!(proof(&run(&ex, &req(None, "play_pause", None))).is_some());
    assert!(proof(&run(&ex, &req(Some("premiere"), "cut_here", None))).is_some());
    assert_eq!(hands.sent_keys(), vec!["space".into(), "ctrl+k".into()]);
    let (ex, hands, _w, _d) = setup("cursor.exe", true);
    // Клавиша ушла, перемены нет: не «готово».
    assert_eq!(run(&ex, &req(None, "save", None)), ActionOutcome::Unknown);
    assert_eq!(hands.sent_keys(), vec!["ctrl+s".into()]);
}

#[test]
fn export_only_opens_the_dialog_and_never_confirms_it() {
    use std::time::Duration;
    // Диалог появляется уже после горячей клавиши (первая пауза опроса), а не стоит заранее.
    struct Opens<'a> {
        d: &'a FakeDesktop,
        w: WindowRef,
        clock: ManualClock,
    }
    impl alfred_exec::Clock for Opens<'_> {
        fn now(&self) -> Duration {
            self.clock.now()
        }
        fn sleep(&self, d: Duration) {
            self.clock.sleep(d);
            if self.d.dialogs_of(self.w.pid).is_ok_and(|v| v.is_empty()) {
                self.d.add_dialog(self.w);
            }
        }
    }
    let (_, hands, w, d) = setup("Adobe Premiere Pro.exe", true);
    let ex = Executor::new(
        d,
        Opens {
            d,
            w,
            clock: ManualClock::new(),
        },
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(hands.clone());
    let out = ex.execute(&req(None, "export_dialog", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::DialogOpened), "{out:?}");
    assert_eq!(hands.sent_keys(), vec!["ctrl+m".into()]);
}

#[test]
fn a_program_without_a_pack_uses_the_generic_one_and_unknown_commands_fail() {
    let (ex, hands, _w, _d) = setup("whatever.exe", true);
    // Клавиша ушла, перемены нет: не «готово».
    assert_eq!(run(&ex, &req(None, "save", None)), ActionOutcome::Unknown);
    assert_eq!(hands.sent_keys(), vec!["ctrl+s".into()]);
    let out = run(&ex, &req(None, "cut_here", None));
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
}

#[test]
fn the_brain_sends_no_commands_to_a_console_and_no_file_edits_to_explorer() {
    let by_brain = |command| ActionRequest {
        origin: Origin::Model {
            foreign_seen: false,
        },
        ..req(None, command, None)
    };
    for (exe, command) in [
        ("WindowsTerminal.exe", "copy"),
        ("cmd.exe", "paste"),
        ("explorer.exe", "undo"),
        ("explorer.exe", "paste"),
    ] {
        let (ex, hands, _w, _d) = setup(exe, true);
        let out = run(&ex, &by_brain(command));
        assert!(
            matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
            "{exe} {command}: {out:?}"
        );
        assert!(hands.sent_keys().is_empty(), "{exe} {command}");
    }
    let (ex, hands, _w, _d) = setup("notepad.exe", true);
    run(&ex, &by_brain("save"));
    assert_eq!(hands.sent_keys(), vec!["ctrl+s".into()]);
}

#[test]
fn a_named_program_must_be_in_front() {
    let (ex, hands, _w, _d) = setup("notepad.exe", true);
    let out = run(&ex, &req(Some("premiere"), "cut_here", None));
    assert!(
        matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
        "{out:?}"
    );
    assert!(hands.sent_keys().is_empty());
}

#[test]
fn without_key_hands_nothing_is_sent_and_a_cancel_stops_before_start() {
    let (ex, hands, _w, _d) = setup("code.exe", false);
    let out = run(&ex, &req(None, "save", None));
    assert!(
        matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
        "{out:?}"
    );
    assert!(hands.sent_keys().is_empty());
    let (ex, hands, _w, _d) = setup("code.exe", true);
    let c = CancelToken::new();
    c.cancel();
    assert!(matches!(
        ex.execute(&req(None, "save", None), &c),
        ActionOutcome::Cancelled { .. }
    ));
    assert!(hands.sent_keys().is_empty());
}

#[test]
fn the_owner_learned_menu_shortcut_beats_the_pack() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("alfred-exec-packs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = MapStore::new(&dir);
    let map = AppMap {
        app: app("some-app"),
        version_hint: "1".into(),
        nodes: vec![MapNode {
            name: "Save".into(),
            role: UiRole::MenuItem,
            path: vec![0].into_boxed_slice(),
            shortcut: Some("Ctrl+Alt+S".into()),
            parent: None,
            auto_id: None,
            help: None,
            via: alfred_desktop::Via::Direct,
        }],
        built_at: 0,
        sections: Vec::new(),
    };
    assert!(store.save(&map).is_ok());
    let d: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let w = d.add_window(app("some-app"));
    d.set_foreground(w);
    d.set_exe(w, "code.exe");
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_keys();
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_maps(store);
    // Клавиша выучена из самой программы: ушла, но «готово» без перемены не говорим.
    assert_eq!(
        proof(&run(&ex, &req(None, "save", None))),
        Some(Proof::KeysSent)
    );
    assert_eq!(hands.sent_keys(), vec!["Ctrl+Alt+S".into()]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_brain_sees_the_commands_of_the_program_in_front_only() {
    let (ex, _h, _w, _d) = setup("code.exe", true);
    let s = ex.build_screen();
    assert!(
        s.full.contains("команды (vscode") && s.full.contains("go_line <number>"),
        "{}",
        s.full
    );
    assert!(s.redacted.contains("команды (vscode"));
    let (ex, _h, _w, _d) = setup("whatever.exe", true);
    assert!(!ex.build_screen().full.contains("команды ("));
}

/// «Обнови страницу» стирает набранное в форме: только по словам хозяина, мозг её и не видит.
#[test]
fn the_page_is_reloaded_only_by_the_owner() {
    let (ex, hands, _w, _d) = setup("chrome.exe", true);
    assert!(!ex.build_screen().full.contains("reload"));
    let mut r = req(None, "reload", None);
    r.origin = Origin::Model {
        foreign_seen: false,
    };
    assert!(!run(&ex, &r).is_success());
    assert!(hands.sent_keys().is_empty());
    r.origin = Origin::OWNER_VOICE;
    assert!(run(&ex, &r).is_success());
}

/// Журнал, который не может записать намерение.
struct BrokenLog;

impl IntentLog for BrokenLog {
    fn begin(&self, _: &ActionRequest) -> std::io::Result<()> {
        Err(std::io::ErrorKind::PermissionDenied.into())
    }
    fn finish(&self, _: ActionId, _: &ActionOutcome) {}
    fn pending(&self) -> Vec<ActionRequest> {
        Vec::new()
    }
}

#[test]
fn nothing_is_pressed_when_the_journal_cannot_record_the_intent() {
    let d: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let w = d.add_window(app("some-app"));
    d.set_foreground(w);
    d.set_exe(w, "code.exe");
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_keys();
    let ex = Executor::new(d, ManualClock::new(), BrokenLog, ExecConfig::default())
        .with_hands(Arc::<FakeUiHands>::clone(&hands));
    let out = ex.execute(&req(None, "go_line", Some("120")), &CancelToken::new());
    assert!(
        matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
        "{out:?}"
    );
    assert!(hands.sent_keys().is_empty() && d.typed().is_empty());
}

#[test]
fn latency_review_focus_must_stay_before_typing() {
    use std::time::Duration;
    struct Switch<'a> {
        d: &'a FakeDesktop,
        other: WindowRef,
        clock: ManualClock,
    }
    impl alfred_exec::Clock for Switch<'_> {
        fn now(&self) -> Duration {
            self.clock.now()
        }
        fn sleep(&self, d: Duration) {
            self.clock.sleep(d);
            self.d.set_foreground(self.other);
        }
    }
    let (_, hands, w, d) = setup("Code.exe", true);
    let other = d.add_window(app("other"));
    d.set_foreground(w);
    let ex = Executor::new(
        d,
        Switch {
            d,
            other,
            clock: ManualClock::new(),
        },
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(hands.clone());
    let o = ex.execute(
        &req(Some("vscode"), "go_line", Some("120")),
        &CancelToken::new(),
    );
    eprintln!(
        "focus change: calls={:?} typed={:?} proof={:?}",
        hands.sent_keys(),
        d.typed(),
        proof(&o)
    );
    assert!(
        d.typed().is_empty(),
        "typing happened after the focus change"
    );
}
#[test]
fn latency_review_dialog_must_be_new() {
    let (ex, _hands, w, d) = setup("Adobe Premiere Pro.exe", true);
    d.add_dialog(w);
    let out = run(&ex, &req(None, "export_dialog", None));
    eprintln!(
        "dialog before hotkey, no new dialog: proof={:?}",
        proof(&out)
    );
    assert_ne!(proof(&out), Some(Proof::DialogOpened));
}

#[test]
fn a_menu_key_without_a_visible_change_is_not_called_done() {
    let (ex, hands, _w, _d) = setup("unknown-editor.exe", true);
    let out = run(&ex, &req(None, "save", None));
    assert_eq!(hands.sent_keys(), vec!["ctrl+s".into()]);
    assert_eq!(out, ActionOutcome::Unknown);
}

/// Первого пункта нет: ничего не начато, и мозг вправе искать иначе. «Начал» было бы неправдой.
#[test]
fn a_missing_first_menu_is_not_called_a_beginning() {
    let dir = std::env::temp_dir().join(format!("alfred-exec-first-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let json = r#"{"app":"grid-app","name":"Some","exes":["some.exe"],"aliases":["сам"],
        "source":"тест","commands":[{"id":"grid","phrases":["покажи сетку"],
        "steps":["ui:Вид","wait:10","ui:Сетка"]}]}"#;
    assert!(std::fs::write(dir.join("grid-app.json"), json).is_ok());
    let store = alfred_app_commands::install(&dir);
    assert!(store.command("grid-app", "grid").is_some());
    // Папка пакетов общая на процесс, поэтому программа у этой проверки своя.
    let (ex, _h, _w, d) = setup("some.exe", true);
    d.set_foreground(d.add_window(app("grid-app")));
    assert_eq!(
        run(&ex, &req(None, "grid", None)),
        ActionOutcome::Failed(FailReason::NotFound)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Всё, что уходит в окно впереди: набор и команда хозяина, клавиша и прокрутка мозга.
fn inputs() -> [ActionRequest; 4] {
    let by = |origin, kind| ActionRequest {
        origin,
        kind,
        ..req(None, "save", None)
    };
    let brain = Origin::Model {
        foreign_seen: false,
    };
    [
        by(
            Origin::OWNER_VOICE,
            ActionKind::TypeText {
                text: Target::new("привет"),
            },
        ),
        by(Origin::OWNER_VOICE, req(None, "save", None).kind),
        by(
            brain,
            ActionKind::Key {
                key: PlanKey::new("escape").unwrap_or_else(|| unreachable!("клавиша из списка")),
            },
        ),
        by(
            brain,
            ActionKind::Scroll {
                app: None,
                target: None,
                dir: WebScroll::Down,
            },
        ),
    ]
}

/// Окно на весь экран, в котором в фокусе `focus`, а видны `buttons` кнопок.
fn full_screen(
    exe: &str,
    focus: UiRole,
    buttons: i32,
) -> (Exec, Arc<FakeUiHands>, &'static FakeDesktop) {
    let (ex, hands, w, d) = setup(exe, true);
    d.fill_screen(w);
    hands.set_focused_element("окно", focus);
    for n in 0..buttons {
        let button = UiElement::new(vec![n].into(), "кнопка", UiRole::Button, true);
        hands.add(button, UiScript::Done);
    }
    (ex, hands, d)
}

/// Игра закрывает весь экран и о себе молчит: туда не уходит ничего, даже по словам хозяина. То
/// же окно с рамкой берёт всё.
#[test]
fn nothing_is_typed_or_pressed_in_a_game() {
    let (ex, hands, d) = full_screen("some-game.exe", UiRole::Other, 1);
    for r in inputs() {
        let refused = ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: GAME.to_owned(),
        });
        assert_eq!(run(&ex, &r), refused, "{:?}", r.kind);
    }
    assert!(hands.sent_keys().is_empty() && d.typed().is_empty());
    let (ex, hands, _w, d) = setup("some-game.exe", true);
    for r in inputs() {
        run(&ex, &r);
    }
    assert_eq!((hands.sent_keys().len(), d.typed().len()), (3, 1));
}

/// Видео в браузере, показ слайдов, письмо и просмотр во весь экран: из них выходят клавишей.
#[test]
fn other_full_screen_windows_take_keys_as_before() {
    for (exe, focus, buttons) in [
        ("chrome.exe", UiRole::Other, 0),
        ("POWERPNT.EXE", UiRole::Other, 0),
        ("some-writer.exe", UiRole::Edit, 0),
        ("some-viewer.exe", UiRole::Other, 6),
    ] {
        let (ex, hands, d) = full_screen(exe, focus, buttons);
        for r in inputs() {
            run(&ex, &r);
        }
        let sent = (hands.sent_keys().len(), d.typed().len());
        assert_eq!(sent, (3, 1), "{exe}: {:?}", hands.sent_keys());
    }
}
