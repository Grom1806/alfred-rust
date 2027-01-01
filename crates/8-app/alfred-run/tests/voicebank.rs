//! Банк голоса в цикле: подписи только проверенные, команды хозяина, фраза-итог.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, EarError, FRAME, Recognizer, VadConfig};
use alfred_run::{AudioFrame, VoiceLoop};
use alfred_turn::{ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;
use alfred_voice_records::{Bank, Caps};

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

type Loop = VoiceLoop<Script, FakeTts, FakeDesktop, ManualClock, MemoryIntentLog>;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-run-bank-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn make(finals: &[&'static str]) -> Loop {
    let desktop = FakeDesktop::new();
    for a in ["notepad", "chrome"] {
        desktop.install(
            AppId::new(a).unwrap(),
            LaunchScript::OpensWindowAfter { polls: 1 },
        );
    }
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
    let ear = Ear::with_config(
        Script {
            finals: finals.iter().copied().collect(),
        },
        cfg,
    );
    VoiceLoop::new(ear, engine, FakeTts::default(), None)
}

/// Фраза в полсекунды: короче банк не берёт.
fn phrases(n: usize) -> Vec<AudioFrame> {
    let voice: Vec<i16> = (0..FRAME)
        .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
        .collect();
    let mut v: Vec<AudioFrame> = Vec::new();
    for _ in 0..n {
        v.extend((0..2).map(|_| vec![0i16; FRAME].into_boxed_slice()));
        v.extend((0..25).map(|_| voice.clone().into_boxed_slice()));
        v.extend((0..8).map(|_| vec![0i16; FRAME].into_boxed_slice()));
    }
    v
}

fn run(lp: Loop, n: usize) -> Loop {
    let (tx, rx): (Sender<AudioFrame>, Receiver<AudioFrame>) = channel();
    let handle = lp.spawn(rx);
    for f in phrases(n) {
        tx.send(f).unwrap();
    }
    drop(tx);
    handle.join().unwrap()
}

fn read(d: &std::path::Path, f: &str) -> String {
    std::fs::read_to_string(d.join(f)).unwrap_or_default()
}

#[test]
fn owner_correction_labels_the_misheard_audio_and_fresh_phrases_stay_raw() {
    let d = tmp("correct");
    let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let lp = make(&["открой пукнот", "нет я сказал открой блокнот"]).with_voicebank(bank.clone());
    drop(run(lp, 2));
    bank.flush();
    let labels = read(&d, "labels.jsonl");
    assert_eq!(labels.lines().count(), 1, "{labels}");
    assert!(labels.contains("открой блокнот"), "{labels}");
    assert!(labels.contains("\"source\":\"correction\""), "{labels}");
    // «Нет, я сказал…» несёт лишние слова: только сырьё.
    assert_eq!(bank.stats().unlabeled, 1);
    drop(bank);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn executed_phrase_is_not_labeled_before_it_is_confirmed() {
    let d = tmp("young");
    let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let lp = make(&["открой блокнот"]).with_voicebank(bank.clone());
    drop(run(lp, 1));
    bank.flush();
    // Цикл закрылся раньше 15 с: подписи нет, звук лежит как неразмеченный.
    assert_eq!(bank.stats().labeled, 0);
    assert_eq!(bank.stats().unlabeled, 1);
    drop(bank);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn voice_commands_count_and_delete_without_saving_themselves() {
    let d = tmp("cmd");
    let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let lp = make(&[
        "открой пукнот",
        "нет я сказал открой блокнот",
        "сколько записей голоса",
        "удали мои записи голоса",
        "да",
    ])
    .with_voicebank(bank.clone());
    let lp = run(lp, 5);
    let said = lp.speaker().tts().chunks().join(" | ");
    assert!(said.contains("Записей голоса 2, размечено 1"), "{said}");
    assert!(said.contains("Удалил записи голоса: 2"), "{said}");
    bank.flush();
    assert_eq!(bank.stats().total(), 0, "всё удалено, команды не записаны");
    drop((lp, bank));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn words_about_memory_never_reach_the_recordings() {
    let d = tmp("private");
    let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let lp = make(&["запомни что код домофона 12", "открой блокнот"]).with_voicebank(bank.clone());
    drop(run(lp, 2));
    bank.flush();
    assert_eq!(bank.stats().total(), 1);
    assert!(!read(&d, "unlabeled.jsonl").contains("домофон"));
    drop(bank);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn recordings_survive_anything_but_a_yes() {
    for (i, answer) in ["нет", "открой блокнот"].into_iter().enumerate() {
        let d = tmp(&format!("keep-{i}"));
        let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
        // Последнее «да» уже ничего не удаляет: вопрос снят прошлой фразой.
        let lp = make(&["открой пукнот", "удали мои записи голоса", answer, "да"])
            .with_voicebank(bank.clone());
        let lp = run(lp, 4);
        let said = lp.speaker().tts().chunks().join(" | ");
        assert!(said.contains("Скажите «да»"), "{said}");
        assert!(!said.contains("Удалил записи"), "{said}");
        bank.flush();
        assert!(bank.stats().total() > 0);
        drop((lp, bank));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn without_a_bank_the_commands_answer_that_recording_is_off() {
    let lp = run(make(&["удали мои записи голоса"]), 1);
    let said = lp.speaker().tts().chunks().join(" ");
    assert!(said.contains("Запись голоса выключена"), "{said}");
}

#[test]
fn result_phrase_is_spoken_once_after_the_next_turn() {
    let mut once = Some("Слух дообучен.".to_owned());
    let lp = make(&["открой блокнот", "открой хром"]).with_announcer(move || once.take());
    let lp = run(lp, 2);
    let said = lp.speaker().tts().chunks();
    assert_eq!(
        said.iter().filter(|c| c.contains("Слух дообучен")).count(),
        1,
        "{said:?}"
    );
    let first_turn_end = said
        .iter()
        .position(|c| c.contains("Слух дообучен"))
        .unwrap();
    assert!(
        first_turn_end >= 1,
        "после ответа на фразу, не вместо него: {said:?}"
    );
}

#[test]
fn stop_withdraws_the_delete_question() {
    let d = tmp("stop");
    let bank = Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let lp = make(&["открой пукнот", "удали мои записи голоса", "стоп", "да"])
        .with_voicebank(bank.clone());
    let lp = run(lp, 4);
    let said = lp.speaker().tts().chunks().join(" | ");
    // На занятом процессоре «стоп» успевает раньше, чем вопрос зазвучал: важно, что записи целы.
    assert!(!said.contains("Удалил записи"), "{said}");
    bank.flush();
    assert!(bank.stats().total() > 0);
    drop((lp, bank));
    std::fs::remove_dir_all(&d).unwrap();
}

/// Банк выключен, но записи первого знакомства стираются той же просьбой и только после «да».
#[test]
fn first_phrases_are_deleted_by_voice_without_a_bank() {
    let d = tmp("first");
    let first = alfred_voice_records::FirstPhrases::new(&d);
    first.begin().unwrap();
    first.save(0, &[1; 1600], "открой блокнот", true).unwrap();
    let ask = ["удали мои записи голоса", "нет"];
    drop(run(make(&ask).with_first_phrases(first.clone()), 2));
    assert_eq!(first.count(), 1);
    let ask = ["удали мои записи голоса", "да"];
    drop(run(make(&ask).with_first_phrases(first.clone()), 2));
    assert_eq!(first.count(), 0);
    std::fs::remove_dir_all(&d).unwrap();
}

/// «Не записывай мой голос» действует сразу и после перезапуска, «записывай снова» возвращает.
#[test]
fn recording_stops_and_starts_by_voice_and_the_choice_survives_a_restart() {
    let d = tmp("pause");
    let open = || Arc::new(Bank::open(&d, Caps::default()).unwrap());
    let total = |ask: &[&'static str]| {
        let bank = open();
        drop(run(make(ask).with_voicebank(bank.clone()), ask.len()));
        bank.flush();
        bank.stats().total()
    };
    assert_eq!(total(&["открой блокнот"]), 1);
    assert_eq!(total(&["не записывай мой голос", "открой хром"]), 1);
    assert_eq!(
        total(&["открой блокнот"]),
        1,
        "выбор забыт после перезапуска"
    );
    // Фраза, начатая до того, как слух снова включил запись, в банк не идёт: просим по очереди.
    assert_eq!(total(&["записывай снова"]), 1);
    assert_eq!(total(&["открой хром"]), 2);
    assert_eq!(total(&["открой блокнот"]), 3);
    // Запись остановлена, но прежнее стирается, и запрет после этого остаётся.
    let ask = ["не записывай мой голос", "удали мои записи голоса", "да"];
    assert_eq!(total(&ask), 0);
    assert_eq!(total(&["открой блокнот"]), 0);
    // То же, когда банк выключен переменной.
    assert_eq!(total(&["записывай снова"]), 0);
    assert_eq!(total(&["открой хром"]), 1);
    let off = |k: &str| (k == "ALFRED_VOICEBANK").then(|| "0".to_owned());
    let bank = Arc::new(Bank::from_env_with(&d, &off).unwrap());
    let ask = [
        "записывай снова",
        "открой блокнот",
        "удали мои записи голоса",
        "да",
    ];
    drop(run(make(&ask).with_voicebank(bank.clone()), 4));
    assert_eq!(bank.stats().total(), 0);
    drop(bank);
    assert_eq!(total(&[]), 0);
    std::fs::remove_dir_all(&d).unwrap();
}
