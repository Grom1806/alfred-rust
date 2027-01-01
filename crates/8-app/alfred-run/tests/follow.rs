//! Делать, пока хозяин говорит: он договорил просьбу и говорит следующую, а мозг уже взялся за первую.
#![cfg(feature = "brain")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alfred_brains::fake::{Probe, ScriptedBrain, text_script};
use alfred_brains::{BrainRequest, Trust};
use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{AppId, ProtectionLevel};
use alfred_ear::{Ear, EarError, FRAME, Recognizer, VadConfig};
use alfred_run::{AudioFrame, Brain, LoopEvent, StaticPrompt, VoiceLoop};
use alfred_turn::{MemoryIntentLog, SkillBook, SystemClock, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;

type Loop = VoiceLoop<Words, FakeTts, FakeDesktop, SystemClock, MemoryIntentLog>;

/// Громкость кадра несёт номер того, что уже слышно: слова не обгоняют звук и не отстают от него.
const LOUD: usize = 6000;

/// На этих словах слух отказал, и конца фразы не будет.
const LOST: &str = "…";

/// Слух, который слышит ровно то, что говорит тест.
struct Words {
    script: Arc<Mutex<Vec<String>>>,
    heard: String,
    /// Что он расслышал, когда фраза кончилась, если не то же самое.
    at_last: Arc<Mutex<Option<String>>>,
}

impl Recognizer for Words {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        let loud = pcm.last().map_or(0, |s| usize::from(s.unsigned_abs()));
        if let Some(n) = loud.checked_sub(LOUD) {
            self.heard = self.script.lock().unwrap()[n].clone();
        }
        if self.heard == LOST {
            return Err(EarError::Backend("микрофон"));
        }
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        (!self.heard.is_empty()).then_some(self.heard.as_str())
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        let heard = std::mem::take(&mut self.heard);
        let at_last = self.at_last.lock().unwrap().take();
        Ok(Some(at_last.unwrap_or(heard).into()))
    }
    fn reset(&mut self) {
        self.heard.clear();
    }
}

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap()
}

/// Хозяин за столом: телеграм открыт, редактор и калькулятор нет.
struct Owner {
    sound: Sender<AudioFrame>,
    script: Arc<Mutex<Vec<String>>>,
    at_last: Arc<Mutex<Option<String>>>,
    press: Sender<String>,
    desktop: FakeDesktop,
    brain: Probe,
    events: Receiver<LoopEvent>,
    alfred: JoinHandle<Loop>,
}

impl Owner {
    /// `answers`: что мозг пишет на просьбу, в которой есть такие слова; первое подошедшее. Думает он
    /// `delay`.
    fn sits(follows: bool, delay: u64, answers: &'static [(&str, &str)]) -> Self {
        let desktop = FakeDesktop::new();
        for name in ["notepad", "calculator", "telegram"] {
            desktop.install(app(name), LaunchScript::OpensWindowAfter { polls: 1 });
        }
        desktop.set_foreground(desktop.add_window(app("telegram")));
        let reply = move |req: &BrainRequest| {
            let lines = answers.iter().find(|(words, _)| req.user.contains(words));
            let lines = lines.map_or("done\n", |(_, lines)| lines);
            text_script(Duration::from_millis(delay), lines, (0, 0))
        };
        let (model, brain) = ScriptedBrain::with("fake", Trust::Subscription, Box::new(reply));
        let cfg = TurnConfig {
            protection: ProtectionLevel::Free,
            ..TurnConfig::default()
        };
        let log = MemoryIntentLog::new();
        let engine = TurnEngine::new(desktop.clone(), SystemClock::new(), log, cfg)
            .with_skills(SkillBook::in_memory());
        let script = Arc::new(Mutex::new(Vec::new()));
        let at_last = Arc::default();
        let words = Words {
            script: Arc::clone(&script),
            heard: String::new(),
            at_last: Arc::clone(&at_last),
        };
        let vad = VadConfig {
            end_silence_ms: 400,
            ..VadConfig::default()
        };
        let (tx, events) = channel();
        let (press, presses) = channel();
        let prompt = Box::new(StaticPrompt::new("sys"));
        let lp = VoiceLoop::new(
            Ear::with_config(words, vad),
            engine,
            FakeTts::default(),
            Some(tx),
        )
        .with_holds(Duration::ZERO, Duration::ZERO)
        .with_presses(move || presses.try_recv().ok())
        .with_brain(Brain::new(Box::new(model), prompt, &cfg))
        .with_follow(follows);
        let (sound, rx) = channel();
        let him = Self {
            sound,
            script,
            at_last,
            press,
            desktop,
            brain,
            events,
            alfred: lp.spawn(rx),
        };
        him.silent(2);
        him
    }

    /// Хозяин договорил до этих слов и ещё не замолчал.
    fn says(&self, so_far: &str) {
        let n = {
            let mut script = self.script.lock().unwrap();
            script.push(so_far.to_owned());
            script.len() - 1
        };
        let level = i16::try_from(LOUD + n).unwrap();
        for _ in 0..4 {
            let frame: Vec<i16> = (0..FRAME)
                .map(|i| if i % 4 < 2 { level } else { -level })
                .collect();
            self.sound.send(frame.into()).unwrap();
        }
    }

    /// Молчит столько кадров по 20 мс.
    fn silent(&self, frames: usize) {
        for _ in 0..frames {
            self.sound.send(vec![0; FRAME].into()).unwrap();
        }
    }

    fn launches(&self, name: &str) -> u32 {
        self.desktop.launches(&app(name))
    }

    fn closes(&self, name: &str) -> u32 {
        self.desktop.closes(&app(name))
    }

    /// Подождать, пока случится; не случилось за пять секунд, тест не прошёл.
    fn until(&self, what: &str, happened: impl Fn(&Self) -> bool) {
        let from = Instant::now();
        while !happened(self) {
            assert!(
                from.elapsed() < Duration::from_secs(5),
                "не дождались: {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Договорил и ушёл: что прозвучало и что было.
    fn leaves(self) -> (Vec<String>, Vec<LoopEvent>, Vec<String>) {
        self.silent(40);
        drop(self.sound);
        let lp = self.alfred.join().unwrap();
        let spoken = lp.speaker().tts().chunks();
        let spoken = spoken.into_iter().map(str::to_owned).collect();
        let asked = self.brain.requests().into_iter();
        let asked = asked.map(|r| r.user + "\n" + &r.screen.map_or_else(String::new, |s| s.full));
        let asked = asked.collect();
        (spoken, self.events.try_iter().collect(), asked)
    }
}

const BEGUN: &str = "открой мой редактор и закрой телеграм";

/// Мозг открывает редактор на первую просьбу и закрывает телеграм на вторую.
const BOTH: &[(&str, &str)] = &[
    ("Do only the rest", "close telegram\ndone\n"),
    ("мой редактор", "open notepad\ndone\n"),
];

/// Первая просьба сделана, пока он говорит вторую; вторая ждёт конца фразы и первую не повторяет, а
/// слова звучат, когда он договорил.
#[test]
fn the_first_request_is_done_while_he_says_the_second() {
    let him = Owner::sits(true, 20, BOTH);
    him.says("открой мой редактор");
    him.says("открой мой редактор и закрой");
    him.until("слова услышаны", |o| {
        o.script.lock().unwrap().len() == 2
    });
    assert_eq!(him.brain.starts(), 0, "одного глагола мало");
    him.says(BEGUN);
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    assert_eq!(him.closes("telegram"), 0);
    him.until("начало сделано", |o| o.brain.releases() == 1);
    std::thread::sleep(Duration::from_millis(20));
    let desktop = him.desktop.clone();
    let (spoken, events, asked) = him.leaves();
    assert_eq!(desktop.closes(&app("telegram")), 1);
    assert_eq!(desktop.launches(&app("notepad")), 1);
    assert_eq!(spoken, ["Открыл Блокнот.", "Закрыл Телеграм."]);
    assert_eq!(asked.len(), 2, "{asked:?}");
    let at = |e: &LoopEvent| events.iter().position(|x| x == e).unwrap();
    assert!(at(&LoopEvent::Speculating) < at(&LoopEvent::SpeechEnded));
    let first = events.iter().find_map(|e| match e {
        LoopEvent::FirstDeed { early, .. } => Some(*early),
        _ => None,
    });
    assert_eq!(first, Some(true), "первое дело раньше конца фразы");
    // За остаток мозг взялся в паузе, а не после неё.
    assert!(events.contains(&LoopEvent::BrainSent { reused: true }));
}

/// Выключено: до паузы мозг не знает ничего, а после получает фразу целиком.
#[test]
fn switched_off_it_waits_for_the_whole_phrase() {
    let him = Owner::sits(false, 0, &[(BEGUN, "open notepad\nclose telegram\ndone\n")]);
    him.says(BEGUN);
    him.says("открой мой редактор и закрой телеграм пожалуйста");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(him.brain.starts(), 0);
    let desktop = him.desktop.clone();
    let (_, events, asked) = him.leaves();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(desktop.launches(&app("notepad")), 1);
    assert_eq!(desktop.closes(&app("telegram")), 1);
    let early = |e: &LoopEvent| matches!(e, LoopEvent::FirstDeed { early: true, .. });
    assert!(!events.iter().any(early));
}

/// Мозг решил, что для первой просьбы надо что-то закрыть: это ждёт, пока он договорит.
#[test]
fn what_changes_things_waits_until_he_has_finished() {
    let him = Owner::sits(
        true,
        0,
        &[
            ("Do only the rest", "done\n"),
            ("мой редактор", "open notepad\nclose telegram\ndone\n"),
        ],
    );
    him.says("открой мой редактор и покажи калькулятор");
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(him.closes("telegram"), 0);
    let desktop = him.desktop.clone();
    him.leaves();
    assert_eq!(desktop.closes(&app("telegram")), 1);
}

/// Передумал или назвал срок, пока мозг думает: начатое брошено, и решает вся фраза.
#[test]
fn he_may_change_his_mind_while_the_brain_thinks() {
    for (tail, whole) in [
        ("нет лучше калькулятор", "open calculator\ndone\n"),
        ("стоп калькулятор", "open calculator\ndone\n"),
        ("если дождь то калькулятор", "open calculator\ndone\n"),
    ] {
        let answers: &'static [(&str, &str)] = Box::leak(Box::new([
            (tail, whole),
            ("мой редактор", "open notepad\ndone\n"),
        ]));
        let him = Owner::sits(true, 300, answers);
        him.says(BEGUN);
        him.until("мозг взялся", |o| o.brain.starts() == 1);
        him.says(&format!("{BEGUN} {tail}"));
        let desktop = him.desktop.clone();
        let interrupted = him.brain.clone();
        let (_, _, asked) = him.leaves();
        assert_eq!(interrupted.interrupts(), 1, "{tail}");
        assert_eq!(desktop.launches(&app("notepad")), 0, "{tail}");
        assert_eq!(desktop.closes(&app("telegram")), 0, "{tail}");
        assert_eq!(desktop.launches(&app("calculator")), 1, "{tail}: {asked:?}");
    }
}

/// Передумал, когда редактор уже открыт: мозг получает всю фразу и знает, что вернуть.
#[test]
fn what_was_done_too_early_is_told_to_the_brain() {
    let him = Owner::sits(
        true,
        0,
        &[
            ("нет лучше калькулятор", "open calculator\ndone\n"),
            ("мой редактор", "open notepad\ndone\n"),
        ],
    );
    him.says(BEGUN);
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    him.says(&format!("{BEGUN} нет лучше калькулятор"));
    let desktop = him.desktop.clone();
    let (_, _, asked) = him.leaves();
    let last = asked.last().unwrap();
    assert!(
        last.contains("take back") && last.contains("open notepad - "),
        "{last}"
    );
    assert_eq!(desktop.closes(&app("telegram")), 0);
    assert_eq!(desktop.launches(&app("calculator")), 1);
}

/// Договорил раньше, чем начало сделано: остальное идёт следом, а не ждёт новой фразы.
#[test]
fn he_may_finish_before_the_first_is_done() {
    let him = Owner::sits(true, 700, BOTH);
    him.says(BEGUN);
    let desktop = him.desktop.clone();
    let (spoken, _, asked) = him.leaves();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(desktop.launches(&app("notepad")), 1);
    assert_eq!(desktop.closes(&app("telegram")), 1);
    assert_eq!(spoken, ["Открыл Блокнот.", "Закрыл Телеграм."]);
}

/// На начало мозг не ответил ничем: фраза идёт обычным путём, целиком.
#[test]
fn an_empty_start_costs_nothing() {
    let him = Owner::sits(
        true,
        0,
        &[
            (BEGUN, "open notepad\nclose telegram\ndone\n"),
            ("мой редактор", "done\n"),
        ],
    );
    him.says(BEGUN);
    him.until("мозг спрошен", |o| o.brain.starts() == 1);
    let desktop = him.desktop.clone();
    him.leaves();
    assert_eq!(desktop.launches(&app("notepad")), 1);
    assert_eq!(desktop.closes(&app("telegram")), 1);
}

/// К концу фразы слух расслышал больше: начатое было не всей просьбой. Ждавшее её конца не делается, и
/// решает вся фраза.
#[test]
fn a_request_that_got_longer_is_decided_as_a_whole() {
    let him = Owner::sits(
        true,
        0,
        &[
            ("для кода", "open calculator\ndone\n"),
            ("мой редактор", "open notepad\nclose telegram\ndone\n"),
        ],
    );
    him.says("открой мой редактор и покажи календарь");
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    *him.at_last.lock().unwrap() = Some("открой мой редактор для кода и покажи календарь".into());
    let desktop = him.desktop.clone();
    him.leaves();
    assert_eq!(desktop.closes(&app("telegram")), 0);
    assert_eq!(desktop.launches(&app("calculator")), 1);
}

/// Слух отказал посреди фразы, и он нажал кнопку: это новая просьба, а не конец той.
#[test]
fn a_press_after_a_lost_phrase_is_a_new_request() {
    let him = Owner::sits(true, 0, BOTH);
    him.says(BEGUN);
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    him.says(LOST);
    him.press.send("открой калькулятор".to_owned()).unwrap();
    him.silent(4);
    him.until("калькулятор открыт", |o| {
        o.launches("calculator") == 1
    });
    let desktop = him.desktop.clone();
    let (spoken, _, asked) = him.leaves();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(desktop.closes(&app("telegram")), 0);
    assert!(!spoken.concat().contains("Блокнот"), "{spoken:?}");
}

/// Сделанное в два приёма запомнено целиком: в другой раз он дослушивает и делает без мозга.
#[test]
fn what_he_knows_whole_he_hears_to_the_end() {
    let him = Owner::sits(true, 0, BOTH);
    him.says(BEGUN);
    him.until("редактор открыт", |o| {
        o.launches("notepad") == 1
    });
    him.silent(40);
    him.until("телеграм закрыт", |o| {
        o.closes("telegram") == 1
    });
    let asked = him.brain.starts();
    let shown = him.desktop.add_window(app("telegram"));
    him.desktop.set_foreground(shown);
    him.says(BEGUN);
    him.silent(40);
    him.until("и снова", |o| o.closes("telegram") == 2);
    assert_eq!(him.brain.starts(), asked);
    him.leaves();
}
