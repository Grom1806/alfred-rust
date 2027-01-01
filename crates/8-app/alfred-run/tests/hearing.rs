//! Понимание плохой дикции: исправления, второе мнение, переспрос и обучение на поправках.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{ActionKind, AppId, TurnEvent};
use alfred_ear::{Ear, EarError, FRAME, Pending, Recognizer, SecondRecognizer, VadConfig};
use alfred_run::{AudioFrame, LoopEvent, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;

/// Распознаватель, у которого на каждую фразу свой финальный текст.
struct Script {
    finals: VecDeque<&'static str>,
}

impl Recognizer for Script {
    fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        None
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        Ok(self.finals.pop_front().map(Into::into))
    }
    fn reset(&mut self) {}
}

/// Второй распознаватель с заранее известными ответами.
struct Second {
    answers: VecDeque<Option<&'static str>>,
}

impl SecondRecognizer for Second {
    fn submit(&mut self, _: &[i16]) -> Pending {
        if let Some(t) = self.answers.pop_front().flatten() {
            Pending::ready(Some(t))
        } else {
            // Ответа не будет: отправитель жив, но молчит.
            let (tx, p) = Pending::channel();
            std::mem::forget(tx);
            p
        }
    }
}

type Loop = VoiceLoop<Script, FakeTts, FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap()
}

/// Стол: все три программы устанавливаемы; окна уже открыты только у `open`.
fn engine(open: &[&str]) -> TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog> {
    let desktop = FakeDesktop::new();
    for a in ["notepad", "chrome", "calculator"] {
        desktop.install(app(a), LaunchScript::OpensWindowAfter { polls: 1 });
    }
    for a in open {
        desktop.add_window(app(a));
    }
    TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

fn make(
    finals: &[&'static str],
    second: Option<Vec<Option<&'static str>>>,
    open: &[&str],
) -> (Loop, Receiver<LoopEvent>) {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let mut ear = Ear::with_config(
        Script {
            finals: finals.iter().copied().collect(),
        },
        cfg,
    );
    if let Some(a) = second {
        ear = ear.with_second(Box::new(Second { answers: a.into() }));
    }
    let (tx, rx) = channel();
    (
        VoiceLoop::new(ear, engine(open), FakeTts::default(), Some(tx)),
        rx,
    )
}

fn phrase() -> Vec<AudioFrame> {
    let voice = (0..FRAME)
        .map(|i| if i % 4 < 2 { 6000i16 } else { -6000 })
        .collect::<Vec<_>>();
    let mut v: Vec<AudioFrame> = Vec::new();
    v.extend((0..2).map(|_| vec![0i16; FRAME].into_boxed_slice()));
    v.extend((0..6).map(|_| voice.clone().into_boxed_slice()));
    v.extend((0..8).map(|_| vec![0i16; FRAME].into_boxed_slice()));
    v
}

/// Несколько фраз подряд.
fn phrases(n: usize) -> Vec<AudioFrame> {
    (0..n).flat_map(|_| phrase()).collect()
}

fn run(lp: Loop, frames: Vec<AudioFrame>) -> Loop {
    let (tx, rx): (Sender<AudioFrame>, Receiver<AudioFrame>) = channel();
    let handle = lp.spawn(rx);
    for f in frames {
        tx.send(f).unwrap();
    }
    drop(tx);
    handle.join().unwrap()
}

fn events(rx: &Receiver<LoopEvent>) -> Vec<LoopEvent> {
    rx.try_iter().collect()
}

fn intents(ev: &[LoopEvent]) -> Vec<ActionKind> {
    ev.iter()
        .filter_map(|e| match e {
            LoopEvent::Turn(TurnEvent::Intent { kind, .. }) => Some(kind.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn learns_from_a_rephrase_and_applies_it_next_time() {
    // 1: слух написал нечто, код не понял. 2: хозяин повторил. 3: то же нечто, теперь понятно.
    let (lp, rx) = make(
        &[
            "открой пукнот",
            "нет я сказал открой блокнот",
            "открой пукнот",
        ],
        None,
        &[],
    );
    let lp = run(lp, phrases(3));
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::NotUnderstood), "{ev:?}");
    assert!(ev.contains(&LoopEvent::Learned { pairs: 1 }), "{ev:?}");
    assert_eq!(lp.hearing().learned_len(), 1);
    // Второй и третий ходы открыли блокнот: оба раза Intent OpenApp notepad.
    let opened = intents(&ev)
        .into_iter()
        .filter(|k| {
            *k == ActionKind::OpenApp {
                app: app("notepad"),
            }
        })
        .count();
    assert_eq!(opened, 2, "{ev:?}");
}

#[test]
fn nothing_is_learned_without_a_correction() {
    let (lp, rx) = make(&["открой пукнот", "закрой калькулятор"], None, &[]);
    let lp = run(lp, phrases(2));
    let ev = events(&rx);
    assert!(
        !ev.iter().any(|e| matches!(e, LoopEvent::Learned { .. })),
        "{ev:?}"
    );
    assert_eq!(lp.hearing().learned_len(), 0);
}

#[test]
fn trivial_primary_does_not_wait_for_second() {
    // Основной понят и безобиден (открыть): второе мнение молчит, а цикл не ждёт.
    let (lp, rx) = make(&["открой блокнот"], Some(vec![None]), &[]);
    let t = Instant::now();
    let lp = run(lp, phrase());
    assert!(
        t.elapsed() < Duration::from_millis(250),
        "{:?}",
        t.elapsed()
    );
    let ev = events(&rx);
    assert!(
        !ev.iter()
            .any(|e| matches!(e, LoopEvent::SecondOpinion { .. }))
    );
    assert_eq!(
        lp.engine().executor().desktop().launches(&app("notepad")),
        1
    );
}

#[test]
fn disagreeing_second_on_risky_action_asks_one_short_question_then_accepts_one_word() {
    let (lp, rx) = make(
        &["закрой хром", "блокнот"],
        Some(vec![Some("закрой блокнот"), None]),
        &["chrome", "notepad"],
    );
    let lp = run(lp, phrases(2));
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::Clarify), "{ev:?}");
    assert!(
        ev.contains(&LoopEvent::SecondOpinion { agreed: false }),
        "{ev:?}"
    );
    let chunks = lp.speaker().tts().chunks();
    assert_eq!(chunks[0], "Хром или блокнот?", "{chunks:?}");
    // Закрыт блокнот (ответ хозяина), а хром не тронут.
    let desk = lp.engine().executor().desktop();
    assert_eq!(desk.closes(&app("notepad")), 1);
    assert_eq!(desk.closes(&app("chrome")), 0);
}

#[test]
fn agreeing_second_runs_without_question() {
    let (lp, rx) = make(
        &["закрой хром"],
        Some(vec![Some("закрой хром")]),
        &["chrome"],
    );
    let lp = run(lp, phrase());
    let ev = events(&rx);
    assert!(!ev.contains(&LoopEvent::Clarify), "{ev:?}");
    assert!(
        ev.contains(&LoopEvent::SecondOpinion { agreed: true }),
        "{ev:?}"
    );
    assert_eq!(lp.engine().executor().desktop().closes(&app("chrome")), 1);
}

#[test]
fn unreadable_primary_uses_second_opinion() {
    // Основной написал абракадабру, второй понятно: берём понятное, вопроса нет.
    let (lp, rx) = make(&["ааа бббб"], Some(vec![Some("открой блокнот")]), &[]);
    let lp = run(lp, phrase());
    let ev = events(&rx);
    assert!(!ev.contains(&LoopEvent::Clarify));
    assert_eq!(
        lp.engine().executor().desktop().launches(&app("notepad")),
        1
    );
}

#[test]
fn reversible_disagreement_goes_with_primary_without_question() {
    // Открыть блокнот или калькулятор: обе обратимы, спрашивать нечего.
    let (lp, rx) = make(
        &["открой блокнот"],
        Some(vec![Some("открой калькулятор")]),
        &[],
    );
    let lp = run(lp, phrase());
    assert!(!events(&rx).contains(&LoopEvent::Clarify));
    assert_eq!(
        lp.engine().executor().desktop().launches(&app("notepad")),
        1
    );
    assert_eq!(
        lp.engine()
            .executor()
            .desktop()
            .launches(&app("calculator")),
        0
    );
}

#[test]
fn ignored_reply_is_a_normal_phrase() {
    // После вопроса хозяин сказал другое: вопрос забыт, фраза идёт как обычная.
    let (lp, _rx) = make(
        &["закрой хром", "открой калькулятор"],
        Some(vec![Some("закрой блокнот"), None]),
        &["chrome", "notepad"],
    );
    let lp = run(lp, phrases(2));
    let desk = lp.engine().executor().desktop();
    assert_eq!(desk.launches(&app("calculator")), 1);
    assert_eq!(desk.closes(&app("chrome")), 0);
}

/// Короткий конец фразы режет просьбу на паузе: вторая половина обязана прийти новым ходом и
/// исполниться, даже если хозяин договаривает её поверх ответа.
#[test]
fn second_half_after_a_mid_phrase_pause_is_not_lost() {
    for rest in [
        "и закрой хром",
        "а потом закрой хром",
        "после этого закрой хром",
    ] {
        let (lp, rx) = make(&["открой блокнот", rest], None, &["chrome"]);
        let lp = run(lp, phrases(2));
        let desk = lp.engine().executor().desktop();
        let ev = events(&rx);
        assert_eq!(desk.launches(&app("notepad")), 1, "{rest}: {ev:?}");
        assert_eq!(desk.closes(&app("chrome")), 1, "{rest}: {ev:?}");
    }
}

/// Слух срезает «нет, не то» с начала, а движку эти слова нужны: поправлена прошлая просьба.
#[test]
fn a_spoken_correction_is_applied_to_the_previous_request() {
    let (lp, rx) = make(&["открой блокнот", "нет не то калькулятор"], None, &[]);
    run(lp, phrases(2));
    assert_eq!(
        intents(&events(&rx)),
        [
            ActionKind::OpenApp {
                app: app("notepad")
            },
            ActionKind::OpenApp {
                app: app("calculator")
            },
        ]
    );
}
