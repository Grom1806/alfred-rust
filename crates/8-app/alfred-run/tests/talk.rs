//! Беседа: кто слышит слова хозяина, что ведёт к делу и что остаётся после неё.
#![cfg(feature = "brain")]
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_brains::fake::{Probe, ScriptedBrain, text_script};
use alfred_brains::{BrainRequest, ScreenText, Trust};
use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, EarError, FRAME, Recognizer, VadConfig};
use alfred_run::{AddressingConfig, AudioFrame, Brain, LoopEvent, PromptSource, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, PlanReply, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;
use alfred_voice_records::{Bank, Caps};

/// Слух, который слышит фразы по очереди, каждую сразу целиком.
struct Said(VecDeque<&'static str>);

impl Recognizer for Said {
    fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        self.0.front().copied()
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        Ok(self.0.pop_front().map(Into::into))
    }
    fn reset(&mut self) {}
}

/// Память хозяина: что ей отдали после дела.
type Noted = Arc<Mutex<Vec<String>>>;

struct Prompt {
    noted: Noted,
    screen: Option<ScreenText>,
}

impl PromptSource for Prompt {
    fn request(&mut self, text: &str) -> BrainRequest {
        let req = BrainRequest::new("sys", text);
        match self.screen.take() {
            Some(s) => req.with_screen(s),
            None => req,
        }
    }
    fn set_screen(&mut self, screen: Option<ScreenText>) {
        self.screen = screen;
    }
    fn note(&mut self, phrase: &str, _: Option<&PlanReply>) {
        self.noted.lock().unwrap().push(phrase.into());
    }
}

type Answers = &'static [&'static str];
/// Столько мозг думает, если ответ начинается с этого знака.
const SLOW: char = '~';
const THINKS: Duration = Duration::from_millis(600);

/// Мозг с ответами по очереди, последний повторяется. Без ответов он не запускается.
fn brain(answers: Answers, noted: &Noted) -> (Brain, Probe) {
    let mut next = answers.iter();
    let mut answer = answers.first().copied().unwrap_or("");
    let reply = move |_: &BrainRequest| {
        answer = next.next().copied().unwrap_or(answer);
        let wait = answer.starts_with(SLOW).then_some(THINKS);
        text_script(
            wait.unwrap_or_default(),
            answer.trim_start_matches(SLOW),
            (1, 1),
        )
    };
    let (model, probe) = ScriptedBrain::with("fake", Trust::Subscription, Box::new(reply));
    let model = if answers.is_empty() {
        model.failing()
    } else {
        model
    };
    let prompt = Prompt {
        noted: Arc::clone(noted),
        screen: None,
    };
    let cfg = TurnConfig::default();
    (Brain::new(Box::new(model), Box::new(prompt), &cfg), probe)
}

type Loop = VoiceLoop<Said, FakeTts, FakeDesktop, ManualClock, MemoryIntentLog>;

/// Папка банка голоса; уходит вместе с тестом.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Rig {
    lp: Loop,
    events: Receiver<LoopEvent>,
    doer: Probe,
    talker: Probe,
    /// Собеседник, который продолжает беседу после «забудь».
    fresh: Probe,
    noted: Noted,
    bank: Arc<Bank>,
    dir: Folder,
}

const TALK: &str = "Альфред, хочу поговорить";
const BEGINS: &str = "talk on\nsay Конечно, я слушаю.\ndone\n";
const HARD: &str = "у меня был тяжёлый день";

/// Беседа, которую хозяин уже начал словами [`TALK`]; `doer` отвечает на то, что будет дальше.
fn talking(tag: &str, phrases: &[&'static str], doer: &[&'static str], talker: Answers) -> Rig {
    let dir = std::env::temp_dir().join(format!("alfred-talk-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bank = Arc::new(Bank::open(&dir, Caps::default()).unwrap());
    let desktop = FakeDesktop::new();
    let notepad = AppId::new("notepad").unwrap();
    desktop.install(notepad, LaunchScript::OpensWindowAfter { polls: 1 });
    let engine = TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let vad = VadConfig {
        end_silence_ms: 400,
        ..VadConfig::default()
    };
    let said = std::iter::once(TALK).chain(phrases.iter().copied());
    let ear = Ear::with_config(Said(said.collect()), vad);
    let (tx, events) = channel();
    let noted = Noted::default();
    let answers: Vec<&'static str> = std::iter::once(BEGINS)
        .chain(doer.iter().copied())
        .collect();
    let (doer, seen) = brain(answers.leak(), &noted);
    let (next, fresh) = brain(talker, &noted);
    let (talker, heard) = brain(talker, &noted);
    let mut talkers = vec![next, talker];
    let lp = VoiceLoop::new(ear, engine, FakeTts::default(), Some(tx))
        .with_holds(Duration::ZERO, Duration::ZERO)
        .with_addressing(AddressingConfig::default())
        .with_voicebank(Arc::clone(&bank))
        .with_brain(doer)
        .with_talker(move || talkers.pop().unwrap());
    Rig {
        lp,
        events,
        doer: seen,
        talker: heard,
        fresh,
        noted,
        bank,
        dir: Folder(dir),
    }
}

/// Кадры одной фразы в полсекунды (короче банк голоса не берёт) и тишины вокруг неё.
fn phrase(quiet: usize) -> impl Iterator<Item = AudioFrame> {
    let level = |i| if i % 4 < 2 { 6000 } else { -6000 };
    let voice: AudioFrame = (0..FRAME).map(level).collect();
    let silence: AudioFrame = Box::new([0; FRAME]);
    std::iter::repeat_n(silence.clone(), 2)
        .chain(std::iter::repeat_n(voice, 25))
        .chain(std::iter::repeat_n(silence, quiet))
}

/// Тишина, за которую собеседник успевает и ответить, и договорить.
const ANSWERED: usize = 300;

impl Rig {
    fn hear(&mut self) -> Vec<LoopEvent> {
        let (_tx, mut rx) = channel();
        for frame in phrase(ANSWERED) {
            self.lp.push(&frame);
            self.lp.pump(&mut rx);
        }
        self.events.try_iter().collect()
    }

    /// Фразы от живого микрофона: после каждой ждём события, на котором начинается следующая.
    fn live(self, phrases: &[(usize, &[LoopEvent])]) -> Self {
        let (tx, rx) = channel();
        let handle = self.lp.spawn(rx);
        for (quiet, wait) in phrases {
            for frame in phrase(*quiet) {
                tx.send(frame).unwrap();
            }
            for event in *wait {
                let next = || self.events.recv_timeout(THINKS * 20).unwrap();
                while next() != *event {}
            }
        }
        // Прерванный ход отпускает звук чуть позже своего события.
        std::thread::sleep(THINKS / 10);
        for _ in 0..ANSWERED {
            tx.send(Box::new([0; FRAME])).unwrap();
        }
        drop(tx);
        let lp = handle.join().unwrap();
        Self { lp, ..self }
    }

    fn spoken(&self) -> Vec<&str> {
        self.lp.speaker().tts().chunks()
    }

    fn launches(&self) -> u32 {
        self.lp.engine().executor().desktop().total_launches()
    }
}

fn asked(p: &Probe) -> Vec<String> {
    p.requests().into_iter().map(|r| r.user).collect()
}

const ON: LoopEvent = LoopEvent::Talking { on: true };
const OFF: LoopEvent = LoopEvent::Talking { on: false };
const SENT: LoopEvent = LoopEvent::BrainSent { reused: false };
const CUT: LoopEvent = LoopEvent::BrainDone { finished: false };

#[test]
fn a_phrase_without_a_name_reaches_only_the_companion() {
    let mut r = talking(
        "alone",
        &[HARD, "открой блокнот"],
        &[],
        &["say Что случилось?\n", "talk on\n"],
    );
    let mut events = r.hear();
    assert!(events.contains(&ON), "{events:?}");
    events.extend(r.hear());
    assert_eq!(r.spoken(), ["Конечно, я слушаю.", "Что случилось?"]);
    // Он не слышал начала, ему его пересказали; экран ему не показывают никогда.
    let first = &r.talker.requests()[0];
    for line in [
        "по имени: Альфред, хочу поговорить",
        "Альфред: Конечно, я слушаю.",
        "рядом: у меня был тяжёлый день",
    ] {
        assert!(first.user.contains(line), "{}", first.user);
    }
    assert!(first.screen.is_none());

    events.extend(r.hear());
    assert_eq!(asked(&r.talker)[1], "рядом: открой блокнот");
    assert_eq!((r.launches(), r.doer.starts()), (0, 1));
    assert!(!format!("{events:?}").contains("тяжёлый"));
    assert!(!events.contains(&OFF));
}

#[test]
fn only_the_phrase_with_a_name_reaches_the_hands_and_the_talk_goes_on() {
    let mut r = talking(
        "deed",
        &[
            "Альфред, открой блокнот",
            HARD,
            "Альфред, придумай тост",
            "спасибо тебе",
        ],
        &["say Тост придуман.\ndone\n"],
        &[
            "say Скажите мне: Альфред, открой почту.\n",
            "say Рад помочь.\n",
        ],
    );
    r.hear();
    r.hear();
    // Знакомое коду он исполняет сам, собеседника не спрашивая.
    assert_eq!((r.launches(), r.talker.starts()), (1, 0));
    r.hear();
    // Имя из колонок позвало бы самого Альфреда.
    assert!(!r.spoken().last().unwrap().contains("Альфред"));
    r.hear();
    // Просьбу по имени сразу слышит мозг с руками. О беседе он знает только, что она идёт.
    let deed = &r.doer.requests()[1];
    assert_eq!(deed.user, "Альфред, придумай тост");
    let screen = deed.screen.as_ref().map_or("", |s| &s.full);
    assert!(!screen.contains("тяжёлый"), "{screen}");
    assert!(screen.starts_with("A talk with the owner"), "{screen}");
    r.hear();
    let beside = "по имени: Альфред, придумай тост\nАльфред: Тост придуман.\n";
    let next = asked(&r.talker).pop().unwrap();
    assert!(next.contains(beside), "{next}");
    assert_eq!(
        r.spoken()[r.spoken().len() - 2..],
        ["Тост придуман.", "Рад помочь."]
    );
    assert_eq!((r.doer.starts(), r.talker.starts()), (2, 2));
    assert_eq!(*r.noted.lock().unwrap(), ["Альфред, придумай тост"]);
}

/// Посреди беседы дело идёт той же дорогой, что и без неё: остаток просьбы и промах кода достаются
/// мозгу.
#[test]
fn a_deed_in_a_talk_is_finished_by_the_brain_too() {
    let mut r = talking(
        "rest",
        &[
            "Альфред, открой блокнот и придумай тост",
            "Альфред, открой калькулятор",
        ],
        &[
            "say Тост придуман.\ndone\n",
            "say Калькулятора нет, посчитаю сам.\ndone\n",
        ],
        &["say Слушаю.\n"],
    );
    for _ in 0..3 {
        r.hear();
    }
    let told = ["Открыл Блокнот.", "Тост придуман."];
    assert_eq!(r.spoken()[1..3], told);
    assert_eq!(r.spoken()[3..], ["Калькулятора нет, посчитаю сам."]);
    assert_eq!((r.doer.starts(), r.talker.starts()), (3, 0));
}

#[test]
fn after_goodbye_a_name_is_needed_again_and_nothing_is_left_of_the_talk() {
    for (bye, last) in [
        ("пока", "До встречи."),
        ("давай закончим", "Понимаю вас."),
        ("хватит", "Понимаю вас."),
    ] {
        let mut r = talking(
            "bye",
            &[
                HARD,
                "Альфред, мне очень грустно",
                bye,
                "открой блокнот",
                "Альфред, нет, не так",
            ],
            &["talk on\ndone\n", "say Что исправить?\ndone\n"],
            &["say Понимаю вас.\n"],
        );
        for _ in 0..3 {
            r.hear();
        }
        let sad = asked(&r.talker).pop().unwrap();
        assert!(
            sad.ends_with("по имени: Альфред, мне очень грустно"),
            "{sad}"
        );
        assert_eq!(r.talker.starts(), 2);
        assert!(r.hear().contains(&OFF), "{bye}");
        assert_eq!(r.spoken().last(), Some(&last), "{bye}");
        r.hear();
        assert_eq!((r.launches(), r.talker.starts()), (0, 2), "{bye}");

        r.hear();
        let told = &r.doer.requests()[2..];
        assert_eq!(told.len(), 1, "{bye}");
        let told = format!("{told:?}");
        for word in ["тяжёлый", "грустно", "поговорить"] {
            assert!(!told.contains(word), "{told}");
        }
        // Конец работы: банк голоса получает всё, что ждало подтверждения.
        let (tx, rx) = channel::<AudioFrame>();
        drop(tx);
        r.lp.run(rx);
        r.bank.flush();
        let mut kept = format!("{:?}", r.noted.lock().unwrap());
        for file in ["labels.jsonl", "unlabeled.jsonl"] {
            kept += &std::fs::read_to_string(r.dir.0.join(file)).unwrap_or_default();
        }
        assert_eq!(kept.matches("Альфред, нет, не так").count(), 2, "{kept}");
        for word in ["тяжёлый", "грустно", "поговорить", bye] {
            assert!(!kept.contains(word), "{kept}");
        }
    }
}

/// Хозяин договаривает, пока собеседник думает: ответа на полуслово нет, а слова не теряются.
/// Дело, прерванное его же словами, потом само не повторяется.
#[test]
fn words_said_over_the_thinking_are_answered_together_and_a_stopped_deed_is_not_repeated() {
    let r = talking(
        "over",
        &[HARD, "и начальник кричал"],
        &[],
        &["~say Рано.\n", "say Это тяжело.\n"],
    );
    let r = r.live(&[(ANSWERED, &[ON]), (75, &[SENT]), (30, &[CUT])]);
    assert_eq!(r.spoken(), ["Конечно, я слушаю.", "Это тяжело."]);
    let last = asked(&r.talker).pop().unwrap();
    let both = "рядом: у меня был тяжёлый день\nрядом: и начальник кричал";
    assert!(last.ends_with(both), "{last}");

    let r = talking(
        "stopped",
        &["Альфред, придумай тост", "Альфред, постой минутку"],
        &["~\nsay Тост придуман.\ndone\n", "talk on\ndone\n"],
        &["say Жду.\n"],
    );
    let r = r.live(&[(ANSWERED, &[ON]), (30, &[SENT]), (30, &[CUT])]);
    assert_eq!(r.spoken(), ["Конечно, я слушаю.", "Жду."]);
    let last = asked(&r.talker).pop().unwrap();
    assert!(
        last.ends_with("по имени: Альфред, постой минутку"),
        "{last}"
    );
    assert_eq!(r.doer.starts(), 3);
}

#[test]
fn without_a_companion_the_talk_ends_aloud() {
    let mut r = talking("nobody", &[HARD, "открой блокнот"], &[], &[]);
    r.hear();
    assert!(r.hear().contains(&OFF));
    assert_eq!(
        r.spoken()[1..],
        ["Мозг сейчас недоступен, поговорим позже."]
    );
    r.hear();
    assert_eq!((r.launches(), r.talker.starts()), (0, 1));
}

/// Умение, позванное посреди беседы, исполняется в том же ходу. Иначе «войди» дождалось бы другой
/// просьбы и нажало бы уже на чужой странице.
#[test]
fn a_skill_asked_for_in_a_talk_does_not_wait_for_the_next_request() {
    let mut r = talking(
        "own",
        &[HARD, "Альфред, сделай голос поспокойнее"],
        &["own voice softer\ndone\n"],
        &["say Что случилось?\n"],
    );
    for _ in 0..3 {
        r.hear();
    }
    assert_eq!(r.spoken().last(), Some(&"Говорю тише."));
}

/// «Забудь» доходит и до собеседника, кто бы его ни исполнил: беседа идёт дальше с чистого листа.
#[test]
fn a_forgotten_talk_is_forgotten_by_the_companion_too() {
    for forget in ["Альфред, забудь это", "Альфред, сотри нашу беседу"]
    {
        let mut r = talking(
            "forget",
            &[HARD, forget, "что я говорил?"],
            &["forget это\ndone\n"],
            &["say Что случилось?\n"],
        );
        for _ in 0..4 {
            r.hear();
        }
        assert_eq!(r.talker.starts(), 1, "{forget}");
        assert_eq!(asked(&r.fresh), ["рядом: что я говорил?"], "{forget}");
    }
}

/// Вопрос о деле остался без ответа, а беседа пошла дальше: «да» собеседнику это не «да» делу.
/// Сразу после вопроса «да» по-прежнему отвечает на него и без имени.
#[test]
fn a_yes_to_the_companion_is_not_a_yes_to_a_deed() {
    let off = "Альфред, выключи компьютер";
    let sad = "Вам сейчас грустно?";
    let mut r = talking(
        "yes",
        &[off, HARD, "да"],
        &[],
        &["say Вам сейчас грустно?\n"],
    );
    for _ in 0..3 {
        r.hear();
    }
    assert_eq!(r.spoken().last(), Some(&sad));
    r.hear();
    assert_eq!(asked(&r.talker)[1..], ["рядом: да"]);
    assert_eq!(r.spoken().last(), Some(&sad));

    let mut r = talking("at-once", &[off, "да"], &[], &["say Да?\n"]);
    for _ in 0..3 {
        r.hear();
    }
    assert_eq!(r.talker.starts(), 0);
    assert!(!r.lp.engine().awaiting_consent());
}

/// Сказанное, пока шло дело, ещё не дошло до собеседника, а хозяин уже велел забыть.
#[test]
fn words_that_wait_for_the_companion_are_forgotten_too() {
    let r = talking(
        "queued",
        &["Альфред, придумай тост", HARD, "Альфред, забудь это"],
        &["~\nsay Тост придуман.\ndone\n"],
        &["say Слушаю.\n"],
    );
    let r = r.live(&[(ANSWERED, &[ON]), (30, &[SENT]), (30, &[]), (30, &[CUT])]);
    assert_eq!(r.talker.starts(), 0);
    assert!(
        !format!("{:?}", asked(&r.fresh)).contains(HARD),
        "{:?}",
        asked(&r.fresh)
    );
}
