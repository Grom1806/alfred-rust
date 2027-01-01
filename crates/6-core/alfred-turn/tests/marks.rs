//! Отметки времени: монотонность, точная разность по виртуальным часам, выключатель.

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{AppId, Channel, Origin, Stage, TurnEvent};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{TurnConfig, TurnEngine, TurnInput};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn engine(cfg: TurnConfig) -> Engine {
    let d = FakeDesktop::new();
    let notepad = AppId::new("notepad").unwrap_or_else(|| unreachable!("имя в тесте верное"));
    d.install(notepad, LaunchScript::OpensWindowAfter { polls: 3 });
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
}

fn marks(events: &[TurnEvent]) -> Vec<(Stage, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Mark { stage, at_us, .. } => Some((*stage, *at_us)),
            _ => None,
        })
        .collect()
}

fn at(m: &[(Stage, u64)], s: Stage) -> u64 {
    m.iter()
        .find(|(st, _)| *st == s)
        .map_or_else(|| unreachable!("нет отметки {s:?}"), |(_, us)| *us)
}

fn say(e: &mut Engine) -> Vec<TurnEvent> {
    let input = TurnInput {
        text: "открой блокнот",
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    e.handle(input, &CancelToken::new()).events
}

#[test]
fn marks_are_monotonic_and_ordered() {
    let m = marks(&say(&mut engine(TurnConfig::default())));
    let stages: Vec<Stage> = m.iter().map(|(s, _)| *s).collect();
    assert_eq!(
        stages,
        [
            Stage::Heard,
            Stage::Parsed,
            Stage::PolicyDecided,
            Stage::ActionStarted,
            Stage::ActionDone,
            Stage::Finished
        ]
    );
    assert!(m.windows(2).all(|w| w[0].1 <= w[1].1));
}

#[test]
fn action_span_equals_virtual_wait() {
    let m = marks(&say(&mut engine(TurnConfig::default())));
    let span = at(&m, Stage::ActionDone) - at(&m, Stage::ActionStarted);
    // Ожидание окна двигает только виртуальные часы: время в разборе и защите нулевое.
    assert!(span > 0, "ожидание окна должно сдвинуть часы");
    assert_eq!(at(&m, Stage::Parsed), 0);
    assert_eq!(at(&m, Stage::Finished), span);
}

#[test]
fn marks_off_gives_no_mark_events() {
    let cfg = TurnConfig {
        marks: false,
        ..TurnConfig::default()
    };
    let events = say(&mut engine(cfg));
    assert_eq!(marks(&events).len(), 0);
    assert!(matches!(events.last(), Some(TurnEvent::Finished { .. })));
}

#[test]
fn plan_has_line_and_action_marks() {
    let mut e = engine(TurnConfig::default());
    let r = e.run_plan(["open notepad\n"], false, &CancelToken::new());
    let m = marks(&r.events);
    assert!(m.iter().any(|(s, _)| *s == Stage::PlanLine));
    assert!(at(&m, Stage::ActionDone) > at(&m, Stage::ActionStarted));
    assert!(m.windows(2).all(|w| w[0].1 <= w[1].1));
}
