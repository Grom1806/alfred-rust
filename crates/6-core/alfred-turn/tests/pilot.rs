//! Восемь сценариев пилота на поддельном столе и виртуальных часах.

use std::time::Duration;

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, DenyReason, FailReason,
    Origin, PolicyDecision, ProtectionLevel, TurnEvent, TurnId,
};
use alfred_exec::{CancelToken, Clock, IntentLog, ManualClock, MemoryIntentLog};
use alfred_turn::{TurnConfig, TurnEngine, TurnInput, TurnReply};

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

const OWNER: Origin = Origin::Owner {
    channel: Channel::Text,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn desktop(script: LaunchScript) -> FakeDesktop {
    let d = FakeDesktop::new();
    d.install(app("notepad"), script);
    d
}

fn engine_with(d: FakeDesktop, cfg: TurnConfig) -> Engine {
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
}

fn engine(script: LaunchScript) -> Engine {
    engine_with(desktop(script), TurnConfig::default())
}

fn say(e: &mut Engine, text: &str, origin: Origin) -> TurnReply {
    e.handle(InputOf::new(text, origin).0, &CancelToken::new())
}

struct InputOf<'a>(TurnInput<'a>);
impl<'a> InputOf<'a> {
    fn new(text: &'a str, origin: Origin) -> Self {
        Self(TurnInput { text, origin })
    }
}

fn outcome(r: &TurnReply) -> Option<&ActionOutcome> {
    r.events.iter().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    })
}

fn launches(e: &Engine) -> u32 {
    e.executor().desktop().launches(&app("notepad"))
}

fn opens(polls: u32) -> LaunchScript {
    LaunchScript::OpensWindowAfter { polls }
}

#[test]
fn s1_closed_notepad_opens_once() {
    let mut e = engine(opens(1));
    let r = say(&mut e, "открой блокнот", OWNER);
    assert_eq!(launches(&e), 1);
    assert!(matches!(outcome(&r), Some(ActionOutcome::Done { .. })));
    assert_eq!(r.text, "Открыл Блокнот.");
    assert!(!r.needs_brain && r.pending_consent.is_none() && r.tail.is_none());
}

#[test]
fn s2_an_open_window_is_shown_not_launched() {
    let d = desktop(opens(0));
    d.set_foreground(d.add_window(app("notepad")));
    let mut e = engine_with(d, TurnConfig::default());
    let r = say(&mut e, "открой блокнот", OWNER);
    assert!(matches!(
        outcome(&r),
        Some(ActionOutcome::AlreadyDone { .. })
    ));
    assert_eq!(r.text, "Блокнот уже открыт.");
    assert_eq!(launches(&e), 0);

    let d = desktop(opens(0));
    let recent = d.add_window(app("notepad"));
    d.set_title(recent, "отчёт.txt");
    let second = d.add_window(app("notepad"));
    d.set_title(second, "список.txt");
    let mut e = engine_with(d, TurnConfig::default());
    let r = say(&mut e, "открой блокнот", OWNER);
    // Хозяин знает, что лист не новый; имя документа вслух не звучит.
    assert_eq!(
        r.text,
        "Блокнот уже был открыт, показал окно. Окон 2, взял последнее."
    );
    assert_eq!(launches(&e), 0);
}

#[test]
fn s3_stable_partials_start_early_and_final_reuses() {
    let mut e = engine(opens(1));
    let c = CancelToken::new();
    assert_eq!(
        e.handle_partial("открой блокнот", OWNER, &c),
        [] as [alfred_domain::TurnEvent; 0]
    );
    assert_eq!(launches(&e), 0, "первое частичное ещё не устойчиво");
    assert_ne!(
        e.handle_partial("открой блокнот", OWNER, &c),
        [] as [alfred_domain::TurnEvent; 0]
    );
    assert_eq!(launches(&e), 1);
    let r = say(&mut e, "открой notepad.exe", OWNER);
    assert_eq!(launches(&e), 1);
    assert!(
        r.events
            .iter()
            .any(|x| matches!(x, TurnEvent::EarlyReused { .. }))
    );
    assert_eq!(r.text, "Открыл Блокнот.");

    // Позже, когда окно дедупликации прошло, новая просьба не дублирует запуск.
    e.executor().clock().advance(Duration::from_secs(60));
    let r = say(&mut e, "открой блокнот", OWNER);
    assert!(outcome(&r).is_some_and(ActionOutcome::is_success));
    assert_eq!(launches(&e), 1);
}

#[test]
fn s3_early_result_is_dropped_when_final_differs() {
    let d = desktop(opens(0));
    d.install(app("calculator"), opens(0));
    let mut e = engine_with(d, TurnConfig::default());
    let c = CancelToken::new();
    e.handle_partial("открой блокнот", OWNER, &c);
    e.handle_partial("открой блокнот", OWNER, &c);
    let r = say(&mut e, "открой калькулятор", OWNER);
    assert!(
        !r.events
            .iter()
            .any(|x| matches!(x, TurnEvent::EarlyReused { .. }))
    );
    assert_eq!(e.executor().desktop().launches(&app("calculator")), 1);
    // Ранний результат потрачен: блокнот снова не запускается, окно уже есть.
    let r = say(&mut e, "открой блокнот", OWNER);
    assert!(
        !r.events
            .iter()
            .any(|x| matches!(x, TurnEvent::EarlyReused { .. }))
    );
    assert_eq!(launches(&e), 1);
}

#[test]
fn early_start_respects_origin_and_flag() {
    let c = CancelToken::new();
    let mut e = engine(opens(0));
    for _ in 0..2 {
        e.handle_partial("открой блокнот", Origin::Foreign, &c);
    }
    assert_eq!(launches(&e), 0);

    let cfg = TurnConfig {
        early_start: false,
        ..TurnConfig::default()
    };
    let mut e = engine_with(desktop(opens(0)), cfg);
    for _ in 0..2 {
        e.handle_partial("открой блокнот", OWNER, &c);
    }
    assert_eq!(launches(&e), 0);
}

#[test]
fn s4_tail_is_returned_without_consent() {
    let mut e = engine(opens(0));
    let r = say(&mut e, "открой блокнот и потом напиши привет", OWNER);
    assert_eq!(launches(&e), 1);
    assert_eq!(r.tail.as_deref(), Some("напиши привет"));
    assert!(r.pending_consent.is_none() && !r.needs_brain);
}

#[test]
fn s5_cancel_before_handle_launches_nothing() {
    let mut e = engine(opens(0));
    let c = CancelToken::new();
    c.cancel();
    let r = e.handle(
        TurnInput {
            text: "открой блокнот",
            origin: OWNER,
        },
        &c,
    );
    assert_eq!(launches(&e), 0);
    assert_eq!(r.text, "Остановил.");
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
fn s5_cancel_during_wait_stops_and_does_not_relaunch() {
    let token = CancelToken::new();
    let clock = CancelOnSleep {
        inner: ManualClock::new(),
        token: token.clone(),
    };
    let mut e = TurnEngine::new(
        desktop(opens(3)),
        clock,
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let input = TurnInput {
        text: "открой блокнот",
        origin: OWNER,
    };
    let r = e.handle(input, &token);
    assert!(matches!(
        outcome(&r),
        Some(ActionOutcome::Cancelled {
            before_start: false,
            ..
        })
    ));
    assert!(r.text.starts_with("Остановил"));
    let r = e.handle(input, &token);
    assert_eq!(e.executor().desktop().launches(&app("notepad")), 1);
    assert_eq!(r.text, "Остановил.");
}

#[test]
fn s6_wrong_window_and_timeout_never_say_opened() {
    let mut e = engine(LaunchScript::OpensOther {
        app: app("calculator"),
    });
    let r = say(&mut e, "открой блокнот", OWNER);
    assert!(r.text.contains("не то") && !r.text.contains("Открыл"));
    assert!(matches!(
        outcome(&r),
        Some(ActionOutcome::Failed(FailReason::WrongTarget { .. }))
    ));

    let mut e = engine(LaunchScript::NothingAppears);
    let r = say(&mut e, "открой блокнот", OWNER);
    assert_eq!(
        outcome(&r),
        Some(&ActionOutcome::Failed(FailReason::Timeout))
    );
    assert!(r.text.contains("не появилось") && !r.text.contains("Открыл"));
}

fn crashed_request() -> ActionRequest {
    ActionRequest {
        id: ActionId::new(900),
        turn: TurnId::new(900),
        kind: ActionKind::OpenApp {
            app: app("notepad"),
        },
        origin: OWNER,
    }
}

#[test]
fn s7_recover_with_window_is_already_done() {
    let d = desktop(opens(0));
    d.add_window(app("notepad"));
    let e = engine_with(d, TurnConfig::default());
    assert!(e.executor().log().begin(&crashed_request()).is_ok());
    let events = e.recover();
    assert!(matches!(
        events.as_slice(),
        [TurnEvent::Outcome {
            outcome: ActionOutcome::AlreadyDone { .. },
            ..
        }]
    ));
    assert_eq!(launches(&e), 0);
}

#[test]
fn s7_recover_without_window_is_unknown() {
    let e = engine(opens(0));
    assert!(e.executor().log().begin(&crashed_request()).is_ok());
    let events = e.recover();
    assert!(matches!(
        events.as_slice(),
        [TurnEvent::Outcome {
            outcome: ActionOutcome::Unknown,
            ..
        }]
    ));
    assert_eq!(launches(&e), 0);
    assert_eq!(e.recover(), [] as [alfred_domain::TurnEvent; 0]);
}

#[test]
fn s8_foreign_and_tainted_model_are_denied() {
    for origin in [Origin::Foreign, Origin::Model { foreign_seen: true }] {
        let mut e = engine(opens(0));
        let r = say(&mut e, "открой блокнот", origin);
        assert_eq!(e.executor().desktop().total_launches(), 0);
        assert!(r.events.iter().any(|x| matches!(
            x,
            TurnEvent::Policy {
                decision: PolicyDecision::Deny(DenyReason::ForeignOrigin),
                ..
            }
        )));
        assert_eq!(r.text, "Это просьба из чужого текста, не выполняю.");
        assert!(outcome(&r).is_none());
    }
}

#[test]
fn careful_level_still_allows_opening() {
    let cfg = TurnConfig {
        protection: ProtectionLevel::Careful,
        ..TurnConfig::default()
    };
    let mut e = engine_with(desktop(opens(0)), cfg);
    let r = say(&mut e, "открой блокнот", OWNER);
    assert!(r.events.iter().any(|x| matches!(
        x,
        TurnEvent::Policy {
            decision: PolicyDecision::Allow,
            ..
        }
    )));
    assert_eq!(launches(&e), 1);
}

#[test]
fn unknown_phrase_goes_to_brain_without_desktop_calls() {
    let mut e = engine(opens(0));
    let r = say(&mut e, "как дела", OWNER);
    assert!(r.needs_brain && r.text.is_empty());
    assert!(
        r.events
            .iter()
            .any(|e| matches!(e, TurnEvent::NotUnderstood { .. }))
    );
    assert_eq!(e.executor().desktop().total_launches(), 0);
}
