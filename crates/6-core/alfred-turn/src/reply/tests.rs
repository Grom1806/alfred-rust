//! Тесты русских текстов ответа по итогу действия.

use super::*;
use alfred_domain::{Evidence, Proof, WindowRef, WindowState};

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn open() -> ActionKind {
    ActionKind::OpenApp {
        app: app("notepad"),
    }
}

fn evidence(window: WindowRef) -> Evidence {
    Evidence {
        window,
        observed: WindowState::gone(app("notepad")),
        proof: Proof::Observed,
    }
}

const REAL: WindowRef = WindowRef { handle: 5, pid: 6 };

#[test]
fn known_and_unknown_names() {
    assert_eq!(
        display_name(&app("notepad"), &AppCatalog::builtin()),
        "Блокнот"
    );
    assert_eq!(display_name(&app("zed"), &AppCatalog::builtin()), "zed");
}

#[test]
fn unknown_outcome_never_claims_success() {
    let t = outcome_text(&ActionOutcome::Unknown, &open(), &AppCatalog::builtin());
    assert!(t.contains("Не уверен") && !t.contains("Открыл"));
}

#[test]
fn cancelled_texts() {
    let before = ActionOutcome::Cancelled {
        before_start: true,
        observed: None,
    };
    assert_eq!(
        outcome_text(&before, &open(), &AppCatalog::builtin()),
        "Остановил."
    );
}

#[test]
fn short_replies_per_action() {
    let done = ActionOutcome::Done {
        evidence: evidence(REAL),
    };
    let n = app("notepad");
    let t = app("telegram");
    for (kind, want) in [
        (ActionKind::CloseApp { app: n.clone() }, "Закрыл Блокнот."),
        (ActionKind::MinimizeApp { app: n.clone() }, "Свернул."),
        (ActionKind::MaximizeApp { app: n }, "Развернул."),
        (ActionKind::FocusApp { app: t }, "Переключился на Телеграм."),
    ] {
        assert_eq!(outcome_text(&done, &kind, &AppCatalog::builtin()), want);
    }
}

#[test]
fn close_waiting_for_owner_and_already_closed() {
    let kind = ActionKind::CloseApp {
        app: app("notepad"),
    };
    let waits = ActionOutcome::Failed(FailReason::WaitingForOwner);
    assert_eq!(
        outcome_text(&waits, &kind, &AppCatalog::builtin()),
        "Блокнот спрашивает, сохранить ли изменения."
    );
    let already = ActionOutcome::AlreadyDone {
        evidence: Evidence::absent(app("notepad")),
    };
    assert_eq!(
        outcome_text(&already, &kind, &AppCatalog::builtin()),
        "Блокнот уже закрыт."
    );
}

#[test]
fn not_running_asks_instead_of_launching() {
    let out = ActionOutcome::Failed(FailReason::NotRunning);
    for kind in [
        ActionKind::MaximizeApp {
            app: app("notepad"),
        },
        ActionKind::FocusApp {
            app: app("notepad"),
        },
    ] {
        assert_eq!(
            outcome_text(&out, &kind, &AppCatalog::builtin()),
            "Блокнот не запущен. Открыть?"
        );
    }
}

#[test]
fn minimize_not_running_is_not_called_minimized() {
    let kind = ActionKind::MinimizeApp {
        app: app("notepad"),
    };
    let none = ActionOutcome::AlreadyDone {
        evidence: Evidence::absent(app("notepad")),
    };
    assert_eq!(
        outcome_text(&none, &kind, &AppCatalog::builtin()),
        "Блокнот не запущен."
    );
    let min = ActionOutcome::AlreadyDone {
        evidence: evidence(REAL),
    };
    assert_eq!(
        outcome_text(&min, &kind, &AppCatalog::builtin()),
        "Блокнот уже свёрнут."
    );
}

#[test]
fn setting_replies_are_short_and_honest() {
    let done = ActionOutcome::Done {
        evidence: Evidence {
            window: WindowRef::NONE,
            observed: WindowState::gone(app("system")),
            proof: Proof::SettingRead,
        },
    };
    let said = |cmd: SettingCmd, o: &ActionOutcome| {
        outcome_text(o, &ActionKind::SetSetting(cmd), &AppCatalog::builtin())
    };
    assert_eq!(said(SettingCmd::DarkMode(true), &done), "Тёмная тема.");
    assert_eq!(said(SettingCmd::DarkMode(false), &done), "Светлая тема.");
    assert_eq!(said(SettingCmd::Volume(30), &done), "Громкость 30.");
    assert_eq!(said(SettingCmd::VolumeStep(10), &done), "Громче.");
    assert_eq!(said(SettingCmd::Mute(true), &done), "Звук выключен.");
    assert_eq!(
        outcome_text(&done, &ActionKind::UndoLast, &AppCatalog::builtin()),
        "Вернул как было."
    );
    let failed = ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: "x".to_owned(),
    });
    assert_eq!(
        said(SettingCmd::DarkMode(true), &failed),
        "Не удалось поменять настройку."
    );
    assert!(said(SettingCmd::Volume(30), &ActionOutcome::Unknown).starts_with("Не уверен"));
    assert_eq!(
        outcome_text(
            &ActionOutcome::Failed(FailReason::NotFound),
            &ActionKind::UndoLast,
            &AppCatalog::builtin()
        ),
        "Возвращать нечего."
    );
}

#[test]
fn unknown_never_claims_success_for_any_action() {
    for kind in [
        ActionKind::CloseApp {
            app: app("notepad"),
        },
        ActionKind::MinimizeApp {
            app: app("notepad"),
        },
        ActionKind::MaximizeApp {
            app: app("notepad"),
        },
        ActionKind::FocusApp {
            app: app("notepad"),
        },
    ] {
        let t = outcome_text(&ActionOutcome::Unknown, &kind, &AppCatalog::builtin());
        assert!(t.starts_with("Не уверен"), "{t}");
    }
}

/// Судья просьбы промолчал, и об обратимом деле спрашивают хозяина: он должен понять, на что говорит
/// «да».
#[test]
fn a_question_names_the_deed() {
    use alfred_domain::{SystemOp, WaitOp, WaitPlan, WaitUntil};
    let names = AppCatalog::builtin();
    let line = |line: &str| match alfred_plan::parse_line(line, &names) {
        alfred_plan::PlanLine::Act(kind) => kind,
        other => unreachable!("{line}: {other:?}"),
    };
    let wait = WaitPlan {
        until: WaitUntil::Downloaded { all: true },
        say: None,
        then: None,
    };
    for (kind, want) in [
        (line("set volume 28"), "Поставить громкость 28"),
        (line("set player pause"), "Поставить на паузу"),
        (line("window left"), "Поставить окно слева"),
        (
            line("tab switch last"),
            "Переключиться на последнюю вкладку",
        ),
        (line("tab close others"), "Закрыть все вкладки, кроме этой"),
        (
            line("remind 10m позвонить маме"),
            "Напомнить через 10 минут: «позвонить маме»",
        ),
        (
            line("remind_at 2026-12-25 09:00 сдать отчёт"),
            "Напомнить 25 декабря в 9:00: «сдать отчёт»",
        ),
        (line("timer 5m"), "Поставить таймер на 5 минут"),
        (
            line("write_file итоги > документы | раз"),
            "Записать новый файл «итоги»",
        ),
        (line("create_folder Счета"), "Создать папку «Счета»"),
        (
            line("draw смета на ремонт @ notepad"),
            "Сделать в программе Блокнот: «смета на ремонт»",
        ),
        (line("type привет всем"), "Напечатать «привет всем»"),
        (line("open_file билеты"), "Открыть «билеты»"),
        (
            line("read_file когда ухожу"),
            "Прочитать файл «когда ухожу»",
        ),
        (line("read_file here"), "Прочитать открытый файл"),
        (
            line("delete_file старая речь"),
            "Удалить в Корзину «старая речь»",
        ),
        (
            line("install 7-zip"),
            "Поискать программу «7-zip», чтобы поставить",
        ),
        (
            line("uninstall 7-zip"),
            "Поискать программу «7-zip», чтобы удалить",
        ),
        (
            line("remind off таблетки"),
            "Отменить напоминание «таблетки»",
        ),
        (
            line("later 14:20 close paint"),
            "Сделать «закрой paint» в 14:20",
        ),
        (
            line("cmd go_line 5"),
            "Выполнить в программе команду «перейди на строку»",
        ),
        (
            ActionKind::SetSetting(SettingCmd::Wifi(true)),
            "Включить Wi-Fi",
        ),
        (
            ActionKind::System { op: SystemOp::Lock },
            "Заблокировать компьютер",
        ),
        (
            ActionKind::Wait {
                op: Box::new(WaitOp::Start(wait)),
            },
            "Сказать, когда скачается всё",
        ),
    ] {
        assert_eq!(ask_text(&kind, &names), format!("{want}? Скажите «да»."));
    }
}

/// Отказ в игре звучит одинаково и честно, о чём бы ни просили: «окно не впереди» было бы
/// неправдой.
#[test]
fn a_game_gets_the_same_honest_refusal_for_every_input() {
    let refused = ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: alfred_exec::GAME.to_owned(),
    });
    for kind in [
        ActionKind::TypeText {
            text: alfred_domain::Target::new("привет"),
        },
        ActionKind::Scroll {
            app: None,
            target: None,
            dir: alfred_domain::WebScroll::Down,
        },
    ] {
        assert_eq!(
            spoken(&refused, &kind, &AppCatalog::builtin(), None),
            "Похоже, во весь экран открыта игра. В игры ничего не ввожу."
        );
    }
}
