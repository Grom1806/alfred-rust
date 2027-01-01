//! Тесты разбора строк плана.

use super::*;
use alfred_domain::AppId;

fn notepad_app() -> AppId {
    AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное"))
}

fn notepad() -> PlanLine {
    PlanLine::Act(ActionKind::OpenApp { app: notepad_app() })
}

#[test]
fn each_kind() {
    let c = AppCatalog::builtin();
    assert_eq!(parse_line("open notepad", &c), notepad());
    assert_eq!(parse_line("OPEN Блокнот", &c), notepad());
    assert_eq!(
        parse_line("say Готово, сэр", &c),
        PlanLine::Say("Готово, сэр".into())
    );
    assert_eq!(parse_line("Say  hi", &c), PlanLine::Say("hi".into()));
    assert_eq!(parse_line("done", &c), PlanLine::Done);
    assert_eq!(parse_line("DONE", &c), PlanLine::Done);
}

#[test]
fn key_takes_only_listed_keys() {
    let c = AppCatalog::builtin();
    assert!(matches!(
        parse_line("key shift+tab", &c),
        PlanLine::Act(ActionKind::Key { key }) if key.as_str() == "shift+tab"
    ));
    // Своё сочетание программы, в том числе словом `press`; кнопка «F» остаётся кнопкой.
    for line in ["key Shift+F12", "press shift+f12"] {
        assert!(matches!(
            parse_line(line, &c),
            PlanLine::Act(ActionKind::Key { key }) if key.as_str() == "shift+f12"
        ));
    }
    assert!(matches!(
        parse_line("press F", &c),
        PlanLine::Act(ActionKind::Press { .. })
    ));
    for bad in ["key", "key ctrl+s", "key enter @ word", "key enter tab"] {
        assert_eq!(parse_line(bad, &c), PlanLine::Unknown, "{bad}");
    }
}

#[test]
fn talk_is_with_alfred_himself() {
    let c = AppCatalog::builtin();
    for (line, talk) in [
        ("talk on", TalkLine::On),
        ("TALK Off", TalkLine::Off),
        ("talk act", TalkLine::Act),
    ] {
        assert_eq!(parse_line(line, &c), PlanLine::Talk(talk), "{line}");
    }
    for bad in ["talk", "talk on now", "talk to Ivan", "talk Ivan"] {
        assert_eq!(parse_line(bad, &c), PlanLine::Unknown, "{bad}");
        assert!(is_command(bad), "{bad}");
    }
}

#[test]
fn drag_stays_on_the_sheet() {
    let c = AppCatalog::builtin();
    let at = |x, y| SheetPoint { x, y };
    assert_eq!(
        parse_line("drag 20,20 > 60.5,50 > 100,0", &c),
        PlanLine::Act(ActionKind::Drag {
            app: None,
            path: [at(200, 200), at(605, 500), at(1000, 0)].into(),
        })
    );
    let long = format!("drag 1,1{}", " > 2,2".repeat(16));
    for bad in [
        "drag 20,20",
        "drag 5,5 > 5,5",
        "drag -1,5 > 9,9",
        "drag 5,5 > 101,9",
        &long,
    ] {
        assert_eq!(parse_line(bad, &c), PlanLine::Unknown, "{bad}");
    }
}

#[test]
fn window_commands() {
    let c = AppCatalog::builtin();
    let app = notepad_app;
    for (line, kind) in [
        ("close notepad", ActionKind::CloseApp { app: app() }),
        ("CLOSE Блокнот", ActionKind::CloseApp { app: app() }),
        (
            "minimize all",
            ActionKind::System {
                op: alfred_domain::SystemOp::ShowDesktop,
            },
        ),
        ("minimize notepad", ActionKind::MinimizeApp { app: app() }),
        ("maximize notepad", ActionKind::MaximizeApp { app: app() }),
        ("focus notepad", ActionKind::FocusApp { app: app() }),
        ("Focus  блокнот", ActionKind::FocusApp { app: app() }),
    ] {
        assert_eq!(parse_line(line, &c), PlanLine::Act(kind), "{line}");
    }
}

#[test]
fn hands_lines() {
    let c = AppCatalog::builtin();
    let tgt = |s: &str| Target::new(s);
    let want = |kind| PlanLine::Act(kind);
    assert_eq!(
        parse_line("press Сохранить", &c),
        want(ActionKind::Press {
            app: None,
            target: tgt("Сохранить")
        })
    );
    assert_eq!(
        parse_line("PRESS Сохранить как @ блокнот", &c),
        want(ActionKind::Press {
            app: Some(notepad_app()),
            target: tgt("Сохранить как")
        })
    );
    assert_eq!(
        parse_line("type Привет, мир @ не программа", &c),
        want(ActionKind::TypeText {
            text: tgt("Привет, мир @ не программа")
        })
    );
    assert_eq!(
        parse_line("menu Файл > Сохранить как", &c),
        want(ActionKind::MenuSelect {
            app: None,
            path: tgt("Файл > Сохранить как")
        })
    );
    assert_eq!(
        parse_line("menu Файл > Выход @ notepad", &c),
        want(ActionKind::MenuSelect {
            app: Some(notepad_app()),
            path: tgt("Файл > Выход")
        })
    );
}

#[test]
fn app_command_lines() {
    let c = AppCatalog::builtin();
    let cmd = |app: Option<&str>, id: &str, arg: Option<&str>| {
        PlanLine::Act(ActionKind::AppCommand {
            cmd: Box::new(AppCmd {
                app: app.map(Into::into),
                command: id.into(),
                arg: arg.map(Target::new),
                risk: alfred_domain::Reversibility::default(),
            }),
        })
    };
    assert_eq!(parse_line("cmd save", &c), cmd(None, "save", None));
    assert_eq!(
        parse_line("cmd notepad undo", &c),
        cmd(Some("notepad"), "undo", None)
    );
    assert_eq!(
        parse_line("CMD vscode toggle_terminal", &c),
        cmd(Some("vscode"), "toggle_terminal", None)
    );
    assert_eq!(
        parse_line("cmd vscode go_line 120", &c),
        cmd(Some("vscode"), "go_line", Some("120"))
    );
    assert_eq!(
        parse_line("cmd go_line 120", &c),
        cmd(None, "go_line", Some("120"))
    );
    assert_eq!(
        parse_line("cmd premiere cut_here", &c),
        cmd(Some("premiere"), "cut_here", None)
    );
    assert_eq!(
        parse_line("cmd excel go_cell B7", &c),
        cmd(Some("excel"), "go_cell", Some("B7"))
    );
    // Пакет общий для браузеров, а мозг пишет программу, которую видит на экране.
    assert_eq!(
        parse_line("cmd Chrome new_tab", &c),
        cmd(Some("chrome"), "new_tab", None)
    );
    for bad in [
        "cmd",
        "cmd  ",
        "cmd vscode",
        "cmd Save!",
        "cmd vscode go line",
        "cmdsave",
    ] {
        let line = parse_line(bad, &c);
        // `go line` разбирается как команда `go` с аргументом: пакет такой не знает, исполнитель откажет.
        if bad == "cmd vscode go line" {
            assert_eq!(line, cmd(Some("vscode"), "go", Some("line")));
        } else {
            assert_eq!(line, PlanLine::Unknown, "{bad:?}");
        }
    }
}

#[test]
fn settings_lines() {
    let c = AppCatalog::builtin();
    let set = |cmd| PlanLine::Act(ActionKind::SetSetting(cmd));
    assert_eq!(
        parse_line("set dark on", &c),
        set(SettingCmd::DarkMode(true))
    );
    assert_eq!(
        parse_line("SET Dark OFF", &c),
        set(SettingCmd::DarkMode(false))
    );
    assert_eq!(parse_line("set volume 30", &c), set(SettingCmd::Volume(30)));
    for (line, cmd) in [
        ("set player pause", SettingCmd::Playing(false)),
        ("set player next", SettingCmd::Track(true)),
        ("set player +30", SettingCmd::Seek(Seek::By(30))),
        ("set player -15", SettingCmd::Seek(Seek::By(-15))),
        ("set player 90", SettingCmd::Seek(Seek::To(90))),
    ] {
        assert_eq!(parse_line(line, &c), set(cmd), "{line}");
    }
    assert_eq!(parse_line("set volume  0", &c), set(SettingCmd::Volume(0)));
    assert_eq!(parse_line("undo", &c), PlanLine::Act(ActionKind::UndoLast));
    assert_eq!(parse_line("UNDO", &c), PlanLine::Act(ActionKind::UndoLast));
}

#[test]
fn broken_settings_lines_do_nothing() {
    let c = AppCatalog::builtin();
    for l in [
        "set",
        "set dark",
        "set dark maybe",
        "set dark on now",
        "set volume",
        "set volume 101",
        "set volume -5",
        "set volume loud",
        "set player loud",
        "set cursor 5",
        "undo it",
        "setdark on",
    ] {
        assert_eq!(parse_line(l, &c), PlanLine::Unknown, "{l:?}");
    }
}

#[test]
fn broken_hands_lines_do_nothing() {
    let c = AppCatalog::builtin();
    for l in [
        "press",
        "type",
        "menu",
        "press  ",
        "press ОК @ nosuchapp",
        "menu @ notepad",
    ] {
        assert_eq!(parse_line(l, &c), PlanLine::Unknown, "{l:?}");
    }
}

/// «Убери строчку про врача», «вместо пятого поставь шестой»: правка куска, а не набор заново.
#[test]
fn a_piece_of_the_open_text_is_replaced_or_removed() {
    let c = AppCatalog::builtin();
    let edit = |l: &str| match parse_line(l, &c) {
        PlanLine::Act(ActionKind::EditText { edit }) => Some((
            edit.find.as_str().to_owned(),
            edit.with.as_str().to_owned(),
            edit.line,
            edit.nth,
        )),
        _ => None,
    };
    let is = |find: &str, with: &str, line, nth| Some((find.into(), with.into(), line, nth));
    assert_eq!(edit("replace line врач =>"), is("врач", "", true, None));
    assert_eq!(
        edit("replace #2 пятого => шестого"),
        is("пятого", "шестого", false, Some(2))
    );
    assert_eq!(edit("replace line => row"), is("line", "row", false, None));
    // Дописать в конец: перевод строки перед текстом ставит рука, а не мозг.
    for l in ["type >> чай\\nсахар", "type >> \\nчай\\nсахар"] {
        assert_eq!(edit(l), is("", "чай\nсахар", false, None), "{l:?}");
    }
    assert_eq!(edit("type >>> print(1)"), None);
    // Оборванная строка ничего не стирает.
    for l in [
        "replace line врач",
        "replace => шесть",
        "replace #0 а => б",
        "replace",
        "type >>",
        "type >> \\n",
    ] {
        assert_eq!(parse_line(l, &c), PlanLine::Unknown, "{l:?}");
    }
}

#[test]
fn unknown_forms() {
    let c = AppCatalog::builtin();
    for l in [
        "open nosuchapp",
        "open",
        "say",
        "done now",
        "Hello there",
        "",
        "opennotepad",
        "close",
        "close nosuchapp",
        "focus",
        "minimize nosuchapp",
        "closenotepad",
    ] {
        assert_eq!(parse_line(l, &c), PlanLine::Unknown, "{l:?}");
    }
}

/// Мозг написал неполное имя: открыть такую программу можно, закрыть или менять в ней нет.
#[test]
fn a_guessed_name_opens_and_never_closes() {
    let mut c = AppCatalog::builtin();
    let id = AppId::new("obs-studio").unwrap_or_else(|| unreachable!("имя верное"));
    c.extend([(
        id.clone(),
        "OBS Studio".into(),
        vec!["OBS Studio".into()],
        false,
    )]);
    let open = PlanLine::Act(ActionKind::OpenApp { app: id.clone() });
    assert_eq!(parse_line("open obs", &c), open);
    let close = PlanLine::Act(ActionKind::CloseApp { app: id });
    assert_eq!(parse_line("close OBS Studio", &c), close);
    for line in ["close obs", "minimize obs", "press Запись @ obs"] {
        assert_eq!(parse_line(line, &c), PlanLine::Unknown, "{line}");
    }
}

fn chrome() -> AppId {
    AppId::new("chrome").unwrap_or_else(|| unreachable!("имя верное"))
}

#[test]
fn element_lines() {
    let c = AppCatalog::builtin();
    let tgt = |s: &str| Target::new(s);
    let act = PlanLine::Act;
    assert_eq!(
        parse_line("toggle Dark mode", &c),
        act(ActionKind::Toggle {
            app: None,
            target: tgt("Dark mode"),
            on: None
        })
    );
    assert_eq!(
        parse_line("TOGGLE Dark mode = off @ chrome", &c),
        act(ActionKind::Toggle {
            app: Some(chrome()),
            target: tgt("Dark mode"),
            on: Some(false)
        })
    );
    assert_eq!(
        parse_line("select Inbox", &c),
        act(ActionKind::Select {
            app: None,
            target: tgt("Inbox")
        })
    );
    assert_eq!(
        parse_line("expand Folders @ notepad", &c),
        act(ActionKind::Expand {
            app: Some(notepad_app()),
            target: tgt("Folders"),
            open: true
        })
    );
    assert_eq!(
        parse_line("collapse Folders", &c),
        act(ActionKind::Expand {
            app: None,
            target: tgt("Folders"),
            open: false
        })
    );
    assert_eq!(
        parse_line("read Status bar @ chrome", &c),
        act(ActionKind::ReadValue {
            app: Some(chrome()),
            target: tgt("Status bar")
        })
    );
    assert_eq!(
        parse_line("set Address = example.com @ chrome", &c),
        act(ActionKind::SetValue {
            app: Some(chrome()),
            spec: Box::new(ValueSpec {
                target: tgt("Address"),
                text: tgt("example.com")
            })
        })
    );
}

#[test]
fn set_value_keeps_an_unknown_tail_in_the_text() {
    let c = AppCatalog::builtin();
    let PlanLine::Act(ActionKind::SetValue { app, spec }) =
        parse_line("set Note = mail me @ nosuchapp", &c)
    else {
        panic!("ожидалась запись значения");
    };
    assert_eq!(app, None);
    assert_eq!(spec.text.as_str(), "mail me @ nosuchapp");
}

#[test]
fn plain_read_and_scroll_still_belong_to_the_page() {
    let c = AppCatalog::builtin();
    assert_eq!(parse_line("read", &c), PlanLine::Act(ActionKind::ReadPage));
    assert_eq!(
        parse_line("scroll down", &c),
        PlanLine::Act(ActionKind::WebScroll {
            dir: WebScroll::Down
        })
    );
    assert_eq!(
        parse_line("scroll top Messages @ chrome", &c),
        PlanLine::Act(ActionKind::Scroll {
            app: Some(chrome()),
            target: Some(Target::new("Messages")),
            dir: WebScroll::Top
        })
    );
    assert_eq!(
        parse_line("scroll bottom @ chrome", &c),
        PlanLine::Act(ActionKind::Scroll {
            app: Some(chrome()),
            target: None,
            dir: WebScroll::Bottom
        })
    );
}

#[test]
fn a_thought_aloud_is_told_from_a_lost_step() {
    for thought in [
        "Third Saturday of January 2027: January 1 is a Friday, so it is the 16th.",
        "The list has three items.",
    ] {
        assert!(thinks_aloud(thought), "{thought}");
    }
    for step in [
        "Let me look at the page.",
        "Opening the notes file.",
        "Switch to Notepad first.",
        "Now the second field.",
        "Activate Notepad.",
        "Put the cursor at the end.",
        "Make sure the letter is active.",
        "Открываю блокнот.",
        "press Далее",
        "Third Saturday",
    ] {
        assert!(!thinks_aloud(step), "{step}");
    }
}

#[test]
fn settings_words_keep_their_meaning_next_to_set_value() {
    let c = AppCatalog::builtin();
    assert_eq!(
        parse_line("set dark on", &c),
        PlanLine::Act(ActionKind::SetSetting(SettingCmd::DarkMode(true)))
    );
}

#[test]
fn broken_element_lines_do_nothing() {
    let c = AppCatalog::builtin();
    for l in [
        "toggle",
        "toggle  ",
        "toggle Sound = maybe",
        "toggle Sound @ nosuchapp",
        "select @ chrome",
        "expand",
        "collapse @ notepad",
        "read @ chrome",
        "set = text",
        "set Name = ",
        "scroll sideways Messages @ chrome",
        "scroll up Messages @ nosuchapp",
    ] {
        assert_eq!(parse_line(l, &c), PlanLine::Unknown, "{l:?}");
    }
}
