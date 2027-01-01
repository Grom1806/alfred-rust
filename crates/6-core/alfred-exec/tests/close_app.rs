//! «Закрыть программу»: мягкая просьба, проверка, что окон нет, вопрос программы не нажимается.

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{
    BackgroundScript, CloseScript, FakeDesktop, FakeUiHands, LaunchScript, UiRole,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, Origin, Proof,
    TurnId,
};
use alfred_exec::{
    CancelToken, Clock, ExecConfig, Executor, IntentLog, ManualClock, MemoryIntentLog,
};

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте каноническое"))
}

fn req(id: u64, a: &AppId) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind: ActionKind::CloseApp { app: a.clone() },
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

#[test]
fn open_window_is_closed_with_evidence() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    match &out {
        ActionOutcome::Done { evidence } => {
            assert_eq!(evidence.window, w);
            assert!(!evidence.observed.visible);
            assert_eq!(evidence.observed.app, a);
        }
        other => unreachable!("ожидали Done, получили {other:?}"),
    }
    assert_eq!(ex.desktop().closes(&a), 1);
    assert_eq!(ex.desktop().window_count(&a), 0);
    assert_eq!(ex.log().outcome_of(ActionId::new(1)), Some(out));
    assert_eq!(ex.log().pending(), NOTHING);
}

#[test]
fn every_window_of_the_app_gets_the_request() {
    let a = app("chrome");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.add_window(a.clone());
    d.add_window(app("notepad"));
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }));
    assert_eq!(ex.desktop().closes(&a), 2);
    assert_eq!(ex.desktop().window_count(&a), 0);
    // Чужая программа не тронута.
    assert_eq!(ex.desktop().window_count(&app("notepad")), 1);
}

#[test]
fn not_running_is_already_done_without_a_trace() {
    let a = app("notepad");
    let ex = exec(FakeDesktop::new());
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    match out {
        ActionOutcome::AlreadyDone { evidence } => assert!(evidence.is_absent()),
        other => unreachable!("ожидали AlreadyDone, получили {other:?}"),
    }
    assert_eq!(ex.desktop().total_closes(), 0);
    assert!(ex.log().is_empty());
}

#[test]
fn cancel_before_start_touches_nothing() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    let ex = exec(d);
    let c = CancelToken::new();
    c.cancel();
    let out = ex.execute(&req(1, &a), &c);
    assert_eq!(
        out,
        ActionOutcome::Cancelled {
            before_start: true,
            observed: None
        }
    );
    assert_eq!(ex.desktop().total_closes(), 0);
    assert_eq!(ex.desktop().window_count(&a), 1);
    assert!(ex.log().is_empty());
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
fn cancel_during_wait_stops_without_a_second_request() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), CloseScript::Ignores);
    let token = CancelToken::new();
    let clock = CancelOnSleep {
        inner: ManualClock::new(),
        token: token.clone(),
    };
    let ex = Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default());
    let out = ex.execute(&req(1, &a), &token);
    assert_eq!(
        out,
        ActionOutcome::Cancelled {
            before_start: false,
            observed: None
        }
    );
    assert_eq!(ex.desktop().closes(&a), 1);
    assert_eq!(ex.log().pending(), NOTHING);
}

#[test]
fn repeat_within_window_reuses_evidence_and_closes_once() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    let ex = exec(d);
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    match ex.execute(&req(2, &a), &c) {
        ActionOutcome::AlreadyDone { evidence } => assert_eq!(evidence.window, w),
        other => unreachable!("ожидали AlreadyDone, получили {other:?}"),
    }
    assert_eq!(ex.desktop().closes(&a), 1);
    // Второй повтор вхолостую в журнал не попал.
    assert_eq!(ex.log().len(), 1);
}

#[test]
fn reopened_window_is_closed_again_even_within_dedupe_window() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    let ex = exec(d);
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    ex.desktop().add_window(a.clone());
    assert!(matches!(
        ex.execute(&req(2, &a), &c),
        ActionOutcome::Done { .. }
    ));
    assert_eq!(ex.desktop().closes(&a), 2);
}

#[test]
fn save_prompt_is_reported_and_never_answered() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), CloseScript::AsksToSave);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::WaitingForOwner));
    // Окно на месте, просьба одна, а о вопросе хозяин узнаёт раньше общего срока.
    assert_eq!(ex.desktop().window_count(&a), 1);
    assert_eq!(ex.desktop().closes(&a), 1);
    assert!(ex.clock().now() < ExecConfig::default().act_timeout);
    assert_eq!(ex.log().pending(), NOTHING);
}

#[test]
fn ignored_request_times_out() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), CloseScript::Ignores);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::Timeout));
    assert_eq!(ex.desktop().window_count(&a), 1);
}

/// Окно спрятано, программа осталась у часов: окно закрыто, и так и сказано. Вторая просьба закрывает
/// и её.
#[test]
fn a_window_that_went_to_the_tray_is_closed() {
    let a = app("messenger");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), CloseScript::ToTray);
    let ex = exec(d);
    for (still_runs, want) in [(true, Proof::LeftRunning), (false, Proof::Observed)] {
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        assert!(
            matches!(&out, ActionOutcome::Done { evidence } if evidence.proof == want),
            "{out:?}"
        );
        assert_eq!(ex.desktop().is_background(&a), still_runs);
    }
    assert!(ex.clock().now() < Duration::from_secs(1));
}

/// Программа занята закрытием: ждём дольше обычного. Зависшую ещё до просьбы не ждём.
#[test]
fn a_program_busy_closing_is_given_more_time() {
    for (script, hung, closes) in [
        (CloseScript::ClosesAfter(120), false, true),
        (CloseScript::ClosesAfter(1000), false, false),
        (CloseScript::Ignores, true, false),
    ] {
        let a = app("editor");
        let d = FakeDesktop::new();
        let w = d.add_window(a.clone());
        if hung {
            d.set_responsiveness(w, 100, true);
        }
        d.set_close_script(a.clone(), script);
        let ex = exec(d);
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        assert_eq!(matches!(out, ActionOutcome::Done { .. }), closes, "{out:?}");
        let (usual, took) = (ExecConfig::default().act_timeout, ex.clock().now());
        assert_eq!(took > usual, !hung, "{script:?}: {took:?}");
        assert!(took <= Duration::from_secs(15), "{script:?}: {took:?}");
    }
}

/// Магазинная программа спрашивает внутри своего окна, отдельного диалога у неё нет.
#[test]
fn a_question_inside_the_window_waits_for_the_owner() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    d.set_foreground(w);
    d.set_close_script(a.clone(), CloseScript::Ignores);
    let hands = FakeUiHands::new();
    hands.set_dialog_in_focus(&[
        ("Сохранить изменения в «Без имени»?", UiRole::Text),
        ("Сохранить", UiRole::Button),
        ("Не сохранять", UiRole::Button),
    ]);
    let ex = exec(d).with_hands(Arc::new(hands));
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::WaitingForOwner));
    assert!(ex.clock().now() < ExecConfig::default().act_timeout);
}

#[test]
fn dialog_that_stood_before_is_not_a_save_prompt() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    let w = d.add_window(a.clone());
    d.add_dialog(w);
    d.set_close_script(a.clone(), CloseScript::Ignores);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::Timeout));
}

#[test]
fn recover_never_repeats_a_close() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    let ex = exec(d);
    assert!(ex.log().begin(&req(7, &a)).is_ok());
    let done = ex.recover();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].1, ActionOutcome::Unknown);
    assert_eq!(ex.desktop().total_closes(), 0);
    assert_eq!(ex.desktop().window_count(&a), 1);
    assert_eq!(ex.log().pending(), NOTHING);
}

#[test]
fn recover_with_no_windows_is_already_done() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 0 });
    let ex = exec(d);
    assert!(ex.log().begin(&req(7, &a)).is_ok());
    let done = ex.recover();
    assert!(matches!(
        done.as_slice(),
        [(_, ActionOutcome::AlreadyDone { evidence })] if evidence.is_absent()
    ));
    assert_eq!(ex.desktop().total_closes(), 0);
}

#[test]
fn hidden_tray_app_is_closed_when_it_has_no_visible_window() {
    let a = app("rockstar-games-launcher");
    let d = FakeDesktop::new();
    d.add_background(a.clone(), BackgroundScript::ClosesGracefully);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    match out {
        ActionOutcome::Done { evidence } => assert!(evidence.is_absent()),
        other => unreachable!("ожидали Done, получили {other:?}"),
    }
    assert_eq!(ex.desktop().background_asks(), 1);
    assert_eq!(ex.desktop().terminations(), 0);
    assert!(!ex.desktop().is_background(&a));
    assert_eq!(ex.log().pending(), NOTHING);
    // Повтор сразу после закрытия: процесса нет, второй просьбы не будет.
    assert!(matches!(
        ex.execute(&req(2, &a), &CancelToken::new()),
        ActionOutcome::AlreadyDone { .. }
    ));
    assert_eq!(ex.desktop().background_asks(), 1);
}

#[test]
fn hidden_app_that_ignores_the_request_is_ended_by_the_desktop() {
    let a = app("rockstar-games-launcher");
    let d = FakeDesktop::new();
    d.add_background(a.clone(), BackgroundScript::NeedsTerminate);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }));
    assert_eq!(ex.desktop().terminations(), 1);
}

#[test]
fn a_hidden_app_that_stayed_is_not_reported_closed() {
    let a = app("rockstar-games-launcher");
    for (script, told) in [
        (BackgroundScript::Untouchable, FailReason::Timeout),
        // Силой закрытая посреди вопроса, программа потеряла бы несохранённое.
        (BackgroundScript::AsksToSave, FailReason::WaitingForOwner),
    ] {
        let d = FakeDesktop::new();
        d.add_background(a.clone(), script);
        d.add_background(app("other"), BackgroundScript::ClosesGracefully);
        let ex = exec(d);
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        assert_eq!(out, ActionOutcome::Failed(told));
        assert!(ex.desktop().is_background(&a));
        // Чужая скрытая программа не тронута.
        assert!(ex.desktop().is_background(&app("other")));
    }
}

/// Диспетчер задач: программа администратора.
fn admin_app(script: CloseScript) -> (Exec, AppId) {
    let a = app("dispetcher-zadach");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), script);
    (exec(d), a)
}

#[test]
fn an_admin_window_is_closed_only_by_the_helper() {
    let (ex, a) = admin_app(CloseScript::AdminHelped);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }));
    // Помощника нет: отказ о правах администратора, окно на месте.
    let (ex, a) = admin_app(CloseScript::Admin);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = out else {
        unreachable!("ожидали отказ, получили {out:?}")
    };
    assert!(detail.ends_with(alfred_desktop::ELEVATED));
    assert_eq!(ex.desktop().window_count(&a), 1);
}

#[test]
fn a_hung_admin_program_is_stopped_and_the_owner_is_told() {
    let (mut ex, a) = admin_app(CloseScript::AdminHung);
    // Долго сохраняющую программу Windows тоже зовёт зависшей: одного «закрой» мало.
    for told in [
        "закрой фотошоп",
        "закрой фотошоп, но не силой",
        "не закрывай фотошоп силой",
        "лучше не закрывать фотошоп силой",
        "закрой фотошоп, силой не хочу",
        "закрой фотошоп, силой не стоит",
        "фотошоп ещё не совсем завис, закрой",
        "закрой фотошоп, если не завис",
    ] {
        ex.set_told(Some(told), true);
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        assert!(!out.is_success(), "{told}: {out:?}");
        assert_eq!(ex.desktop().window_count(&a), 1);
    }
    // «Не» здесь о неполадке, а не отказ от силы.
    ex.set_told(
        Some("закрой силой фотошоп, он всё равно не закрывается"),
        true,
    );
    let out = ex.execute(&req(2, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert!(matches!(
        ex.take_detail(),
        Some(alfred_exec::Detail::ForceStopped)
    ));
}

#[test]
fn the_helper_is_not_called_after_foreign_text_or_from_the_phone() {
    let owner = |channel| Origin::Owner { channel };
    let model = |foreign_seen| Origin::Model { foreign_seen };
    for (origin, spoken, closes) in [
        (owner(Channel::Voice), Channel::Voice, true),
        (model(false), Channel::Voice, true),
        (owner(Channel::Remote), Channel::Remote, false),
        (model(false), Channel::Remote, false),
        (model(true), Channel::Text, false),
        (Origin::Foreign, Channel::Text, false),
    ] {
        let (mut ex, a) = admin_app(CloseScript::AdminHelped);
        ex.set_channel(spoken);
        let asked = ActionRequest {
            origin,
            ..req(1, &a)
        };
        let _ = ex.execute(&asked, &CancelToken::new());
        assert_eq!(ex.desktop().window_count(&a) == 0, closes, "{origin:?}");
    }
}

#[test]
fn a_question_beside_the_hidden_window_waits_for_the_owner() {
    let a = app("editor");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.set_close_script(a.clone(), CloseScript::HidesAndAsks);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::WaitingForOwner));
}
