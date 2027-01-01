//! «Свернуть», «развернуть», «переключиться»: команда окну и проверка по наблюдению.

use std::time::Duration;

use alfred_desktop::{Desktop, FakeDesktop, LaunchScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, Origin, TurnId,
    WindowRef,
};
use alfred_exec::{
    CancelToken, Clock, ExecConfig, Executor, IntentLog, ManualClock, MemoryIntentLog,
};

#[derive(Clone, Copy, Debug)]
enum Act {
    Minimize,
    Maximize,
    Focus,
}

const ALL: [Act; 3] = [Act::Minimize, Act::Maximize, Act::Focus];

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте каноническое"))
}

fn req(act: Act, id: u64, a: &AppId) -> ActionRequest {
    let app = a.clone();
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind: match act {
            Act::Minimize => ActionKind::MinimizeApp { app },
            Act::Maximize => ActionKind::MaximizeApp { app },
            Act::Focus => ActionKind::FocusApp { app },
        },
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

fn exec(desktop: FakeDesktop) -> Exec {
    Executor::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
}

const NOTHING: [ActionRequest; 0] = [];

/// Приводит окно в состояние, когда команда уже выполнена.
fn make_hold(d: &FakeDesktop, act: Act, w: WindowRef) {
    use alfred_domain::WindowCmd;
    let cmd = match act {
        Act::Minimize => WindowCmd::Minimize,
        Act::Maximize => WindowCmd::Maximize,
        Act::Focus => WindowCmd::Focus,
    };
    assert_eq!(d.set_state(w, cmd), Ok(()));
}

/// Верно ли состояние окна для команды (по наблюдению).
fn holds(d: &FakeDesktop, act: Act, w: WindowRef) -> bool {
    let Ok(s) = d.observe(w) else { return false };
    match act {
        Act::Minimize => s.minimized,
        Act::Maximize => s.maximized && !s.minimized,
        Act::Focus => d.foreground() == Ok(Some(w)) && !s.minimized,
    }
}

#[test]
fn command_is_given_and_verified() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        let ex = exec(d);
        let out = ex.execute(&req(act, 1, &a), &CancelToken::new());
        match &out {
            ActionOutcome::Done { evidence } => {
                assert_eq!(evidence.window, w, "{act:?}");
                assert_eq!(evidence.observed.app, a);
            }
            other => unreachable!("{act:?}: ожидали Done, получили {other:?}"),
        }
        assert!(holds(ex.desktop(), act, w), "{act:?}");
        assert_eq!(ex.desktop().total_commands(), 1);
        assert_eq!(ex.log().outcome_of(ActionId::new(1)), Some(out));
        assert_eq!(ex.log().pending(), NOTHING);
    }
}

#[test]
fn already_in_state_gives_no_command() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        make_hold(&d, act, w);
        let before = d.total_commands();
        let ex = exec(d);
        let out = ex.execute(&req(act, 1, &a), &CancelToken::new());
        assert!(
            matches!(out, ActionOutcome::AlreadyDone { .. }),
            "{act:?}: {out:?}"
        );
        assert_eq!(ex.desktop().total_commands(), before, "{act:?}");
        assert!(ex.log().is_empty(), "{act:?}");
    }
}

/// Без окна программа может жить в трее: сворачивать нечего, а показать её просит повторный запуск.
#[test]
fn a_program_without_a_window_is_launched_to_be_shown() {
    let a = app("notepad");
    for act in ALL {
        let d = FakeDesktop::new();
        d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
        let ex = exec(d);
        match ex.execute(&req(act, 1, &a), &CancelToken::new()) {
            ActionOutcome::AlreadyDone { evidence } if matches!(act, Act::Minimize) => {
                assert!(evidence.is_absent());
                assert_eq!(ex.desktop().total_launches(), 0);
            }
            ActionOutcome::Done { evidence } => {
                assert_eq!(ex.desktop().total_launches(), 1, "{act:?}");
                assert!(holds(ex.desktop(), act, evidence.window), "{act:?}");
            }
            other => unreachable!("{act:?}: {other:?}"),
        }
        assert_eq!(ex.log().pending(), NOTHING);
    }
}

#[test]
fn cancel_before_start_touches_nothing() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        let ex = exec(d);
        let c = CancelToken::new();
        c.cancel();
        let out = ex.execute(&req(act, 1, &a), &c);
        assert_eq!(
            out,
            ActionOutcome::Cancelled {
                before_start: true,
                observed: None
            },
            "{act:?}"
        );
        assert_eq!(ex.desktop().total_commands(), 0);
        assert!(!holds(ex.desktop(), act, w), "{act:?}");
        assert!(ex.log().is_empty());
    }
}

/// Часы, которые подают отмену на первом же ожидании.
struct CancelOnSleep {
    inner: ManualClock,
    token: CancelToken,
}

impl Clock for CancelOnSleep {
    fn now(&self) -> Duration {
        self.inner.now()
    }
    fn sleep(&self, d: Duration) {
        self.token.cancel();
        self.inner.sleep(d);
    }
}

#[test]
fn cancel_during_wait_reports_after_start() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    // Окно вперёд не выйдет, поэтому исполнитель уходит ждать и видит отмену.
    d.refuse_focus();
    let token = CancelToken::new();
    let clock = CancelOnSleep {
        inner: ManualClock::new(),
        token: token.clone(),
    };
    let ex = Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default());
    let out = ex.execute(&req(Act::Focus, 1, &a), &token);
    assert_eq!(
        out,
        ActionOutcome::Cancelled {
            before_start: false,
            observed: None
        }
    );
    assert_eq!(ex.desktop().total_commands(), 1);
    assert!(!holds(ex.desktop(), Act::Focus, w));
    assert_eq!(ex.log().pending(), NOTHING);
}

#[test]
fn repeat_within_dedupe_window_gives_one_command() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        d.add_window(a.clone());
        let ex = exec(d);
        let c = CancelToken::new();
        assert!(matches!(
            ex.execute(&req(act, 1, &a), &c),
            ActionOutcome::Done { .. }
        ));
        assert!(matches!(
            ex.execute(&req(act, 2, &a), &c),
            ActionOutcome::AlreadyDone { .. }
        ));
        assert_eq!(ex.desktop().total_commands(), 1, "{act:?}");
        assert_eq!(ex.log().len(), 1, "{act:?}");
    }
}

#[test]
fn state_changed_by_owner_is_commanded_again_within_dedupe_window() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    let ex = exec(d);
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(Act::Minimize, 1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    // Хозяин сам вернул окно; новая просьба «сверни» должна сработать, а не сослаться на старую.
    assert_eq!(
        ex.desktop().set_state(w, alfred_domain::WindowCmd::Focus),
        Ok(())
    );
    assert!(matches!(
        ex.execute(&req(Act::Minimize, 2, &a), &c),
        ActionOutcome::Done { .. }
    ));
    assert_eq!(ex.desktop().total_commands(), 3);
}

#[test]
fn recover_with_state_in_place_is_already_done_else_unknown() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        let ex = exec(d);
        assert!(ex.log().begin(&req(act, 7, &a)).is_ok());
        let done = ex.recover();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].1, ActionOutcome::Unknown, "{act:?}");
        assert_eq!(ex.desktop().total_commands(), 0, "{act:?}");

        make_hold(ex.desktop(), act, w);
        let before = ex.desktop().total_commands();
        assert!(ex.log().begin(&req(act, 8, &a)).is_ok());
        let done = ex.recover();
        assert!(
            matches!(done[0].1, ActionOutcome::AlreadyDone { .. }),
            "{act:?}"
        );
        assert_eq!(ex.desktop().total_commands(), before);
        assert_eq!(ex.log().pending(), NOTHING);
    }
}

#[test]
fn recover_of_focus_without_window_is_unknown() {
    let a = app("notepad");
    let ex = exec(FakeDesktop::new());
    assert!(ex.log().begin(&req(Act::Focus, 7, &a)).is_ok());
    assert_eq!(ex.recover()[0].1, ActionOutcome::Unknown);
}

#[test]
fn several_windows_minimize_all_but_others_take_the_recent_one() {
    let a = app("chrome");
    let d = FakeDesktop::new();
    let w1 = d.add_window(a.clone());
    let w2 = d.add_window(a.clone());
    let ex = exec(d);
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(Act::Minimize, 1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    assert!(holds(ex.desktop(), Act::Minimize, w1) && holds(ex.desktop(), Act::Minimize, w2));
    for (id, act) in [(2, Act::Maximize), (3, Act::Focus)] {
        let out = ex.execute(&req(act, id, &a), &c);
        assert!(matches!(out, ActionOutcome::Done { .. }), "{act:?} {out:?}");
    }
    assert!(holds(ex.desktop(), Act::Focus, w1) && holds(ex.desktop(), Act::Minimize, w2));
}

#[test]
fn refused_focus_times_out_and_never_claims_success() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.refuse_focus();
    let ex = exec(d);
    let out = ex.execute(&req(Act::Focus, 1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::Timeout));
    assert!(ex.clock().now() >= ExecConfig::default().act_timeout);
}

/// Программа ещё открывалась, и первая команда пропала: рука даёт её ещё раз сама.
#[test]
fn a_lost_command_is_given_once_more() {
    for act in ALL {
        let a = app("notepad");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        d.lose_commands(1);
        let ex = exec(d);
        let out = ex.execute(&req(act, 1, &a), &CancelToken::new());
        assert!(matches!(out, ActionOutcome::Done { .. }), "{act:?} {out:?}");
        assert!(holds(ex.desktop(), act, w), "{act:?}");
    }
}

#[test]
fn maximize_restores_a_minimized_window() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    d.minimize(w);
    let ex = exec(d);
    let out = ex.execute(&req(Act::Maximize, 1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }));
    assert!(holds(ex.desktop(), Act::Maximize, w));
}

#[test]
fn focus_on_minimized_window_restores_it() {
    let a = app("telegram");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    d.minimize(w);
    let ex = exec(d);
    let out = ex.execute(&req(Act::Focus, 1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }));
    assert!(holds(ex.desktop(), Act::Focus, w));
}

#[test]
fn focus_already_front_is_already_done() {
    let a = app("telegram");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    d.set_foreground(w);
    let ex = exec(d);
    let out = ex.execute(&req(Act::Focus, 1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::AlreadyDone { .. }));
    assert_eq!(ex.desktop().total_commands(), 0);
}
