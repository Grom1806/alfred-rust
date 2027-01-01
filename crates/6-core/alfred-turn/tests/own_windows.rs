//! О чём просьба, пока открыто своё окно Альфреда: о нём или о программе, в которой хозяин работает.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{ActionKind, AppId, Channel, FrontOp, Origin, Pane, PaneOp, Target, TurnEvent};
use alfred_exec::{CancelToken, FakePlayer, ManualClock, MemoryIntentLog};
use alfred_turn::{
    InWindow, OpenWindow, OwnName, OwnWindows, Played, Probe, Shown, TurnConfig, TurnEngine,
    TurnInput,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

/// Окна, которые всё выполняют.
struct Panes(Mutex<Vec<OpenWindow>>);

impl Panes {
    fn all(&self) -> Vec<OpenWindow> {
        let open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.clone()
    }
}

impl OwnWindows for Panes {
    fn run(&self, op: &PaneOp, _: Duration) -> Shown {
        match op {
            PaneOp::Close(_) => Shown::Closed,
            PaneOp::Do(..) => Shown::Did(InWindow {
                name: Some("Чай".into()),
                changed: true,
                missed: Vec::new(),
                asks: Vec::new(),
                handed: false,
                now: "".into(),
            }),
            _ => Shown::Opened("Чай".into()),
        }
    }
    fn names(&self) -> Vec<OwnName> {
        let named = |own: OpenWindow| {
            own.name.map(|name| OwnName {
                name,
                is_open: true,
            })
        };
        self.all().into_iter().filter_map(named).collect()
    }
    fn has_last(&self) -> bool {
        !self.all().is_empty()
    }
    fn show_brain(&self, _: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        Vec::new()
    }
    fn forgot(&self, _: alfred_pocket::Part) {}
    fn open(&self) -> Vec<OpenWindow> {
        self.all()
    }
    fn press_for_him(&self, _: &str) {}
}

/// Впереди Блокнот, а поверх него два своих окна: чай с таймером и покупки.
fn engine() -> Engine {
    let window = |name: &str, brief: &str| OpenWindow {
        name: Some(name.into()),
        is_front: false,
        brief: brief.into(),
    };
    let panes = Panes(Mutex::new(vec![
        window(
            "Чай",
            r#"timer "Чай" running, 9:00 left of 10:00; buttons "Готово""#,
        ),
        window("Покупки", "list 2 rows: хлеб, молоко"),
    ]));
    let desktop = FakeDesktop::new();
    let notepad = AppId::new("notepad").unwrap_or_else(|| unreachable!("имя в тесте верное"));
    desktop.install(notepad.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    desktop.add_window(notepad);
    TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_own_windows(Arc::new(panes))
    .with_own_player(Arc::new(FakePlayer::new(Played::Opened)))
}

/// Что сделал ход, и то же ли заранее сказал разбор по голосу.
fn did(e: &mut Engine, text: &str) -> Option<ActionKind> {
    let heard = match e.probe(text) {
        Probe::Known { kind, .. } => kind,
        Probe::Unknown => None,
    };
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    let reply = e.handle(TurnInput { text, origin }, &CancelToken::new());
    let kind = reply.events.into_iter().find_map(|event| match event {
        TurnEvent::Intent { kind, .. } => Some(kind),
        _ => None,
    });
    assert_eq!(heard, kind, "{text}");
    kind
}

fn own(pane: &str, deeds: &str) -> ActionKind {
    let pane = match pane {
        "player" => Pane::Player,
        name => Pane::Own(Target::new(name)),
    };
    let op = Box::new(PaneOp::Do(pane, Target::new(deeds)));
    ActionKind::OwnWindow { op }
}

#[test]
fn a_bare_request_goes_to_the_window_he_has_just_dealt_with() {
    let mut e = engine();
    let minimize = Some(ActionKind::FrontWindow {
        op: FrontOp::Minimize,
    });
    // Своё окно есть, но речь пока не о нём.
    assert_eq!(did(&mut e, "сверни окно"), minimize);
    let shown = did(&mut e, "покажи окно чай");
    assert!(
        matches!(shown, Some(ActionKind::OwnWindow { .. })),
        "{shown:?}"
    );
    for (said, want) in [
        ("сверни окно", own("Чай", r#"{"low":true}"#)),
        ("сделай побольше", own("Чай", r#"{"size":"more"}"#)),
        (
            "перенеси окно на второй экран",
            own("Чай", r#"{"move":"second screen"}"#),
        ),
        ("прокрути вниз", own("Чай", r#"{"scroll":"down"}"#)),
        ("останови", own("Чай", r#"{"go":false}"#)),
        (
            "сбрось таймер",
            own("Чай", r#"{"of":"timer","reset":true}"#),
        ),
        ("нажми готово", own("Чай", r#"{"press":"готово"}"#)),
        ("нажми старт", own("Чай", r#"{"press":"старт"}"#)),
        // Названо другое окно, плеер или программа.
        ("сверни окно с покупками", own("Покупки", r#"{"low":true}"#)),
        (
            "нажми хлеб в окне с покупками",
            own("Покупки", r#"{"press":"хлеб"}"#),
        ),
        ("сделай плеер побольше", own("player", r#"{"size":"more"}"#)),
    ] {
        assert_eq!(did(&mut e, said), Some(want), "{said}");
    }
    let said = "сверни блокнот";
    let kind = did(&mut e, said);
    assert!(
        matches!(kind, Some(ActionKind::MinimizeApp { .. })),
        "{kind:?}"
    );
}

/// Окно с таймером зовут по тому, что в нём, а пауза бывает только у него.
#[test]
fn a_window_is_known_by_what_it_holds() {
    let mut e = engine();
    // С окном ещё не имели дела: «останови таймер» пока о таймере самого Альфреда.
    let kind = e.probe("останови таймер");
    let timers = |kind: &ActionKind| matches!(kind, ActionKind::Timers { .. });
    assert!(
        matches!(&kind, Probe::Known { kind: Some(kind), .. } if timers(kind)),
        "{kind:?}"
    );
    for (said, want) in [
        ("окно с таймером вправо", own("Чай", r#"{"move":"right"}"#)),
        (
            "поставь таймер на паузу",
            own("Чай", r#"{"of":"timer","go":false}"#),
        ),
    ] {
        assert_eq!(did(&mut e, said), Some(want), "{said}");
    }
}
