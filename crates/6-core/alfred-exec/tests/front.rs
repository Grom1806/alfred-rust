//! Окно впереди: команда идёт одному окну, рабочий стол не трогается.

use alfred_desktop::{Desktop, FakeDesktop};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, FrontOp,
    Origin, TurnId, WindowCmd,
};
use alfred_exec::{CancelToken, ExecConfig, Executor, ManualClock, MemoryIntentLog};

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте каноническое"))
}

fn req(op: FrontOp) -> ActionRequest {
    asked(ActionKind::FrontWindow { op })
}

fn asked(kind: ActionKind) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

fn run(d: &FakeDesktop, op: FrontOp) -> ActionOutcome {
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    ex.execute(&req(op), &CancelToken::new())
}

#[test]
fn only_the_front_window_is_minimized() {
    let d = FakeDesktop::new();
    let other = d.add_window(app("notepad"));
    let front = d.add_window(app("notepad"));
    assert_eq!(d.set_state(front, WindowCmd::Focus), Ok(()));
    let out = run(&d, FrontOp::Minimize);
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert_eq!(d.observe(front).map(|s| s.minimized), Ok(true));
    // Второе окно той же программы осталось как было.
    assert_eq!(d.observe(other).map(|s| s.minimized), Ok(false));
}

#[test]
fn restore_and_already_done() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    assert_eq!(d.set_state(w, WindowCmd::Maximize), Ok(()));
    assert_eq!(d.set_state(w, WindowCmd::Focus), Ok(()));
    let out = run(&d, FrontOp::Restore);
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert_eq!(d.observe(w).map(|s| s.maximized), Ok(false));
    let again = run(&d, FrontOp::Restore);
    assert!(
        matches!(again, ActionOutcome::AlreadyDone { .. }),
        "{again:?}"
    );
}

/// 23.12: окно уже стояло на втором экране, а «перенеси на другой» увёз его на первый.
#[test]
fn a_named_screen_is_a_place_not_a_move() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    assert_eq!(d.set_state(w, WindowCmd::Focus), Ok(()));
    let out = run(&d, FrontOp::SecondScreen);
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    let again = run(&d, FrontOp::SecondScreen);
    assert!(
        matches!(again, ActionOutcome::AlreadyDone { .. }),
        "{again:?}"
    );
    assert_eq!(d.observe(w).map(|s| s.second_screen), Ok(Some(true)));
}

/// Второе окно едет на экран переднего; одному окну рядом стоять не с чем.
#[test]
fn two_windows_stand_side_by_side_on_one_screen() {
    let d = FakeDesktop::new();
    let front = d.add_window(app("notepad"));
    assert_eq!(d.set_state(front, WindowCmd::Focus), Ok(()));
    let alone = run(&d, FrontOp::Beside);
    assert!(matches!(alone, ActionOutcome::Failed(_)), "{alone:?}");

    let other = d.add_window(app("calculator"));
    assert_eq!(d.set_state(front, WindowCmd::SecondScreen), Ok(()));
    let out = run(&d, FrontOp::Beside);
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert_eq!(d.observe(other).map(|s| s.second_screen), Ok(Some(true)));
    assert_eq!(d.foreground(), Ok(Some(front)));
}

#[test]
fn desktop_and_empty_screen_are_not_windows() {
    let d = FakeDesktop::new();
    assert_eq!(
        run(&d, FrontOp::Minimize),
        ActionOutcome::Failed(FailReason::NotFound)
    );
    let shell = d.add_window(app("explorer"));
    d.set_class(shell, "Progman");
    assert_eq!(d.set_state(shell, WindowCmd::Focus), Ok(()));
    assert_eq!(
        run(&d, FrontOp::Close),
        ActionOutcome::Failed(FailReason::NotFound)
    );
}

/// 25.12, проба на ПК хозяина: после «разверни» на «верни как было» звучало «само не откатывается».
#[test]
fn the_window_goes_back_where_it_stood() {
    let d = FakeDesktop::new();
    let (first, second) = (d.add_window(app("notepad")), d.add_window(app("notepad")));
    assert_eq!(d.set_state(first, WindowCmd::Focus), Ok(()));
    let ex = Executor::new(
        &d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let done = |kind: ActionKind| {
        let out = ex.execute(&asked(kind), &CancelToken::new());
        assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    };
    let stand = || [first, second].map(|w| d.standing(w));
    let mut was = Vec::new();
    for kind in [
        ActionKind::FrontWindow { op: FrontOp::Left },
        ActionKind::FrontWindow {
            op: FrontOp::SecondScreen,
        },
        ActionKind::FrontWindow {
            op: FrontOp::Maximize,
        },
        ActionKind::FrontWindow {
            op: FrontOp::Beside,
        },
        ActionKind::MinimizeApp {
            app: app("notepad"),
        },
    ] {
        was.push(stand());
        done(kind);
        assert_ne!(was.last(), Some(&stand()));
    }
    for before in was.iter().rev() {
        done(ActionKind::UndoLast);
        assert_eq!(*before, stand());
    }
    done(ActionKind::FrontWindow {
        op: FrontOp::Maximize,
    });
    assert_eq!(d.close(first), Ok(()));
    let gone = ex.execute(&asked(ActionKind::UndoLast), &CancelToken::new());
    assert!(matches!(gone, ActionOutcome::Failed(_)), "{gone:?}");
}
