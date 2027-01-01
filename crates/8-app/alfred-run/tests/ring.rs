//! Звонок в голосовом цикле: «стоп» гасит его без имени, а просьба следом исполняется.
#![allow(clippy::unwrap_used)]

use std::sync::mpsc::channel;

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};
use alfred_run::{AddressingConfig, Around, Horn, LoopEvent, Ring, RingWhat, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::{FakeTts, Manner};

struct Mute;

impl Horn for Mute {
    fn play(&mut self, _pcm: &[i16]) {}
    fn stop(&mut self) {}
}

/// Сказать `text`, пока звенит. Сколько раз открыли хром, звенит ли ещё и что было в цикле.
fn say_over_the_ring(text: &str, typed: bool) -> (u32, bool, Vec<LoopEvent>) {
    let chrome = AppId::new("chrome").unwrap();
    let desktop = FakeDesktop::new();
    desktop.install(chrome.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let engine = TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let around = Around {
        manner: Manner::default(),
        voice: None,
        busy: Box::new(|| false),
    };
    let ring = Ring::new(around, || Some(Box::new(Mute)));
    let ear = Ear::with_config(FakeRecognizer::new(&["стоп", "стоп"], Some(text)), cfg);
    let (tx, events) = channel();
    let mut phrase = typed.then(|| text.to_owned());
    let mut lp = VoiceLoop::new(ear, engine, FakeTts::default(), Some(tx))
        .with_addressing(AddressingConfig::default())
        .with_ring(ring.clone())
        .with_presses(move || phrase.take());
    ring.start(RingWhat::Alarm, "Пора вставать");
    let (_mic, mut frames) = channel();
    for n in 0..20 {
        let loud = !typed && (2..8).contains(&n);
        let wave = |i: usize| if i % 32 < 16 { 6_000 } else { -6_000 };
        let frame: Vec<i16> = (0..FRAME).map(|i| if loud { wave(i) } else { 0 }).collect();
        lp.push(&frame);
        lp.pump(&mut frames);
    }
    let opened = lp.engine().executor().desktop().launches(&chrome);
    (opened, ring.is_on(), events.try_iter().collect())
}

#[test]
fn stop_without_a_name_hushes_only_the_ring_and_a_wish_after_it_is_done() {
    let (opened, rings, events) = say_over_the_ring("Стоп!", false);
    assert!(opened == 0 && !rings);
    assert!(events.contains(&LoopEvent::Ignored));
    assert!(!events.contains(&LoopEvent::Stopped) && !events.contains(&LoopEvent::BargeIn));
    let (opened, rings, _) = say_over_the_ring("Стоп, открой хром", false);
    assert!(opened == 1 && !rings);
    // Печатной пробе и кнопке хватает того же слова.
    let (opened, rings, _) = say_over_the_ring("стоп", true);
    assert!(opened == 0 && !rings);
}
