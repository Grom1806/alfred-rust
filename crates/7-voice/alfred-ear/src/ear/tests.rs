//! Тесты слуха.

use super::*;
use crate::{FRAME, FakeRecognizer};

fn silence(frames: usize) -> Vec<i16> {
    vec![0; frames * FRAME]
}

fn voice(frames: usize) -> Vec<i16> {
    (0..frames * FRAME)
        .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
        .collect()
}

fn p(text: &str, stable: bool) -> EarEvent {
    EarEvent::Partial {
        text: text.into(),
        stable,
    }
}

fn run<R: Recognizer>(ear: &mut Ear<R>, pcm: &[i16]) -> Vec<EarEvent> {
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

fn phrase() -> Ear<FakeRecognizer> {
    let rec = FakeRecognizer::new(
        &[
            "откр",
            "открой",
            "открой блок",
            "открой блокнот",
            "открой блокнот",
        ],
        Some("Открой блокнот"),
    );
    Ear::with_config(rec, cfg())
}

#[test]
fn full_phrase_events_in_order_without_duplicates() {
    let mut ear = phrase();
    let mut pcm = silence(4);
    pcm.extend(voice(6));
    pcm.extend(silence(8));
    let out = run(&mut ear, &pcm);
    assert_eq!(
        out,
        vec![
            EarEvent::SpeechStarted,
            p("откр", false),
            p("открой", false),
            p("открой блок", false),
            p("открой", true),
            p("открой блокнот", false),
            p("открой блокнот", true),
            EarEvent::SpeechEnded,
            EarEvent::Final {
                text: "Открой блокнот".into()
            },
        ]
    );
    assert_eq!(ear.recognizer().finalize_calls, 1);
    assert!(!ear.is_speaking());
}

#[test]
fn speech_started_arrives_on_third_voice_frame() {
    let mut ear = phrase();
    let mut out = Vec::new();
    ear.push(&silence(1), &mut out).unwrap();
    for _ in 0..2 {
        ear.push(&voice(1), &mut out).unwrap();
    }
    assert!(out.is_empty());
    ear.push(&voice(1), &mut out).unwrap();
    assert_eq!(out[0], EarEvent::SpeechStarted);
}

#[test]
fn preroll_is_fed_to_recognizer() {
    let mut ear = phrase();
    let mut pcm = silence(4);
    pcm.extend(voice(3));
    run(&mut ear, &pcm);
    // 4 кадра тишины + 3 кадра голоса одним куском перед началом речи.
    assert_eq!(ear.recognizer().accepted_samples, 7 * FRAME);
}

#[test]
fn silence_alone_feeds_nothing() {
    let mut ear = phrase();
    let out = run(&mut ear, &silence(50));
    assert!(out.is_empty());
    assert_eq!(ear.recognizer().accepted_samples, 0);
}

#[test]
fn barge_in_is_immediate_while_we_speak() {
    // Альфред «говорит» — для слуха это ничего не меняет: событие приходит сразу.
    let mut ear = phrase();
    let mut pcm = silence(1);
    pcm.extend(voice(3));
    let out = run(&mut ear, &pcm);
    assert_eq!(out.first(), Some(&EarEvent::SpeechStarted));
}

#[test]
fn two_phrases_in_a_row() {
    let mut ear = phrase();
    let mut pcm = silence(1);
    pcm.extend(voice(5));
    pcm.extend(silence(8));
    pcm.extend(voice(5));
    pcm.extend(silence(8));
    let out = run(&mut ear, &pcm);
    let finals = out
        .iter()
        .filter(|e| matches!(e, EarEvent::Final { .. }))
        .count();
    let starts = out
        .iter()
        .filter(|e| **e == EarEvent::SpeechStarted)
        .count();
    assert_eq!((starts, finals), (2, 2));
    // Вторая фраза начинается с «откр» заново, а не с хвоста первой.
    assert_eq!(out.iter().filter(|e| **e == p("откр", false)).count(), 2);
}

#[test]
fn reset_drops_phrase_silently() {
    let mut ear = phrase();
    let mut pcm = silence(1);
    pcm.extend(voice(5));
    let out = run(&mut ear, &pcm);
    assert!(!out.is_empty());
    ear.reset();
    assert!(!ear.is_speaking());
    assert_eq!(ear.recognizer().resets, 1);
    let out = run(&mut ear, &silence(10));
    assert!(out.is_empty());
}

#[test]
fn recognizer_error_resets_ear() {
    let mut ear = Ear::with_config(FakeRecognizer::failing(), cfg());
    let mut out = Vec::new();
    let mut err = None;
    let mut pcm = silence(1);
    pcm.extend(voice(5));
    for f in pcm.chunks(FRAME) {
        if let Err(e) = ear.push(f, &mut out) {
            err = Some(e);
            break;
        }
    }
    assert_eq!(err, Some(EarError::Backend("fake")));
    assert!(!ear.is_speaking());
}

#[test]
fn captured_audio_is_handed_over_once_per_phrase() {
    let mut ear = phrase().with_audio_capture();
    let mut pcm = silence(4);
    pcm.extend(voice(6));
    pcm.extend(silence(8));
    let out = run(&mut ear, &pcm);
    assert!(out.iter().any(|e| matches!(e, EarEvent::Final { .. })));
    let audio = ear.take_audio().unwrap();
    assert!(audio.len() >= 6 * FRAME, "речь целиком: {}", audio.len());
    assert!(audio.iter().any(|s| s.abs() > 5000), "в отрезке есть голос");
    assert_eq!(ear.take_audio(), None, "отдаётся один раз");
    // Вторая фраза не тянет хвост первой.
    let out = run(&mut ear, &pcm);
    assert!(out.iter().any(|e| matches!(e, EarEvent::Final { .. })));
    assert!(ear.take_audio().unwrap().len() < audio.len() * 2);
}

#[test]
fn audio_is_not_kept_unless_asked() {
    let mut ear = phrase();
    let mut pcm = silence(4);
    pcm.extend(voice(6));
    pcm.extend(silence(8));
    run(&mut ear, &pcm);
    assert_eq!(ear.take_audio(), None);
}

#[test]
fn reset_drops_unclaimed_audio() {
    let mut ear = phrase().with_audio_capture();
    let mut pcm = silence(4);
    pcm.extend(voice(6));
    pcm.extend(silence(8));
    run(&mut ear, &pcm);
    ear.reset();
    assert_eq!(ear.take_audio(), None);
}

#[test]
fn turn_judge_cuts_the_wait_only_when_sure() {
    use crate::{FixedJudge, TurnPolicy};
    // Пауза 600 мс по умолчанию; судья уверен — конец раньше, не уверен или молчит — как прежде.
    let end_after = |judge: Option<f32>| {
        let mut ear = Ear::new(FakeRecognizer::new(&["раз"], Some("раз")))
            .with_turn_judge(Box::new(FixedJudge(judge)), TurnPolicy::default());
        let mut out = Vec::new();
        let mut pcm = silence(10);
        pcm.extend(voice(15));
        pcm.extend(silence(40));
        for (i, f) in pcm.chunks(FRAME).enumerate() {
            ear.push(f, &mut out).unwrap();
            if out.iter().any(|e| matches!(e, EarEvent::SpeechEnded)) {
                return Some(i);
            }
        }
        None
    };
    let sure = end_after(Some(0.99)).unwrap();
    let unsure = end_after(Some(0.3)).unwrap();
    assert_eq!(end_after(None), Some(unsure));
    assert!(sure + 10 < unsure, "{sure} {unsure}");
}

#[test]
fn a_far_quiet_voice_is_noticed_and_reaches_the_recognizer_untouched() {
    use crate::{CleanConfig, Cleaner};
    let mut ear = phrase()
        .with_cleaner(Cleaner::new(CleanConfig::default()))
        .with_audio_capture();
    // RMS 15 после комнатной тишины; раньше порогом был RMS 20.
    let quiet = |frames: usize, amp: i16| -> Vec<i16> {
        (0..frames * FRAME)
            .map(|i| if i % 4 < 2 { amp } else { -amp })
            .collect()
    };
    let mut pcm = quiet(20, 2);
    pcm.extend(quiet(80, 15));
    pcm.extend(quiet(20, 2));
    let out = run(&mut ear, &pcm);
    assert!(out.iter().any(|e| matches!(e, EarEvent::Final { .. })));
    let audio = ear.take_audio().unwrap();
    assert!(audio.iter().all(|s| matches!(s.abs(), 2 | 15)));
}

/// Дочитывает фразу в паузе: на третий вопрос её слова готовы.
#[derive(Default)]
struct Reader {
    heard: Vec<usize>,
    asked: u8,
    fails: bool,
}

impl Recognizer for Reader {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        self.heard.push(pcm.len() / FRAME);
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        (self.asked >= 3).then_some("открой блокнот")
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        Ok(Some("открой блокнот".into()))
    }
    fn reset(&mut self) {
        (self.heard, self.asked) = (Vec::new(), 0);
    }
    fn read_up(&mut self) -> Option<bool> {
        self.asked += 1;
        (!self.fails).then_some(self.asked >= 3)
    }
}

/// Замолчал: распознаватель дочитывает фразу и нового звука не получает, а текст сразу устойчив.
/// Договаривает: вся фраза слушается заново. Не умеет дочитывать: слушает её дальше как всегда.
#[test]
fn a_pause_reads_the_phrase_up_and_more_speech_is_heard_from_the_start() {
    for fails in [false, true] {
        let rec = Reader {
            fails,
            ..Reader::default()
        };
        let mut ear = Ear::with_config(rec, VadConfig::default());
        run(&mut ear, &[silence(1), voice(10), silence(10)].concat());
        assert_eq!(ear.caught_up(), (!fails).then_some(false));
        let read = run(&mut ear, &silence(2));
        assert_eq!(ear.caught_up(), (!fails).then_some(true));
        assert_eq!(read.contains(&p("открой блокнот", true)), !fails);
        let fed = |ear: &Ear<Reader>| ear.recognizer().heard.iter().sum::<usize>();
        assert_eq!(fed(&ear), if fails { 23 } else { 21 });
        run(&mut ear, &voice(5));
        assert_eq!(ear.caught_up(), None);
        assert_eq!(fed(&ear), 28, "вся фраза с начала, без пропусков");
        let end = run(&mut ear, &silence(30));
        assert_eq!(
            end.last(),
            Some(&EarEvent::Final {
                text: "открой блокнот".into()
            })
        );
    }
}

/// Фраза, которую слушают с начала, свои первые слова второй раз не отдаёт: они придут, когда
/// распознаватель дойдёт до прежнего места.
#[test]
fn a_phrase_heard_again_does_not_say_its_beginning_twice() {
    /// Одно слово на каждые десять кадров.
    #[derive(Default)]
    struct Slow(usize, String);
    impl Recognizer for Slow {
        fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
            self.0 += (pcm.len() / FRAME).min(10);
            self.1 = vec!["слово"; self.0 / 10].join(" ");
            Ok(())
        }
        fn partial(&mut self) -> Option<&str> {
            (!self.1.is_empty()).then_some(self.1.as_str())
        }
        fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
            Ok(Some(std::mem::take(&mut self.1).into()))
        }
        fn reset(&mut self) {
            *self = Self::default();
        }
        fn read_up(&mut self) -> Option<bool> {
            Some(true)
        }
    }
    let mut ear = Ear::with_config(Slow::default(), VadConfig::default());
    let words = |out: Vec<EarEvent>| -> Vec<usize> {
        out.iter()
            .filter_map(|e| match e {
                EarEvent::Partial { text, .. } => Some(text.split_whitespace().count()),
                _ => None,
            })
            .collect()
    };
    let before = words(run(
        &mut ear,
        &[silence(1), voice(40), silence(10)].concat(),
    ));
    let after = words(run(&mut ear, &voice(80)));
    assert_eq!(
        before.last().max(after.first()),
        after.first(),
        "{before:?} {after:?}"
    );
}

/// Последнее слово вполголоса детектор речи не слышит. Пока оно звучит, фразу не дочитывают, а
/// прозвучало уже потом, слушают её с начала. Щелчок не слово.
#[test]
fn a_last_word_said_under_the_breath_is_not_cut_off() {
    use crate::{CleanConfig, Cleaner};
    let sound = |frames: usize, amp: i16| -> Vec<i16> {
        (0..frames * FRAME)
            .map(|i| if i % 4 < 2 { amp } else { -amp })
            .collect()
    };
    let cleaner = Cleaner::new(CleanConfig::default());
    let mut ear = Ear::new(Reader::default()).with_cleaner(cleaner);
    let say = |ear: &mut Ear<Reader>, frames: usize, amp: i16| {
        run(ear, &sound(frames, amp));
        (ear.pause_ms(), ear.caught_up())
    };
    say(&mut ear, 20, 2);
    say(&mut ear, 50, 1500);
    // Для детектора речи это уже 300 мс тишины.
    assert_eq!(say(&mut ear, 15, 8), (300, None));
    assert_eq!(say(&mut ear, 9, 2), (480, None));
    assert_eq!(say(&mut ear, 1, 2), (500, Some(false)));
    assert_eq!(say(&mut ear, 1, 8), (520, Some(false)), "щелчок");
    assert_eq!(say(&mut ear, 2, 8), (560, None));
    let fed: usize = ear.recognizer().heard.iter().sum();
    assert_eq!(fed, 25 + 50 + 15 + 10 + 3 - 5, "всё с начала фразы");
}
