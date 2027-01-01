//! Тесты слуха.

use super::*;
use crate::{CleanConfig, FRAME, FakeRecognizer};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Второй распознаватель, который запоминает длину отрезка.
struct Spy(Arc<Mutex<Vec<usize>>>);

impl SecondRecognizer for Spy {
    fn submit(&mut self, pcm: &[i16]) -> Pending {
        self.0.lock().unwrap().push(pcm.len());
        Pending::ready(Some("открой блокнот"))
    }
}

fn voice(frames: usize) -> Vec<i16> {
    (0..frames * FRAME)
        .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
        .collect()
}

fn run(ear: &mut Ear<FakeRecognizer>, pcm: &[i16]) -> Vec<EarEvent> {
    let mut out = Vec::new();
    for f in pcm.chunks(FRAME) {
        ear.push(f, &mut out).unwrap();
    }
    out
}

fn cfg() -> VadConfig {
    VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    }
}

fn rec() -> FakeRecognizer {
    FakeRecognizer::new(&["открой", "открой блокнот"], Some("Открой блокнот"))
}

#[test]
fn second_gets_whole_utterance_after_end_of_turn() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut ear = Ear::with_config(rec(), cfg()).with_second(Box::new(Spy(seen.clone())));
    let mut pcm = vec![0; 4 * FRAME];
    pcm.extend(voice(6));
    pcm.extend(vec![0; 8 * FRAME]);
    let out = run(&mut ear, &pcm);
    // Основной путь отдал финал как обычно.
    assert!(out.iter().any(|e| matches!(e, EarEvent::Final { .. })));
    // Второму ушёл отрезок: предзапись 4 кадра тишины + речь + тишина до конца фразы.
    let sizes = seen.lock().unwrap().clone();
    assert_eq!(sizes.len(), 1);
    assert!(sizes[0] >= 10 * FRAME, "{sizes:?}");
    let p = ear.take_pending().unwrap();
    assert_eq!(p.wait(Duration::ZERO).as_deref(), Some("открой блокнот"));
    assert!(ear.take_pending().is_none());
}

#[test]
fn no_second_means_no_pending() {
    let mut ear = Ear::with_config(rec(), cfg());
    let mut pcm = voice(6);
    pcm.extend(vec![0; 8 * FRAME]);
    run(&mut ear, &pcm);
    assert!(ear.take_pending().is_none());
}

#[test]
fn reset_drops_pending_and_utterance() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut ear = Ear::with_config(rec(), cfg()).with_second(Box::new(Spy(seen)));
    let mut pcm = voice(6);
    pcm.extend(vec![0; 8 * FRAME]);
    run(&mut ear, &pcm);
    ear.reset();
    assert!(ear.take_pending().is_none());
}

#[test]
fn long_utterance_is_not_sent() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut ear = Ear::with_config(rec(), cfg()).with_second(Box::new(Spy(seen.clone())));
    let mut pcm = voice(1100); // 22 с речи
    pcm.extend(vec![0; 8 * FRAME]);
    run(&mut ear, &pcm);
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn cleaner_lifts_quiet_voice_so_vad_hears_it() {
    // Тихий голос (RMS ≈ 120) ниже порога детектора: без чистки фразу не слышно.
    let quiet: Vec<i16> = (0..8 * FRAME)
        .map(|i| if i % 4 < 2 { 120 } else { -120 })
        .collect();
    let mut pcm = vec![1_i16; 6 * FRAME];
    pcm.extend(quiet);
    pcm.extend(vec![1; 8 * FRAME]);
    let mut plain = Ear::with_config(rec(), cfg());
    assert!(run(&mut plain, &pcm).is_empty());
    let mut clean =
        Ear::with_config(rec(), cfg()).with_cleaner(Cleaner::new(CleanConfig::default()));
    let out = run(&mut clean, &pcm);
    assert!(out.contains(&EarEvent::SpeechStarted), "{out:?}");
}
