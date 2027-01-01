//! Правило «кому сказано» в голосовом цикле: имя, чужая речь, «стоп» без имени.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::sync::mpsc::{Receiver, Sender, channel};

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, EarError, FRAME, FakeRecognizer, Recognizer, VadConfig};
use alfred_run::{AddressingConfig, AudioFrame, LoopEvent, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;

/// Кадры идут быстрее реального времени, поэтому выдержка гипотезы в тестах нулевая.
const ZERO: std::time::Duration = std::time::Duration::ZERO;

type Loop = VoiceLoop<FakeRecognizer, FakeTts, FakeDesktop, ManualClock, MemoryIntentLog>;

fn notepad() -> AppId {
    AppId::new("notepad").unwrap()
}

fn engine() -> TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog> {
    let desktop = FakeDesktop::new();
    desktop.install(notepad(), LaunchScript::OpensWindowAfter { polls: 1 });
    TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

fn make(script: &[&str], final_text: &str) -> (Loop, Receiver<LoopEvent>) {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(FakeRecognizer::new(script, Some(final_text)), cfg);
    let (tx, rx) = channel();
    (
        VoiceLoop::new(ear, engine(), FakeTts::default(), Some(tx))
            .with_holds(ZERO, ZERO)
            .with_addressing(AddressingConfig::default()),
        rx,
    )
}

fn silence(frames: usize) -> impl Iterator<Item = AudioFrame> {
    (0..frames).map(|_| vec![0i16; FRAME].into_boxed_slice())
}

fn voice(frames: usize) -> impl Iterator<Item = AudioFrame> {
    (0..frames).map(|_| {
        (0..FRAME)
            .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
            .collect::<Vec<i16>>()
            .into_boxed_slice()
    })
}

/// Целая фраза: тишина, голос, тишина дольше предела.
fn phrase() -> Vec<AudioFrame> {
    silence(2).chain(voice(6)).chain(silence(8)).collect()
}

/// Прогнать кадры через цикл на его потоке; цикл возвращается после закрытия звука.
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

fn say(text: &'static str) -> [&'static str; 2] {
    [text, text]
}

#[test]
fn foreign_speech_without_name_is_ignored() {
    let (lp, rx) = make(&say("открой блокнот"), "Открой блокнот");
    let lp = run(lp, phrase());
    assert_eq!(lp.engine().executor().desktop().total_launches(), 0);
    assert!(events(&rx).contains(&LoopEvent::Ignored));
}

#[test]
fn name_makes_it_a_command_even_when_misheard() {
    for text in ["Альфред, открой блокнот", "Алфред открой блокнот"]
    {
        let (lp, _rx) = make(&say(text), text);
        let lp = run(lp, phrase());
        assert_eq!(
            lp.engine().executor().desktop().launches(&notepad()),
            1,
            "{text}"
        );
    }
}

#[test]
fn the_call_key_replaces_the_name() {
    let (lp, _rx) = make(&say("открой блокнот"), "Открой блокнот");
    let (press, calls) = channel();
    press.send(()).unwrap();
    let lp = run(lp.with_calls(calls), phrase());
    assert_eq!(lp.engine().executor().desktop().launches(&notepad()), 1);
}

#[test]
fn stop_works_without_name() {
    let (lp, rx) = make(&["стоп", "стоп"], "Стоп!");
    let lp = run(lp, phrase());
    assert_eq!(lp.engine().executor().desktop().total_launches(), 0);
    assert!(events(&rx).contains(&LoopEvent::Stopped));
}

/// Слух, у которого у каждой фразы свой текст.
struct Phrases(Vec<&'static str>);

impl Recognizer for Phrases {
    fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        self.0.first().copied()
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        Ok(Some(self.0.remove(0).into()))
    }
    fn reset(&mut self) {}
}

/// Разговор: фразы через `gap` кадров тишины. Итог: сколько раз слух сказал «не нам».
fn talk(phrases: &[&'static str], gap: usize) -> (usize, Vec<LoopEvent>) {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(Phrases(phrases.to_vec()), cfg);
    let (tx, rx) = channel();
    let mut lp = VoiceLoop::new(ear, engine(), FakeTts::default(), Some(tx))
        .with_holds(ZERO, ZERO)
        .with_addressing(AddressingConfig::default());
    let (_keep, mut frames) = channel::<AudioFrame>();
    for _ in phrases {
        for f in silence(gap).chain(voice(6)).chain(silence(8)) {
            lp.push(&f);
            lp.pump(&mut frames);
        }
    }
    let ev = events(&rx);
    (ev.iter().filter(|e| **e == LoopEvent::Ignored).count(), ev)
}

#[test]
fn after_a_spoken_answer_the_next_phrase_needs_no_name() {
    // 3 с тишины: ответ «Открыл Блокнот.» по оценке уже отзвучал, окно ещё открыто.
    let (ignored, _) = talk(&["альфред открой блокнот", "открой блокнот"], 150);
    assert_eq!(ignored, 0);
    // Через 12 с окно закрыто.
    let (ignored, _) = talk(&["альфред открой блокнот", "открой блокнот"], 750);
    assert_eq!(ignored, 1);
}

/// Пять понятых просьб подряд без имени: живой разговор не обрывается на четвёртой.
#[test]
fn understood_requests_in_a_row_need_no_name() {
    let mut phrases = vec!["альфред открой блокнот"];
    phrases.extend(["открой блокнот"; 5]);
    assert_eq!(talk(&phrases, 150).0, 0);
    // Непонятное (ролик рядом) счёт не обнуляет.
    let mut phrases = vec!["альфред открой блокнот"];
    phrases.extend(["сегодня в эфире"; 5]);
    assert_eq!(talk(&phrases, 150).0, 2);
}

/// Обрывки ролика после ответа не доходят до мозга, короткие слова и цифры доходят.
#[test]
fn scraps_of_foreign_speech_are_not_requests() {
    let after = |said| talk(&["альфред открой блокнот", said], 150).0;
    for scrap in ["э", "и в", "мо"] {
        assert_eq!(after(scrap), 1, "{scrap}");
    }
    for word in ["да", "нет", "ещё", "верни", "5", "альфред э"] {
        assert_eq!(after(word), 0, "{word}");
    }
}

#[test]
fn speech_over_the_answer_does_not_interrupt_it() {
    let (ignored, ev) = talk(&["альфред открой блокнот", "сегодня в эфире"], 2);
    assert_eq!(ignored, 1);
    assert!(!ev.contains(&LoopEvent::BargeIn));
}

#[test]
fn sleep_ignores_everything_until_called_by_name() {
    let (ignored, ev) = talk(
        &[
            "альфред не слушай",
            "открой блокнот",
            "альфред слушай",
            "открой блокнот",
        ],
        150,
    );
    assert_eq!(ignored, 1);
    assert!(ev.contains(&LoopEvent::Listening { on: false }));
    assert!(ev.contains(&LoopEvent::Listening { on: true }));
}

/// Синтезатор, который знает, звучит ли его голос.
struct Speaking(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl alfred_voice::Tts for Speaking {
    fn begin(&mut self) -> Result<(), alfred_voice::VoiceError> {
        Ok(())
    }
    fn speak_chunk(&mut self, _: &str) -> Result<(), alfred_voice::VoiceError> {
        self.0.store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }
    fn end(&mut self) -> Result<(), alfred_voice::VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
    fn sound_probe(&self) -> Option<alfred_voice::SoundProbe> {
        let on = std::sync::Arc::clone(&self.0);
        Some(Box::new(move || {
            Some(on.load(std::sync::atomic::Ordering::Acquire))
        }))
    }
}

/// Пауза посреди просьбы, а Альфред уже отвечает на её начало: остальное не теряется.
#[test]
fn the_rest_of_a_request_said_over_the_answer_is_heard() {
    for (more, barged) in [
        ("и открой блокнот", false),
        ("хотя нет лучше калькулятор", true),
    ] {
        let (ignored, ev) = talk(&["альфред открой блокнот", more], 2);
        assert_eq!(ignored, 0, "{more}");
        assert_eq!(ev.contains(&LoopEvent::BargeIn), barged, "{more}");
    }
}

#[test]
fn own_voice_is_judged_by_the_player_not_by_the_text_length() {
    let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(
        Phrases(vec![
            "альфред открой блокнот",
            "открой блокнот",
            "открой блокнот",
        ]),
        cfg,
    );
    let (tx, rx) = channel();
    let mut lp = VoiceLoop::new(ear, engine(), Speaking(on.clone()), Some(tx))
        .with_holds(ZERO, ZERO)
        .with_addressing(AddressingConfig::default());
    let (_keep, mut frames) = channel::<AudioFrame>();
    let mut feed = |gap: usize| {
        for f in silence(gap).chain(voice(6)).chain(silence(8)) {
            lp.push(&f);
            lp.pump(&mut frames);
        }
        events(&rx).contains(&LoopEvent::Ignored)
    };
    assert!(!feed(2));
    // 20 с спустя голос всё ещё звучит (оценка по тексту давно вышла): хвост из колонок не команда.
    assert!(feed(1000));
    // Смолк: окно открывается от настоящего конца звука.
    on.store(false, std::sync::atomic::Ordering::Release);
    assert!(!feed(100));
}

/// Вопрос кончается словом «да», и колонки могут вернуть его в микрофон: такое «да» не согласие.
#[test]
fn yes_over_our_own_voice_is_not_consent_but_no_and_a_named_yes_are_answers() {
    use std::sync::atomic::Ordering::{Acquire, Release};
    // Ответ поверх вопроса; снят ли вопрос; переспросил ли Альфред, когда дозвучал.
    for (answer, settled) in [("да", false), ("нет", true), ("альфред да", true)] {
        let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cfg = VadConfig {
            end_silence_ms: 100,
            ..VadConfig::default()
        };
        let ear = Ear::with_config(
            Phrases(vec!["альфред выключи компьютер", answer, "да"]),
            cfg,
        );
        let mut lp = VoiceLoop::new(ear, engine(), Speaking(on.clone()), None)
            .with_holds(ZERO, ZERO)
            .with_addressing(AddressingConfig::default());
        let (_keep, mut frames) = channel::<AudioFrame>();
        let mut feed = |sound: Vec<AudioFrame>| {
            for f in sound {
                lp.push(&f);
                lp.pump(&mut frames);
            }
            lp.engine().awaiting_consent()
        };
        assert!(feed(phrase()), "вопрос задан");
        assert!(on.load(Acquire), "вопрос звучит");
        assert_eq!(feed(phrase()), !settled, "{answer}");
        if settled {
            continue;
        }
        on.store(false, Release);
        assert!(feed(silence(30).collect()));
        assert!(on.load(Acquire), "переспросил");
        on.store(false, Release);
        assert!(
            !feed(silence(30).chain(phrase()).collect()),
            "ответ в тишине принят"
        );
    }
}
