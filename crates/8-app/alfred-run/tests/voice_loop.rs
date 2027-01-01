//! Голосовой цикл целиком: поддельный слух, поддельный синтезатор, поддельный стол.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::mpsc::{Receiver, Sender, channel};

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{AppId, TurnEvent};
use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};
use alfred_run::{AudioFrame, Looks, LoopEvent, Notice, Part, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::{FakeTts, Tts, VoiceError};
use std::sync::atomic::Ordering::Relaxed;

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
        VoiceLoop::new(ear, engine(), FakeTts::default(), Some(tx)).with_holds(ZERO, ZERO),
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

const OPEN: [&str; 5] = [
    "откр",
    "открой",
    "открой блок",
    "открой блокнот",
    "открой блокнот",
];

#[test]
fn open_notepad_by_voice_launches_once_and_speaks() {
    let (lp, rx) = make(&OPEN, "Открой блокнот");
    let lp = run(lp, phrase());
    assert_eq!(lp.engine().executor().desktop().launches(&notepad()), 1);
    assert_eq!(lp.speaker().tts().chunks(), ["Открыл Блокнот."]);
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::SpeechStarted));
    assert!(
        ev.iter()
            .any(|e| matches!(e, LoopEvent::FirstAudioChunk { .. }))
    );
    assert_eq!(lp.speaker().tts().stops(), 0);
}

/// Голос, который говорит, что с ним делают.
struct Told(Sender<&'static str>);

impl Tts for Told {
    fn prepare(&mut self) {
        self.0.send("связь").unwrap();
    }
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.0.send("речь").unwrap();
        Ok(())
    }
    fn speak_chunk(&mut self, _: &str) -> Result<(), VoiceError> {
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {}
}

/// Код отвечает сразу, поэтому связь с голосом открывается, пока фразу ещё говорят.
#[test]
fn the_voice_is_on_the_line_before_a_quick_answer() {
    let vad = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(FakeRecognizer::new(&OPEN, Some("Открой блокнот")), vad);
    let (tx, told) = channel();
    let (frames, rx) = channel();
    let lp = VoiceLoop::new(ear, engine(), Told(tx), None).with_holds(ZERO, ZERO);
    let done = lp.spawn(rx);
    for frame in phrase() {
        frames.send(frame).unwrap();
    }
    drop(frames);
    done.join().unwrap();
    let told: Vec<_> = told.try_iter().collect();
    assert_eq!(told.first(), Some(&"связь"));
    assert_eq!(told.last(), Some(&"речь"));
}

#[test]
fn early_start_by_stable_partial_launches_once_and_final_reuses_it() {
    let (lp, rx) = make(&OPEN, "Открой блокнот");
    let lp = run(lp, phrase());
    assert_eq!(lp.engine().executor().desktop().launches(&notepad()), 1);
    let ev = events(&rx);
    let early_at = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::Turn(TurnEvent::Outcome { .. })))
        .expect("ранний итог");
    let reused_at = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::Turn(TurnEvent::EarlyReused { .. })))
        .expect("финал взял ранний итог");
    let ended_at = ev
        .iter()
        .position(|e| *e == LoopEvent::SpeechEnded)
        .unwrap();
    // Действие началось до конца речи, а финал его только забрал.
    assert!(early_at < ended_at && ended_at < reused_at, "{ev:?}");
}

#[test]
fn stop_word_cancels_without_launch() {
    let (lp, rx) = make(&["стоп", "стоп"], "Стоп!");
    let lp = run(lp, phrase());
    assert_eq!(lp.engine().executor().desktop().total_launches(), 0);
    assert_eq!(lp.speaker().tts().chunks().len(), 0);
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::Stopped));
    assert!(!ev.iter().any(|e| matches!(e, LoopEvent::Turn(_))));
}

/// «Убери …» умеют и руки: о точках они не спрашивают.
#[test]
fn a_wish_about_the_dots_is_answered_at_once_and_goes_no_further() {
    let (lp, rx) = make(&["убери", "убери точки", "убери точки"], "Убери точки");
    let lp = run(lp, phrase());
    let said = lp.speaker().tts().chunks().concat();
    assert!(said.starts_with("Больше ничего не показываю."), "{said}");
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::Looks(Looks::Hide(Some(Part::All)))));
    assert!(!ev.iter().any(|e| matches!(e, LoopEvent::Turn(_))));
}

#[test]
fn barge_in_while_speaking_stops_tts_once_and_cancels() {
    let (lp, rx) = make(&OPEN, "Открой блокнот");
    let mut frames = phrase();
    // Хозяин заговорил, пока ещё звучит ответ.
    frames.extend(voice(4));
    let lp = run(lp, frames);
    assert_eq!(lp.speaker().tts().chunks(), ["Открыл Блокнот."]);
    assert_eq!(lp.speaker().tts().stops(), 1);
    let ev = events(&rx);
    let barge = ev.iter().filter(|e| **e == LoopEvent::BargeIn).count();
    assert_eq!(barge, 1, "{ev:?}");
}

#[test]
fn speech_in_silence_is_not_barge_in() {
    let (lp, rx) = make(&OPEN, "Открой блокнот");
    let lp = run(lp, voice(4).collect());
    assert_eq!(lp.speaker().tts().stops(), 0);
    assert!(!events(&rx).contains(&LoopEvent::BargeIn));
}

#[test]
fn clauses_run_while_speaking_and_close_happens_once_at_the_final() {
    let chrome = AppId::new("chrome").unwrap();
    let desktop = FakeDesktop::new();
    desktop.install(notepad(), LaunchScript::OpensWindowAfter { polls: 1 });
    desktop.install(chrome.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    desktop.add_window(chrome.clone());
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
    let script = [
        "открой блокнот и",
        "открой блокнот и закрой",
        "открой блокнот и закрой хром",
        "открой блокнот и закрой хром",
        "открой блокнот и закрой хром",
        "открой блокнот и закрой хром",
    ];
    let rec = FakeRecognizer::new(&script, Some("открой блокнот и закрой хром"));
    let (tx, rx) = channel();
    let lp = VoiceLoop::new(
        Ear::with_config(rec, cfg),
        engine,
        FakeTts::default(),
        Some(tx),
    )
    .with_holds(ZERO, ZERO);
    let lp = run(lp, phrase());

    let desk = lp.engine().executor().desktop();
    assert_eq!(desk.launches(&notepad()), 1);
    assert_eq!(desk.closes(&chrome), 1, "закрытие ровно один раз");
    assert_eq!(
        lp.speaker().tts().chunks(),
        ["Открыл Блокнот.", "Закрыл Chrome."]
    );

    let ev = events(&rx);
    let outcomes: Vec<usize> = ev
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, LoopEvent::Turn(TurnEvent::Outcome { .. })))
        .map(|(i, _)| i)
        .collect();
    let reused = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::Turn(TurnEvent::EarlyReused { .. })))
        .expect("финал взял исполненное по ходу речи");
    let ended = ev
        .iter()
        .position(|e| *e == LoopEvent::SpeechEnded)
        .unwrap();
    // Блокнот открыт до конца речи и до разбора финала; закрытие после.
    assert_eq!(outcomes.len(), 3, "{ev:?}");
    assert!(outcomes[0] < ended && outcomes[0] < reused, "{ev:?}");
    assert!(outcomes[1] > reused, "{ev:?}");
}

/// Выдержка гипотезы не вышла (кадры идут быстрее реального времени): последняя часть фразы не
/// стартует до финала. Закрытие не стартует рано ни при какой выдержке.
#[test]
fn growing_last_part_waits_for_the_hold_and_close_never_starts_early() {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let slow = VoiceLoop::new(
        Ear::with_config(FakeRecognizer::new(&OPEN, Some("Открой блокнот")), cfg),
        engine(),
        FakeTts::default(),
        None,
    );
    let slow = slow.with_holds(std::time::Duration::from_secs(60), ZERO);
    let slow = run(slow, phrase());
    // Один запуск, и тот на финале.
    assert_eq!(slow.engine().executor().desktop().launches(&notepad()), 1);

    let chrome = AppId::new("chrome").unwrap();
    let desktop = FakeDesktop::new();
    desktop.add_window(chrome.clone());
    let eng = TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let (tx, rx) = channel();
    let rec = FakeRecognizer::new(
        &["закрой", "закрой хром", "закрой хром", "закрой хром"],
        Some("закрой хром"),
    );
    let lp = VoiceLoop::new(
        Ear::with_config(rec, cfg),
        eng,
        FakeTts::default(),
        Some(tx),
    )
    .with_holds(ZERO, ZERO);
    let lp = run(lp, phrase());
    let ev = events(&rx);
    let ended = ev
        .iter()
        .position(|e| *e == LoopEvent::SpeechEnded)
        .unwrap();
    let first_outcome = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::Turn(TurnEvent::Outcome { .. })))
        .unwrap();
    assert!(ended < first_outcome, "закрытие стартовало до конца речи");
    assert_eq!(lp.engine().executor().desktop().closes(&chrome), 1);
}

/// Живой микрофон шлёт кадры и в тишине: напоминание звучит, не дожидаясь, пока он замолчит.
#[test]
fn a_reminder_is_spoken_while_the_microphone_keeps_sending_silence() {
    let (lp, _rx) = make(&OPEN, "Открой блокнот");
    let (notices, rx) = channel();
    notices.send(once("Пора пить чай.")).unwrap();
    let lp = run(lp.with_notices(rx), silence(3).collect());
    assert_eq!(lp.speaker().tts().chunks(), ["Пора пить чай."]);
}

fn once(text: &str) -> Notice {
    Notice::Once(text.to_owned())
}

/// Голос, который пропадал: первая реплика срывается уже после того, как текст принят.
#[derive(Default)]
struct Flaky {
    said: Vec<String>,
    begun: usize,
}

impl alfred_voice::Tts for Flaky {
    fn begin(&mut self) -> Result<(), alfred_voice::VoiceError> {
        self.begun += 1;
        Ok(())
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), alfred_voice::VoiceError> {
        if self.begun > 1 {
            self.said.push(text.to_owned());
        }
        Ok(())
    }
    fn end(&mut self) -> Result<(), alfred_voice::VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {}
    fn failed(&self) -> bool {
        self.begun == 1
    }
}

/// Напоминание, которое не прозвучало, не пропадает: оно говорится, когда голос вернулся.
#[test]
fn a_reminder_the_voice_lost_is_said_when_it_returns() {
    let start = std::time::Instant::now();
    let minutes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let clock = std::sync::Arc::clone(&minutes);
    let (notices, rx) = channel();
    notices.send(once("Пора пить чай.")).unwrap();
    // Обе вести звучат одной репликой, у каждой своё время, а
    // устаревшая весть о слухе не звучит.
    for text in ["Не слышу.", "Снова слышу."] {
        notices.send(Notice::Hearing(text.to_owned())).unwrap();
    }
    let ear = Ear::new(FakeRecognizer::new(&[], None));
    let mut lp = VoiceLoop::new(ear, engine(), Flaky::default(), None)
        .with_notices(rx)
        .with_clock(move || start + std::time::Duration::from_secs(60 * clock.load(Relaxed)));
    let (_tx, mut frames) = channel();
    lp.pump(&mut frames);
    assert_eq!(lp.speaker().tts().said.len(), 0);
    minutes.store(40, Relaxed);
    lp.pump(&mut frames);
    let said = lp.speaker().tts().said.join(" ");
    assert_eq!(
        said,
        "Голос пропадал, вот что я не смог сказать. 40 минут назад: Пора пить чай. 40 минут назад: Снова слышу."
    );
}

/// Распознаватель по фразам: каждая следующая фраза слышит следующий текст.
struct Phrases(std::vec::IntoIter<&'static str>, Option<&'static str>);

impl alfred_ear::Recognizer for Phrases {
    fn accept(&mut self, _pcm: &[i16]) -> Result<(), alfred_ear::EarError> {
        if self.1.is_none() {
            self.1 = self.0.next();
        }
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        self.1
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, alfred_ear::EarError> {
        Ok(self.1.take().map(Into::into))
    }
    fn reset(&mut self) {}
}

/// «Стоп» посреди долгого действия: действие бросается сразу, не дождавшись своего срока, а
/// фраза после «стоп» не теряется.
#[test]
fn stop_word_cancels_a_running_action_and_the_next_phrase_still_runs() {
    let desktop = FakeDesktop::new();
    desktop.install(notepad(), LaunchScript::NothingAppears);
    let calc = AppId::new("calculator").unwrap();
    desktop.install(calc.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let engine = TurnEngine::new(
        desktop,
        alfred_turn::SystemClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let said = vec!["открой блокнот", "стоп", "открой калькулятор"];
    let rec = Phrases(said.into_iter(), None);
    let (tx, rx) = channel();
    let lp = VoiceLoop::new(
        Ear::with_config(rec, cfg),
        engine,
        FakeTts::default(),
        Some(tx),
    );
    let (mic, frames) = channel::<AudioFrame>();
    let began = std::time::Instant::now();
    let handle = lp.spawn(frames);
    for _ in 0..3 {
        for f in phrase() {
            mic.send(f).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    drop(mic);
    let lp = handle.join().unwrap();
    let took = began.elapsed();
    let ev = events(&rx);
    assert!(ev.contains(&LoopEvent::Stopped), "{ev:?}");
    assert!(took < std::time::Duration::from_secs(3), "{took:?}");
    assert_eq!(
        lp.engine().executor().desktop().launches(&calc),
        1,
        "{ev:?}"
    );
}

/// Ответ кода с числами: фраза та же, а следом ложатся строки картины и метка конца.
#[cfg(feature = "brain")]
#[test]
fn an_answer_with_numbers_says_the_same_words_and_draws_them() {
    let ask = "что грузит компьютер";
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(
        FakeRecognizer::new(&[ask, ask], Some("Что грузит компьютер?")),
        cfg,
    );
    let engine = engine().with_system(std::sync::Arc::new(alfred_turn::FakeSystem::new()));
    let lp = VoiceLoop::new(ear, engine, FakeTts::default(), None).with_holds(ZERO, ZERO);
    let lp = run(lp, phrase());
    let tts = lp.speaker().tts();
    assert_eq!(
        tts.chunks(),
        ["Процессор больше всего занимают: Игра 41 %."]
    );
    let drawn: Vec<&str> = tts
        .calls
        .iter()
        .filter_map(|c| match c {
            alfred_voice::TtsCall::Draw(line) => Some(&**line),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, ["chart bars Процессор", "row Игра | 41 %", "end"]);
}

/// Просьба по расписанию ждёт, пока хозяин играет, и исполняется обычным ходом один раз.
#[test]
fn a_planned_wish_waits_for_a_busy_owner() {
    let start = std::time::Instant::now();
    let seconds = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let playing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (clock, busy) = (seconds.clone(), playing.clone());
    let (notices, rx) = channel();
    for wish in ["открой хром", "открой блокнот"] {
        notices.send(Notice::Wish(wish.to_owned())).unwrap();
    }
    let ear = Ear::new(FakeRecognizer::new(&[], None));
    let mut lp = VoiceLoop::new(ear, engine(), FakeTts::default(), None)
        .with_notices(rx)
        .with_busy(move || busy.load(Relaxed))
        .with_clock(move || start + std::time::Duration::from_secs(clock.load(Relaxed)));
    let (_tx, mut frames) = channel();
    lp.pump(&mut frames);
    playing.store(false, Relaxed);
    // Спрашивает не на каждом кадре.
    lp.pump(&mut frames);
    assert_eq!(lp.speaker().tts().chunks().len(), 0);
    seconds.store(30, Relaxed);
    lp.pump(&mut frames);
    lp.pump(&mut frames);
    assert_eq!(lp.speaker().tts().chunks(), ["Открыл Блокнот."]);
    assert_eq!(lp.engine().executor().desktop().total_launches(), 1);
}

/// Отчёт, который ждёт хозяина, не звучит, если его сняли с расписания или сказали «не надо отчёт».
/// Снятый другой отчёт и «стоп», сказанный о другом, ждущему не мешают.
#[test]
fn a_waiting_report_is_dropped_when_refused() {
    let wish = "открой блокнот";
    for (said, off, launches) in [
        (None, Some("открой хром"), 1),
        (None, Some(wish), 0),
        (Some("стоп"), None, 1),
        (Some("не надо отчёт"), None, 0),
        (Some("убери отчёт из расписания"), None, 0),
    ] {
        let playing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let busy = playing.clone();
        let start = std::time::Instant::now();
        let seconds = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let clock = seconds.clone();
        let (notices, rx) = channel();
        notices.send(Notice::Wish(wish.to_owned())).unwrap();
        let cfg = VadConfig {
            end_silence_ms: 100,
            ..VadConfig::default()
        };
        let ear = Ear::with_config(FakeRecognizer::new(&[], said), cfg);
        let mut lp = VoiceLoop::new(ear, engine(), FakeTts::default(), None)
            .with_notices(rx)
            .with_busy(move || busy.load(Relaxed))
            .with_clock(move || start + std::time::Duration::from_secs(clock.load(Relaxed)));
        let (_tx, mut frames) = channel();
        lp.pump(&mut frames);
        for frame in said.map_or_else(Vec::new, |_| phrase()) {
            lp.push(&frame);
            lp.pump(&mut frames);
        }
        if let Some(off) = off {
            notices.send(Notice::NoWish(off.to_owned())).unwrap();
        }
        playing.store(false, Relaxed);
        seconds.store(30, Relaxed);
        lp.pump(&mut frames);
        let got = lp.engine().executor().desktop().total_launches();
        assert_eq!(got, launches, "{said:?} {off:?}");
    }
}

/// Кнопка своего окна это просьба хозяина, но слова на ней придумал мозг: согласием они не бывают.
#[test]
fn a_pressed_button_is_a_wish_and_never_a_consent() {
    let (press, presses) = channel::<String>();
    let (lp, _events) = make(&[], "Выключи компьютер");
    let mut lp = lp.with_presses(move || presses.try_recv().ok());
    let (_keep, mut frames) = channel();
    let mut feed = |sound: Vec<AudioFrame>| {
        for frame in sound {
            lp.push(&frame);
            lp.pump(&mut frames);
        }
        let launches = lp.engine().executor().desktop().launches(&notepad());
        (launches, lp.engine().awaiting_consent())
    };
    press.send("открой блокнот".to_owned()).unwrap();
    assert_eq!(feed(silence(1).collect()), (1, false));
    assert_eq!(feed(phrase()), (1, true));
    press.send("да".to_owned()).unwrap();
    assert_eq!(feed(silence(1).collect()), (1, false));
    let said = lp.speaker().tts().chunks();
    assert_eq!(
        said[..3],
        ["Открыл Блокнот.", "Выключить компьютер?", "Скажите «да»."]
    );
    assert!(!said[3..].concat().contains("Выключ"), "{said:?}");
}

/// Весь день занят: просьба не звучит поверх звонка, а хозяин узнаёт, что она не дождалась.
#[test]
fn a_planned_wish_does_not_break_into_a_long_call() {
    let start = std::time::Instant::now();
    let seconds = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let clock = seconds.clone();
    let (notices, rx) = channel();
    notices
        .send(Notice::Wish("открой хром".to_owned()))
        .unwrap();
    let ear = Ear::new(FakeRecognizer::new(&[], None));
    let mut lp = VoiceLoop::new(ear, engine(), FakeTts::default(), None)
        .with_notices(rx)
        .with_busy(|| true)
        .with_clock(move || start + std::time::Duration::from_secs(clock.load(Relaxed)));
    let (_tx, mut frames) = channel();
    for hours in [0, 3, 13] {
        seconds.store(hours * 3600, Relaxed);
        lp.pump(&mut frames);
        assert_eq!(lp.speaker().tts().chunks().len(), 0);
    }
    lp.pump(&mut frames);
    let said = lp.speaker().tts().chunks().concat();
    assert!(said.contains("Не дождался"), "{said}");
    assert_eq!(lp.engine().executor().desktop().total_launches(), 0);
}

/// Хозяин замолчал, а слух ещё разбирает последние слова: окно, которое понадобится мозгу, читается в
/// это же время, а не после них.
#[test]
fn the_window_is_read_while_the_hearing_finishes_the_phrase() {
    use alfred_desktop::FakeUiHands;
    use alfred_ear::{EarError, Recognizer};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Дочитывает фразу, пока окно не прочтут второй раз, но не дольше двух секунд.
    struct Slow {
        hands: Arc<FakeUiHands>,
        asked: Option<Instant>,
    }
    impl Recognizer for Slow {
        fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
            Ok(())
        }
        fn partial(&mut self) -> Option<&str> {
            Some("подскажи что тут написано")
        }
        fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
            Ok(Some("подскажи что тут написано".into()))
        }
        fn reset(&mut self) {}
        fn read_up(&mut self) -> Option<bool> {
            let asked = *self.asked.get_or_insert_with(Instant::now);
            // Пока он говорил, окно уже читали: старому чтению веры нет.
            std::thread::sleep(Duration::from_millis(20));
            Some(self.hands.find_calls() >= 2 || asked.elapsed() > Duration::from_secs(2))
        }
    }

    let hands = Arc::new(FakeUiHands::new());
    let engine = engine().with_hands(Arc::<FakeUiHands>::clone(&hands));
    let desktop = engine.executor().desktop();
    let window = desktop.add_window(notepad());
    desktop.set_title(window, "план.txt – Блокнот");
    desktop.set_foreground(window);
    let slow = Slow {
        hands: Arc::clone(&hands),
        asked: None,
    };
    let ear = Ear::with_config(slow, VadConfig::default());
    let mut lp = VoiceLoop::new(ear, engine, FakeTts::default(), None).with_holds(ZERO, ZERO);
    let (_keep, mut frames) = channel();
    let start = Instant::now();
    for frame in silence(2).chain(voice(10)).chain(silence(25)) {
        lp.push(&frame);
        lp.pump(&mut frames);
    }
    assert_eq!(hands.find_calls(), 2);
    assert!(start.elapsed() < Duration::from_secs(2), "дождался срока");
}
