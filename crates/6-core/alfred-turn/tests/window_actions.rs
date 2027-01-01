//! Закрыть, свернуть, развернуть, переключиться: от фразы и от строки плана до ответа.

use alfred_desktop::{CloseScript, FakeDesktop, LaunchScript};
use alfred_domain::{
    ActionOutcome, AppId, Channel, DenyReason, FailReason, Origin, PolicyDecision, ProtectionLevel,
    TurnEvent,
};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{TurnConfig, TurnEngine, TurnInput, TurnReply};

const APPS: [&str; 5] = ["notepad", "calculator", "telegram", "chrome", "explorer"];

const OWNER: Origin = Origin::Owner {
    channel: Channel::Text,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn desktop() -> FakeDesktop {
    let d = FakeDesktop::new();
    for a in APPS {
        d.install(app(a), LaunchScript::OpensWindowAfter { polls: 1 });
    }
    d
}

fn engine(d: FakeDesktop, cfg: TurnConfig) -> Engine {
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
}

fn say(e: &mut Engine, text: &str, origin: Origin) -> TurnReply {
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

fn outcome(r: &TurnReply) -> Option<&ActionOutcome> {
    r.events.iter().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    })
}

fn with_notepad() -> Engine {
    let d = desktop();
    d.add_window(app("notepad"));
    engine(d, TurnConfig::default())
}

#[test]
fn close_says_closed_and_the_window_is_gone() {
    let mut e = with_notepad();
    let r = say(&mut e, "закрой блокнот", OWNER);
    assert_eq!(r.text, "Закрыл Блокнот.");
    assert!(matches!(outcome(&r), Some(ActionOutcome::Done { .. })));
    assert_eq!(e.executor().desktop().window_count(&app("notepad")), 0);
    // Второй раз: уже закрыт.
    let r = say(&mut e, "закрой блокнот", OWNER);
    assert_eq!(r.text, "Блокнот уже закрыт.");
    assert_eq!(e.executor().desktop().total_closes(), 1);
}

#[test]
fn close_with_save_prompt_waits_for_the_owner() {
    let d = desktop();
    d.add_window(app("notepad"));
    d.set_close_script(app("notepad"), CloseScript::AsksToSave);
    let mut e = engine(d, TurnConfig::default());
    let r = say(&mut e, "закрой блокнот", OWNER);
    assert_eq!(r.text, "Блокнот спрашивает, сохранить ли изменения.");
    assert_eq!(
        outcome(&r),
        Some(&ActionOutcome::Failed(FailReason::WaitingForOwner))
    );
    assert_eq!(e.executor().desktop().window_count(&app("notepad")), 1);
}

#[test]
fn minimize_maximize_focus_replies() {
    let d = desktop();
    d.add_window(app("notepad"));
    d.add_window(app("telegram"));
    let mut e = engine(d, TurnConfig::default());
    assert_eq!(say(&mut e, "сверни блокнот", OWNER).text, "Свернул.");
    assert_eq!(say(&mut e, "разверни блокнот", OWNER).text, "Развернул.");
    assert_eq!(
        say(&mut e, "переключись на телеграм", OWNER).text,
        "Переключился на Телеграм."
    );
    assert_eq!(say(&mut e, "сверни-ка телеграм", OWNER).text, "Свернул.");
}

/// Программы без окна могут жить в трее: зовут показать, значит, запускаем, не спрашивая.
#[test]
fn a_program_without_a_window_is_shown_by_launching_it() {
    let mut e = engine(desktop(), TurnConfig::default());
    assert_eq!(
        say(&mut e, "сверни блокнот", OWNER).text,
        "Блокнот не запущен."
    );
    assert_eq!(
        say(&mut e, "закрой блокнот", OWNER).text,
        "Блокнот уже закрыт."
    );
    assert_eq!(e.executor().desktop().total_launches(), 0);
    let r = say(&mut e, "переключись на блокнот", OWNER);
    assert_eq!(r.text, "Переключился на Блокнот.");
    assert_eq!(e.executor().desktop().total_launches(), 1);
}

#[test]
fn compound_open_then_close_returns_the_tail() {
    let mut e = engine(desktop(), TurnConfig::default());
    let r = say(&mut e, "открой блокнот и закрой хром", OWNER);
    assert_eq!(r.text, "Открыл Блокнот.");
    assert_eq!(r.tail.as_deref(), Some("закрой хром"));
}

#[test]
fn foreign_origin_is_denied_for_every_action_without_effects() {
    let model = Origin::Model { foreign_seen: true };
    // Свёрнутое окно возвращается одним словом: мозгу, прочитавшему чужое, это можно и сразу.
    for (phrase, origins) in [
        ("закрой блокнот", &[Origin::Foreign, model][..]),
        ("сверни блокнот", &[Origin::Foreign]),
        ("разверни блокнот", &[Origin::Foreign]),
        ("переключись на блокнот", &[Origin::Foreign, model]),
    ] {
        for &origin in origins {
            let mut e = with_notepad();
            let r = say(&mut e, phrase, origin);
            assert_eq!(r.text, "Это просьба из чужого текста, не выполняю.");
            assert!(outcome(&r).is_none(), "{phrase}");
            assert!(r.events.iter().any(|x| matches!(
                x,
                TurnEvent::Policy {
                    decision: PolicyDecision::Deny(DenyReason::ForeignOrigin),
                    ..
                }
            )));
            let d = e.executor().desktop();
            assert_eq!(d.total_closes() + d.total_commands(), 0, "{phrase}");
        }
    }
}

#[test]
fn owner_is_allowed_on_every_protection_level() {
    for level in [
        ProtectionLevel::Careful,
        ProtectionLevel::Normal,
        ProtectionLevel::Free,
    ] {
        let cfg = TurnConfig {
            protection: level,
            ..TurnConfig::default()
        };
        let d = desktop();
        d.add_window(app("notepad"));
        let mut e = engine(d, cfg);
        assert_eq!(say(&mut e, "закрой блокнот", OWNER).text, "Закрыл Блокнот.");
    }
}

#[test]
fn close_is_not_started_early_but_focus_is() {
    let c = CancelToken::new();
    let mut e = with_notepad();
    for _ in 0..2 {
        assert_eq!(e.handle_partial("закрой блокнот", OWNER, &c), []);
    }
    assert_eq!(e.executor().desktop().total_closes(), 0);

    let mut e = with_notepad();
    e.handle_partial("переключись на блокнот", OWNER, &c);
    let events = e.handle_partial("переключись на блокнот", OWNER, &c);
    assert!(matches!(
        events.last(),
        Some(TurnEvent::Outcome {
            outcome: ActionOutcome::Done { .. },
            ..
        })
    ));
    let r = say(&mut e, "переключись на блокнот", OWNER);
    assert_eq!(r.text, "Переключился на Блокнот.");
    assert_eq!(e.executor().desktop().total_commands(), 1);
}

#[test]
fn plan_lines_execute_each_action() {
    let d = desktop();
    d.add_window(app("notepad"));
    d.add_window(app("telegram"));
    d.add_window(app("chrome"));
    let mut e = engine(d, TurnConfig::default());
    let r = e.run_plan(
        [
            "minimize telegram\nmaxim",
            "ize notepad\nfocus chrome\nclose chrome\nclose calculator\ndone\n",
        ],
        false,
        &CancelToken::new(),
    );
    assert_eq!(
        r.text,
        "Свернул. Развернул. Переключился на Chrome. Закрыл Chrome. Калькулятор уже закрыт."
    );
    let d = e.executor().desktop();
    assert_eq!(d.window_count(&app("chrome")), 0);
    assert_eq!(d.window_count(&app("notepad")), 1);
    assert_eq!(d.total_launches(), 0);
}

#[test]
fn plan_from_a_tainted_model_is_denied_before_any_effect() {
    let mut e = with_notepad();
    let r = e.run_plan(["close notepad\n"], true, &CancelToken::new());
    assert_eq!(r.text, "Это просьба из чужого текста, не выполняю.");
    assert_eq!(e.executor().desktop().total_closes(), 0);
}

#[test]
fn plan_close_with_save_prompt_says_so() {
    let d = desktop();
    d.add_window(app("notepad"));
    d.set_close_script(app("notepad"), CloseScript::AsksToSave);
    let mut e = engine(d, TurnConfig::default());
    let r = e.run_plan(["close notepad\ndone\n"], false, &CancelToken::new());
    assert_eq!(r.text, "Блокнот спрашивает, сохранить ли изменения.");
}

#[test]
fn recover_of_a_crashed_close_is_unknown_and_never_closes() {
    use alfred_domain::{ActionId, ActionKind, ActionRequest, TurnId};
    use alfred_exec::IntentLog;
    let e = with_notepad();
    let logged = e.executor().log().begin(&ActionRequest {
        id: ActionId::new(900),
        turn: TurnId::new(900),
        kind: ActionKind::CloseApp {
            app: app("notepad"),
        },
        origin: OWNER,
    });
    assert!(logged.is_ok());
    let events = e.recover();
    assert!(matches!(
        events.as_slice(),
        [TurnEvent::Outcome {
            outcome: ActionOutcome::Unknown,
            ..
        }]
    ));
    assert_eq!(e.executor().desktop().total_closes(), 0);
}

/// «Курс» похож на Cursor, «диск» на Discord: закрытую программу по догадке не запускаем, это
/// решает мозг. Открытую показать можно. Точное имя, хоть и русскими буквами, раздельно
/// или целым первым словом после «открой», запускает; «верни управление» ни о какой программе.
#[test]
fn a_similar_word_never_launches_a_closed_program() {
    const NAMES: [(&str, &str); 11] = [
        ("cursor", "Cursor"),
        ("discord", "Discord"),
        ("steam", "Steam"),
        ("figma", "Figma"),
        ("photos", "Photos"),
        ("powerpoint", "PowerPoint"),
        ("rockstar", "Rockstar Games Launcher"),
        ("control", "Control Center"),
        ("compmgmt", "Управление компьютером"),
        ("resmon", "Монитор ресурсов"),
        ("regedit", "Редактор реестра"),
    ];
    let start = |open: bool| {
        let d = FakeDesktop::new();
        for (id, _) in NAMES {
            d.install(app(id), LaunchScript::OpensWindowAfter { polls: 0 });
        }
        if open {
            d.add_window(app("cursor"));
        }
        let mut e = engine(d, TurnConfig::default());
        e.extend_apps(NAMES.map(|(id, name)| (app(id), name.into(), vec![name.into()], false)));
        e
    };
    for said in [
        "подними курс",
        "покажи курс",
        "зайди в диск",
        "открой диск",
        "открой фирма",
        "верни управление",
        "подними монитор",
        "открой редактор",
        "верни контроль",
        "покажи рокстар",
    ] {
        let mut e = start(false);
        assert!(say(&mut e, said, OWNER).needs_brain, "{said}");
        assert_eq!(e.executor().desktop().total_launches(), 0, "{said}");
    }
    // И открытая программа не довод: просить могли о курсе доллара.
    let mut e = start(true);
    assert!(say(&mut e, "покажи курс", OWNER).needs_brain);
    for said in [
        "зайди в стим",
        "переключись на дискорд",
        "подними курсор",
        "открой рокстар",
        "переключись на рокстар",
        "зайди в рокстар",
        "верни монитор ресурсов",
        "открой пауэр поинт",
        "верни фото",
    ] {
        let mut e = start(false);
        assert!(!say(&mut e, said, OWNER).needs_brain, "{said}");
        assert_eq!(e.executor().desktop().total_launches(), 1, "{said}");
    }
}
