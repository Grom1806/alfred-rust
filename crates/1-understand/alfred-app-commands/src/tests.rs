#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;

use crate::{ArgKind, GENERIC, PackBook, PackError, Step, builtin, fold};

#[test]
fn builtin_packs_all_load() {
    let b = builtin();
    for app in [
        "generic",
        "vscode",
        "cursor",
        "jetbrains",
        "notepadpp",
        "sublime",
        "premiere",
        "resolve",
        "capcut",
        "shotcut",
        "kdenlive",
        "word",
        "excel",
        "powerpoint",
        "browser",
        "firefox",
    ] {
        assert!(b.by_app(app).is_some(), "{app}");
    }
    assert_eq!(b.packs().len(), 16);
    assert!(b.generic().is_some_and(|g| &*g.app == GENERIC));
}

#[test]
fn ids_are_unique_and_every_command_is_complete() {
    for p in builtin().packs() {
        let mut seen: Vec<&str> = Vec::new();
        for c in &p.commands {
            assert!(!seen.contains(&&*c.id), "{}: повтор {}", p.app, c.id);
            seen.push(&c.id);
            assert!(
                !c.steps.is_empty() && !c.phrases.is_empty(),
                "{}/{}",
                p.app,
                c.id
            );
            let wants_arg = c
                .steps
                .iter()
                .any(|s| matches!(s, Step::Type(t) if t.contains("{arg}")));
            assert_eq!(wants_arg, c.arg != ArgKind::None, "{}/{}", p.app, c.id);
        }
    }
}

#[test]
fn apps_and_aliases_are_unique_and_never_look_like_command_ids() {
    let b = builtin();
    let mut aliases: HashMap<&str, &str> = HashMap::new();
    let mut exes: HashMap<&str, &str> = HashMap::new();
    for p in b.packs() {
        for a in &p.aliases {
            assert!(aliases.insert(a, &p.app).is_none(), "алиас {a}");
            assert!(
                b.packs().iter().all(|q| q.command(a).is_none()),
                "алиас {a} совпал с командой"
            );
        }
        for e in &p.exes {
            assert!(exes.insert(e, &p.app).is_none(), "exe {e}");
            assert_eq!(**e, e.to_lowercase());
        }
    }
}

#[test]
fn the_same_phrase_means_the_same_command_everywhere() {
    let b = builtin();
    let mut by_phrase: HashMap<&str, (&str, ArgKind)> = HashMap::new();
    for p in b.packs() {
        for c in &p.commands {
            for ph in &c.phrases {
                assert_eq!(**ph, *fold(ph), "фраза не свёрнута: {ph}");
                let e = by_phrase.entry(ph).or_insert((&c.id, c.arg));
                assert_eq!(*e, (&*c.id, c.arg), "фраза «{ph}» значит разное");
            }
        }
    }
}

#[test]
fn nothing_starts_an_export_or_publishes() {
    for p in builtin().packs() {
        for c in &p.commands {
            let risky =
                c.id.contains("export") || c.id.contains("deliver") || c.id.contains("render");
            if risky {
                // Диалог только открывается: Enter и подтверждающих кнопок в шагах нет.
                for s in &c.steps {
                    match s {
                        Step::Keys(k) => assert!(!k.contains("enter"), "{}/{}", p.app, c.id),
                        Step::Ui(_) | Step::Type(_) => panic!("{}/{}: лишний шаг", p.app, c.id),
                        Step::Wait(_) | Step::WaitInput(_) => {}
                    }
                }
            }
            for s in &c.steps {
                if let Step::Ui(n) = s {
                    let n = n.to_lowercase();
                    assert!(
                        !["pay", "buy", "upload", "publish", "оплат", "опубликов"]
                            .iter()
                            .any(|w| n.contains(w))
                    );
                }
            }
        }
    }
}

#[test]
fn cursor_inherits_vs_code_and_adds_its_own() {
    let b = builtin();
    let cur = b.by_app("cursor");
    assert!(cur.is_some_and(|p| p.command("save").is_some() && p.command("ai_chat").is_some()));
    assert!(
        b.by_app("vscode")
            .is_some_and(|p| p.command("ai_chat").is_none())
    );
}

#[test]
fn window_exe_selects_the_pack() {
    let b = builtin();
    assert_eq!(b.by_exe("Code.exe").map(|p| &*p.app), Some("vscode"));
    assert_eq!(
        b.by_exe("Adobe Premiere Pro.exe").map(|p| &*p.app),
        Some("premiere")
    );
    assert_eq!(b.by_exe("idea64.exe").map(|p| &*p.app), Some("jetbrains"));
    assert!(b.by_exe("notepad.exe").is_none());
}

#[test]
fn phrases_with_and_without_app() {
    let b = builtin();
    let h = b.resolve_phrase("В VS Code открой терминал").unwrap();
    assert_eq!(
        (h.app.as_deref(), &*h.command, h.arg),
        (Some("vscode"), "toggle_terminal", None)
    );
    let h = b.resolve_phrase("в премьере разрежь здесь").unwrap();
    assert_eq!(
        (h.app.as_deref(), &*h.command),
        (Some("premiere"), "cut_here")
    );
    let h = b.resolve_phrase("Альфред, сохрани, пожалуйста").unwrap();
    assert_eq!((h.app, &*h.command), (None, "save"));
    let h = b.resolve_phrase("перейди на строку 120").unwrap();
    assert_eq!(
        (h.app, &*h.command, h.arg.as_deref()),
        (None, "go_line", Some("120"))
    );
    let h = b.resolve_phrase("отформатируй в vs code").unwrap();
    assert_eq!(
        (h.app.as_deref(), &*h.command),
        (Some("vscode"), "format_document")
    );
    let h = b.resolve_phrase("в экселе перейди к ячейке b7").unwrap();
    assert_eq!(
        (h.app.as_deref(), &*h.command, h.arg.as_deref()),
        (Some("excel"), "go_cell", Some("b7"))
    );
}

#[test]
fn foreign_phrases_are_left_alone() {
    let b = builtin();
    for t in [
        "как дела",
        "",
        "открой блокнот",
        "перейди на строку",
        "перейди на строку десять",
        "перейди на строку 1234567x",
        "разрежь торт",
    ] {
        assert!(b.resolve_phrase(t).is_none(), "{t:?}");
    }
    // Текст-аргумент без названной программы не берётся.
    assert!(b.resolve_phrase("перейди к ячейке b7").is_none());
    // Команда, которой нет у названной программы.
    assert!(b.resolve_phrase("в vs code разрежь здесь").is_none());
}

#[test]
fn arg_kinds_accept_only_safe_values() {
    assert!(ArgKind::Number.accepts(Some("120")));
    assert!(!ArgKind::Number.accepts(Some("12a")));
    assert!(!ArgKind::Number.accepts(Some("1234567")));
    assert!(!ArgKind::Number.accepts(None));
    assert!(ArgKind::Text.accepts(Some("B7")));
    assert!(!ArgKind::Text.accepts(Some("a\nb")));
    assert!(ArgKind::None.accepts(None) && !ArgKind::None.accepts(Some("x")));
}

#[test]
fn palette_expands_into_keys_wait_type_wait_enter() {
    let b = builtin();
    let c = b
        .by_app("vscode")
        .and_then(|p| p.command("reload_window"))
        .unwrap();
    assert_eq!(c.steps.len(), 5);
    assert!(matches!(&c.steps[0], Step::Keys(k) if &**k == "ctrl+shift+p"));
    assert!(matches!(&c.steps[2], Step::Type(t) if t.starts_with("Developer:")));
    assert!(matches!(&c.steps[4], Step::Keys(k) if &**k == "enter"));
}

#[test]
fn owner_overlay_overrides_by_id_and_adds_apps() {
    let mut b = PackBook::builtin_owned();
    b.overlay(r#"{"app":"vscode","commands":[{"id":"save","phrases":["сохрани"],"steps":["key:ctrl+alt+s"]},{"id":"mine","phrases":["моя команда"],"steps":["key:f7"]}]}"#).unwrap();
    let p = b.by_app("vscode").unwrap();
    assert!(matches!(&p.command("save").unwrap().steps[0], Step::Keys(k) if &**k == "ctrl+alt+s"));
    assert!(p.command("mine").is_some() && p.command("find").is_some());
    assert!(b.by_exe("code.exe").is_some());
    b.overlay(r#"{"app":"mine-app","exes":["Mine.exe"],"aliases":["майн"],"commands":[{"id":"hi","phrases":["привет"],"steps":["key:f1"]}]}"#).unwrap();
    assert_eq!(b.by_exe("mine.exe").map(|p| &*p.app), Some("mine-app"));
    // Встроенные не тронуты.
    assert!(
        matches!(&builtin().by_app("vscode").unwrap().command("save").unwrap().steps[0], Step::Keys(k) if &**k == "ctrl+s")
    );
}

#[test]
fn broken_packs_are_rejected_with_a_reason() {
    let mut b = PackBook::builtin_owned();
    let n = b.packs().len();
    let bad = |j: &str, b: &mut PackBook| b.overlay(j).unwrap_err();
    assert_eq!(bad("не json", &mut b), PackError::Json);
    assert_eq!(
        bad(r#"{"app":"X Y","commands":[]}"#, &mut b),
        PackError::BadName
    );
    assert_eq!(
        bad(
            r#"{"app":"a","commands":[{"id":"x","phrases":["x"],"steps":["key:f1"]},{"id":"x","phrases":["y"],"steps":["key:f2"]}]}"#,
            &mut b
        ),
        PackError::DuplicateId
    );
    assert_eq!(
        bad(
            r#"{"app":"a","commands":[{"id":"x","phrases":["x"],"steps":["jump:f1"]}]}"#,
            &mut b
        ),
        PackError::BadStep
    );
    assert_eq!(
        bad(
            r#"{"app":"a","commands":[{"id":"x","phrases":["x"],"steps":["palette:T"]}]}"#,
            &mut b
        ),
        PackError::BadStep
    );
    assert_eq!(
        bad(r#"{"app":"a","extends":"zzz","commands":[]}"#, &mut b),
        PackError::NoBase
    );
    assert_eq!(
        bad(
            r#"{"app":"a","commands":[{"id":"x","phrases":[],"steps":["key:f1"]}]}"#,
            &mut b
        ),
        PackError::EmptyCommand
    );
    assert_eq!(b.packs().len(), n);
}

#[test]
fn ids_line_is_compact() {
    let line = builtin().by_app("vscode").unwrap().ids_line();
    assert!(line.contains("save") && line.contains("go_line <number>"));
    assert!(line.len() < 700, "{}", line.len());
}

#[test]
fn resolving_is_fast() {
    let b = builtin();
    let t = std::time::Instant::now();
    for _ in 0..1000 {
        assert!(
            b.resolve_phrase("в vs code перейди на строку 120")
                .is_some()
        );
    }
    // Бюджет 0,1 мс на фразу; в отладочной сборке берём в десять раз больше.
    assert!(
        t.elapsed() < std::time::Duration::from_millis(1000),
        "{:?}",
        t.elapsed()
    );
}
