//! Мозг: поддельный CLI с планом; речь идёт до конца хода мозга.
#![cfg(all(unix, feature = "brain"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_brains::fake::{ScriptedBrain, text_script};
use alfred_brains::{
    Brain as Model, BrainRequest, BrainRouter, ClaudeCli, ClaudeCliConfig, ModelError, ModelInfo,
    Trust,
};
use alfred_claude::{BrainEvent, TurnStats};
use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};
use alfred_run::{AudioFrame, Brain, LoopEvent, StaticPrompt, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::{FakeTts, Tts, VoiceError};

/// Фраза хозяина и `silence` кадров тишины после неё.
fn phrase(silence: usize) -> Receiver<AudioFrame> {
    let (tx, rx) = channel();
    let quiet = vec![0; FRAME];
    let loud = (0..FRAME).map(|i| if i % 4 < 2 { 6000 } else { -6000 });
    let loud: Vec<i16> = loud.collect();
    for (frame, times) in [(&quiet, 2), (&loud, 6), (&quiet, silence)] {
        for _ in 0..times {
            tx.send(frame.clone().into_boxed_slice()).unwrap();
        }
    }
    rx
}

fn brain(cfg: &TurnConfig) -> Brain {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_plan_claude.sh");
    let mut perm = std::fs::metadata(&script).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&script, perm).unwrap();
    // Поддельный `claude` ведёт ход через настоящий маршрутизатор.
    let claude = ClaudeCli::new(ClaudeCliConfig {
        program: script,
        model: None,
        ..ClaudeCliConfig::default()
    });
    let router = BrainRouter::new(vec![Box::new(claude)]);
    Brain::new(Box::new(router), Box::new(StaticPrompt::new("sys")), cfg)
}

#[test]
fn say_lines_are_spoken_before_brain_turn_is_done() {
    let notepad = AppId::new("notepad").unwrap();
    let desktop = FakeDesktop::new();
    desktop.install(notepad.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let cfg = TurnConfig::default();
    let engine = TurnEngine::new(desktop, ManualClock::new(), MemoryIntentLog::new(), cfg);
    let vad = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let rec = FakeRecognizer::new(&["сделай", "сделай что-нибудь"], Some("сделай что-нибудь"));
    let (tx, ev_rx) = channel();
    let lp = VoiceLoop::new(
        Ear::with_config(rec, vad),
        engine,
        FakeTts::default(),
        Some(tx),
    )
    .with_brain(brain(&cfg));

    let handle = lp.spawn(phrase(8));
    let lp = handle.join().unwrap();

    assert_eq!(lp.speaker().tts().chunks(), ["Открыл Блокнот.", "Готово"]);
    assert_eq!(lp.engine().executor().desktop().launches(&notepad), 1);
    let ev: Vec<LoopEvent> = ev_rx.try_iter().collect();
    let first = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::FirstAudioChunk { .. }))
        .expect("речь началась");
    let done = ev
        .iter()
        .position(|e| matches!(e, LoopEvent::BrainDone { .. }))
        .expect("ход мозга закончен");
    assert!(first < done, "{ev:?}");
    assert!(ev.contains(&LoopEvent::BrainDone { finished: true }));
}

/// Кто за кем: куски, которые дал мозг, и фразы, которые ушли голосу.
type Order = Arc<Mutex<Vec<String>>>;

struct Writer(VecDeque<&'static str>, Order);

impl Model for Writer {
    fn start(&mut self, _req: &BrainRequest) -> Result<(), ModelError> {
        Ok(())
    }
    fn next_event(&mut self, _timeout: Duration) -> Option<BrainEvent> {
        let Some(piece) = self.0.pop_front() else {
            return Some(BrainEvent::Done(TurnStats::default()));
        };
        self.1.lock().unwrap().push(format!("мозг{piece}"));
        Some(BrainEvent::TextDelta(piece.into()))
    }
    fn interrupt(&mut self) {}
    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: "writer".into(),
            trust: Trust::Subscription,
            ctx_tokens: 1000,
        }
    }
}

/// Думает и не отвечает.
struct Thinker(std::sync::mpsc::Sender<()>);

impl Model for Thinker {
    fn start(&mut self, _req: &BrainRequest) -> Result<(), ModelError> {
        let _ = self.0.send(());
        Ok(())
    }
    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        std::thread::sleep(timeout);
        None
    }
    fn interrupt(&mut self) {}
    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: "thinker".into(),
            trust: Trust::Subscription,
            ctx_tokens: 1000,
        }
    }
}

/// «Выход» посреди раздумья мозга его не ждёт.
#[test]
fn leaving_drops_the_turn_the_brain_is_still_thinking_about() {
    let cfg = TurnConfig::default();
    let engine = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        cfg,
    );
    let vad = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let rec = FakeRecognizer::new(&["сделай"], Some("сделай что-нибудь"));
    let (started, thinks) = channel();
    let router = BrainRouter::new(vec![Box::new(Thinker(started))]);
    let brain = Brain::new(Box::new(router), Box::new(StaticPrompt::new("sys")), &cfg);
    let lp = VoiceLoop::new(Ear::with_config(rec, vad), engine, FakeTts::default(), None)
        .with_brain(brain);
    let leaving = lp.leaving();
    let handle = lp.spawn(phrase(8));
    thinks.recv_timeout(Duration::from_secs(5)).unwrap();
    // Ход уже ждёт ответа.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!handle.is_finished());
    let asked = std::time::Instant::now();
    leaving.cancel();
    drop(handle.join().unwrap());
    // Цикл ещё недолго ждёт, что прерванный мозг отзовётся; без выхода ждали бы ответа.
    assert!(asked.elapsed() < Duration::from_secs(5));
}

struct Voice(Order);

impl Tts for Voice {
    fn begin(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.0.lock().unwrap().push(format!("голос {text}"));
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {}
}

/// Первое предложение звучит, пока мозг пишет остальные, и ни одно слово не звучит дважды.
#[test]
fn the_first_sentence_sounds_while_the_brain_is_still_writing() {
    let order = Order::default();
    let answer = [
        " say Плюс три, облачно.",
        " К вечеру",
        " дождь. Возьмите",
        " зонт.\nsay И шарф. Холодно.\n",
        " done\n",
    ];
    let writer = Writer(answer.into(), Arc::clone(&order));
    let cfg = TurnConfig::default();
    let source = Box::new(StaticPrompt::new("sys"));
    let brain = Brain::new(Box::new(writer), source, &cfg);
    let desktop = FakeDesktop::new();
    let engine = TurnEngine::new(desktop, ManualClock::new(), MemoryIntentLog::new(), cfg);
    let vad = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let rec = FakeRecognizer::new(&["сделай"], Some("сделай что-нибудь"));
    let ear = Ear::with_config(rec, vad);
    let lp = VoiceLoop::new(ear, engine, Voice(Arc::clone(&order)), None).with_brain(brain);
    lp.spawn(phrase(8)).join().unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        [
            "мозг say Плюс три, облачно.",
            "мозг К вечеру",
            "голос Плюс три, облачно.",
            "мозг дождь. Возьмите",
            "голос К вечеру дождь.",
            "мозг зонт.\nsay И шарф. Холодно.\n",
            "голос Возьмите зонт.",
            "голос И шарф.",
            "голос Холодно.",
            "мозг done\n",
        ]
    );
}

/// Конец плана (`done`) не ждёт итога мозга; следующий ход не видит хвоста прошлого.
#[test]
fn released_turn_returns_before_the_late_result_and_next_turn_is_clean() {
    use std::time::Instant;

    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_slow_result_claude.sh");
    let mut perm = std::fs::metadata(&script).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&script, perm).unwrap();
    let mut claude = ClaudeCli::new(ClaudeCliConfig {
        program: script,
        ..ClaudeCliConfig::default()
    });
    let text_of = |claude: &mut ClaudeCli| {
        let mut text = String::new();
        loop {
            match claude.next_event(Duration::from_secs(5)) {
                Some(BrainEvent::TextDelta(t)) => {
                    text.push_str(&t);
                    if text.contains("done") {
                        return text;
                    }
                }
                Some(BrainEvent::Closed) | None => panic!("мозг замолчал: {text:?}"),
                _ => {}
            }
        }
    };
    let req = BrainRequest::new("sys", "один");
    claude.start(&req).unwrap();
    let t0 = Instant::now();
    assert!(text_of(&mut claude).contains("turn1"));
    claude.release();
    assert!(
        t0.elapsed() < Duration::from_millis(350),
        "release ждёт итог мозга: {:?}",
        t0.elapsed()
    );
    // Прерывание отпущенного хода ничего не делает: сессия остаётся тёплой.
    claude.interrupt();
    claude.start(&BrainRequest::new("sys", "два")).unwrap();
    let second = text_of(&mut claude);
    assert!(second.contains("turn2"), "{second:?}");
}

/// Сказать фразу и замолчать; пауза до конца фразы длиннее той, на которой мозг стартует наперёд.
/// Что услышал хозяин и события.
fn hear(said: &str, desktop: FakeDesktop, brain: Brain) -> (Vec<String>, Vec<LoopEvent>) {
    let cfg = TurnConfig::default();
    let engine = TurnEngine::new(desktop, ManualClock::new(), MemoryIntentLog::new(), cfg);
    let vad = VadConfig {
        end_silence_ms: 400,
        ..VadConfig::default()
    };
    let rec = FakeRecognizer::new(&[said, said, said, said], Some(said));
    let (tx, ev_rx) = channel();
    let zero = std::time::Duration::ZERO;
    let lp = VoiceLoop::new(
        Ear::with_config(rec, vad),
        engine,
        FakeTts::default(),
        Some(tx),
    )
    .with_holds(zero, zero)
    .with_brain(brain);
    let handle = lp.spawn(phrase(40));
    let lp = handle.join().unwrap();
    let spoken = lp.speaker().tts().chunks();
    let spoken = spoken.into_iter().map(str::to_owned).collect();
    (spoken, ev_rx.try_iter().collect())
}

fn say(said: &str, desktop: FakeDesktop) -> Vec<LoopEvent> {
    hear(said, desktop, brain(&TurnConfig::default())).1
}

/// Код взялся и не смог, а мозг не запустился или замолчал: хозяин слышит, что именно не вышло, а не
/// только про мозг.
#[test]
fn a_miss_is_explained_even_when_the_brain_is_away() {
    let why = "Не нашёл программу Блокнот.";
    for (fails, then) in [
        (true, "Мозг сейчас недоступен, это я не сделал."),
        (false, "Мозг перестал отвечать, дело не закончено."),
    ] {
        let ended = vec![(Duration::ZERO, BrainEvent::Closed)];
        let (model, _) = ScriptedBrain::fixed("fake", Trust::Subscription, ended);
        let model = if fails { model.failing() } else { model };
        let prompt = Box::new(StaticPrompt::new("sys"));
        let brain = Brain::new(Box::new(model), prompt, &TurnConfig::default());
        let (spoken, _) = hear("открой блокнот", FakeDesktop::new(), brain);
        assert_eq!(spoken, [why, then]);
    }
}

/// Шаг пропал, мозг кончил дело, и код спросил его, всё ли сделано. На этом вопросе мозг замолчал:
/// звучит готовый итог, один раз и без «мозг перестал отвечать».
#[test]
fn a_ready_result_sounds_when_the_brain_stops_at_the_question() {
    let mut plans = VecDeque::from(["key ctrl+w\n", "say Заметка на месте.\ndone\n"]);
    let answers = move |_: &BrainRequest| {
        let closed = vec![(Duration::ZERO, BrainEvent::Closed)];
        let text = |plan| text_script(Duration::ZERO, plan, (1, 1));
        plans.pop_front().map_or(closed, text)
    };
    let (model, probe) = ScriptedBrain::with("fake", Trust::Subscription, Box::new(answers));
    let prompt = Box::new(StaticPrompt::new("sys"));
    let brain = Brain::new(Box::new(model), prompt, &TurnConfig::default());
    let (spoken, _) = hear("приведи заметку в порядок", FakeDesktop::new(), brain);
    let unseen = "Не смог проверить, что получилось, посмотрите сами.";
    assert_eq!(spoken, ["Заметка на месте.", unseen]);
    let asked = format!("{:?}", probe.requests().last());
    assert!(asked.contains("not the end yet"), "{asked}");
}

/// Спекуляция стартует на устоявшейся частичной фразе до конца речи, а совпавший финал берёт её.
#[test]
fn speculation_starts_on_the_held_partial_and_the_final_reuses_it() {
    let notepad = AppId::new("notepad").unwrap();
    let open = FakeDesktop::new();
    open.set_foreground(open.add_window(notepad.clone()));
    let begun = "открой блокнот и сделай что-нибудь красивое";
    // Вторую половину фразы, начатой кодом, мозг тоже начинает раньше её конца.
    for (said, desktop) in [
        ("сделай что-нибудь красивое", FakeDesktop::new()),
        // Слово, которое слух исправил по словарю, догадке не мешает.
        ("сделай блакнот красивее", FakeDesktop::new()),
        (begun, open),
    ] {
        let ev = say(said, desktop);
        let spec = ev
            .iter()
            .position(|e| *e == LoopEvent::Speculating)
            .unwrap_or_else(|| panic!("{ev:?}"));
        let ended = ev
            .iter()
            .position(|e| *e == LoopEvent::SpeechEnded)
            .unwrap();
        assert!(spec < ended, "спекуляция до конца речи: {ev:?}");
        assert!(
            ev.contains(&LoopEvent::BrainSent { reused: true }),
            "{ev:?}"
        );
    }
    // Окно только что запущенной программы ещё пустое: показать его мозгу рано.
    let closed = FakeDesktop::new();
    closed.install(notepad, LaunchScript::OpensWindowAfter { polls: 1 });
    let ev = say(begun, closed);
    assert!(!ev.contains(&LoopEvent::Speculating), "{ev:?}");
    assert!(
        ev.contains(&LoopEvent::BrainSent { reused: false }),
        "{ev:?}"
    );
}

/// Разросшийся разговор сменяется свежим процессом без холодного старта, а связь не теряется. Не
/// теряется она и тогда, когда хозяин долго молчал и процессов не осталось.
#[test]
fn a_grown_conversation_moves_to_a_fresh_process_with_the_recent_turns() {
    let mut claude = ClaudeCli::new(ClaudeCliConfig {
        program: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fake_growing_claude.sh"),
        ..ClaudeCliConfig::default()
    });
    let ask = |claude: &mut ClaudeCli, phrase: &str| {
        claude.start(&BrainRequest::new("sys", phrase)).unwrap();
        let mut text = String::new();
        loop {
            match claude.next_event(std::time::Duration::from_secs(5)) {
                Some(BrainEvent::TextDelta(t)) => text.push_str(&t),
                Some(BrainEvent::Done(_)) => return text,
                Some(BrainEvent::Closed) | None => panic!("мозг замолчал: {text:?}"),
                _ => {}
            }
        }
    };
    let first = ask(&mut claude, "первая");
    // Пока новый процесс поднимается, отвечает старый.
    assert_eq!(ask(&mut claude, "вторая"), first);
    let third = ask(&mut claude, "третья");
    assert!(third.contains("carried") && third != first, "{third}");
    claude.rest();
    let fourth = ask(&mut claude, "четвёртая");
    assert!(fourth.contains("carried") && fourth != third, "{fourth}");
}
