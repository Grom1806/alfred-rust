//! Напоминание, поверх которого говорили, повторяется.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use alfred_desktop::FakeDesktop;
use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};
use alfred_run::{AddressingConfig, Notice, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::{SoundProbe, Tts, VoiceError};

/// Голос, который звучит, пока его не оборвут.
#[derive(Clone, Default)]
struct Voice {
    said: Arc<Mutex<Vec<String>>>,
    sounds: Arc<AtomicBool>,
}

impl Tts for Voice {
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.sounds.store(true, Relaxed);
        Ok(())
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.said.lock().unwrap().push(text.to_owned());
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {
        self.sounds.store(false, Relaxed);
    }
    fn sound_probe(&self) -> Option<SoundProbe> {
        let sounds = Arc::clone(&self.sounds);
        Some(Box::new(move || Some(sounds.load(Relaxed))))
    }
}

/// Напомнить и каждый раз говорить поверх `over`. Что прозвучало за пять таких кругов.
fn said_when(over: &str, notice: Notice) -> Vec<String> {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(FakeRecognizer::new(&[over, over], Some(over)), cfg);
    let engine = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let voice = Voice::default();
    let (start, secs) = (Instant::now(), Arc::new(AtomicU64::new(0)));
    let clock = Arc::clone(&secs);
    let (notices, rx) = channel();
    notices.send(notice).unwrap();
    let mut lp = VoiceLoop::new(ear, engine, voice.clone(), None)
        .with_addressing(AddressingConfig::default())
        .with_notices(rx)
        .with_clock(move || start + Duration::from_secs(clock.load(Relaxed)));
    let (_tx, mut frames) = channel();
    let mut feed = |pcm: Vec<i16>| {
        lp.push(&pcm);
        lp.pump(&mut frames);
    };
    let loud: Vec<i16> = (0..FRAME)
        .map(|i| if i % 4 < 2 { 6_000 } else { -6_000 })
        .collect();
    for _ in 0..5 {
        feed(vec![0; FRAME]);
        for n in 0..14 {
            // Реплика кончается раньше, чем хозяин договорит.
            if n == 4 {
                voice.sounds.store(false, Relaxed);
            }
            feed(if n < 6 { loud.clone() } else { vec![0; FRAME] });
        }
        secs.fetch_add(3, Relaxed);
    }
    let said = voice.said.lock().unwrap();
    said.iter().map(|s| s.trim().to_owned()).collect()
}

#[test]
fn a_reminder_he_talked_over_is_repeated_twice_and_an_answered_one_is_not() {
    let remind = || Notice::Remind("Позвонить маме.".to_owned());
    let again = "Повторю: Позвонить маме.";
    assert_eq!(
        said_when("алло да я сейчас подойду", remind()),
        ["Позвонить маме.", again, again]
    );
    // «Понял» значит, что услышал; свой голос из колонок это не хозяин.
    for heard in ["понял", "стоп", "позвонить маме"] {
        assert_eq!(said_when(heard, remind()), ["Позвонить маме."], "{heard}");
    }
    // Остальное говорится один раз.
    let once = Notice::Once("Скачалось.".to_owned());
    assert_eq!(said_when("алло да я сейчас", once), ["Скачалось."]);
}
