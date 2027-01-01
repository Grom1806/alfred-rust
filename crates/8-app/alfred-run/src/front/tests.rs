//! Беседа на поддельном слухе: что достаётся рукам, а что собеседнику.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

use alfred_ear::{EarError, FRAME, VadConfig};

use super::*;
use crate::talk::{Farewell, Talk};

/// Слух: у каждой фразы свои догадки по словам и итог.
struct Phrases {
    left: VecDeque<&'static str>,
    words: usize,
    guess: String,
}

impl Recognizer for Phrases {
    fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
        self.words += 1;
        let text = self.left.front().copied().unwrap_or_default();
        let heard: Vec<&str> = text.split(' ').take(self.words).collect();
        self.guess = heard.join(" ");
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        Some(&self.guess)
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        self.words = 0;
        Ok(self.left.pop_front().map(Into::into))
    }
    fn reset(&mut self) {}
}

/// Голос звучит, пока его не выключат.
struct Voice(Arc<AtomicBool>);

impl Tts for Voice {
    fn begin(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn speak_chunk(&mut self, _: &str) -> Result<(), VoiceError> {
        self.0.store(true, Ordering::Release);
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
    fn sound_probe(&self) -> Option<alfred_voice::SoundProbe> {
        let on = Arc::clone(&self.0);
        Some(Box::new(move || Some(on.load(Ordering::Acquire))))
    }
}

struct Room {
    front: Front<Phrases, Voice>,
    sounds: Arc<AtomicBool>,
    events: Receiver<LoopEvent>,
}

/// Комната, где по очереди звучат эти фразы, а беседа уже идёт.
fn room(phrases: &[&'static str]) -> Room {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let rec = Phrases {
        left: phrases.iter().copied().collect(),
        words: 0,
        guess: String::new(),
    };
    let sounds = Arc::new(AtomicBool::new(false));
    let (tx, events) = channel();
    let ear = Ear::with_config(rec, cfg);
    let mut front = Front::new(ear, Voice(Arc::clone(&sounds)), Some(tx));
    front.set_addressing(AddressingConfig::default());
    let mut room = Room {
        front,
        sounds,
        events,
    };
    room.quiet(2);
    room.front.gate.extend(room.front.samples());
    room.front.talk(true);
    room
}

impl Room {
    fn quiet(&mut self, frames: usize) {
        for _ in 0..frames {
            self.front.push_audio(&[0; FRAME]);
        }
    }

    fn speech(&mut self, frames: usize) {
        let loud: Vec<i16> = (0..FRAME)
            .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
            .collect();
        for _ in 0..frames {
            self.front.push_audio(&loud);
        }
    }

    fn phrase(&mut self) {
        self.speech(8);
        self.quiet(8);
    }

    /// Он сказал что-то вслух и смолк.
    fn answer(&mut self, text: &str) {
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.front.say(text, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
        self.quiet(5);
        self.sounds.store(false, Ordering::Release);
        self.quiet(20);
    }

    /// Слова, которые возьмёт ход с руками, с догадками вместе.
    fn hands(&mut self) -> Vec<Box<str>> {
        (self.front.pending.drain(..))
            .filter_map(|e| match e {
                EarEvent::Partial { text, .. } | EarEvent::Final { text } => Some(text),
                _ => None,
            })
            .collect()
    }

    /// Что достанется собеседнику.
    fn said(&mut self) -> String {
        let mut talk = Talk::new(0);
        for heard in self.front.talk_heard.drain(..) {
            assert_eq!(talk.listen(heard), None);
        }
        talk.take()
    }
}

#[test]
fn a_nameless_phrase_of_a_talk_reaches_the_companion_and_never_the_hands() {
    let mut room = room(&[
        "открой блокнот",
        "удали отчёт",
        "альфред открой блокнот",
        "закрой всё",
        "до свидания альфред",
    ]);
    // Окно разговора открыто с самого начала.
    room.phrase();
    assert_eq!(room.hands().len(), 0);
    assert_eq!(room.said(), "рядом: открой блокнот");
    // Сразу после его ответа.
    room.answer("Расскажите ещё.");
    room.phrase();
    assert_eq!(room.hands().len(), 0);
    assert_eq!(room.said(), "рядом: удали отчёт");
    // С именем всё идёт обычным путём, с первой же догадки.
    room.phrase();
    let hands = room.hands();
    assert_eq!(hands.first().map(AsRef::as_ref), Some("альфред"));
    assert_eq!(
        hands.last().map(AsRef::as_ref),
        Some("альфред открой блокнот")
    );
    assert_eq!(room.said(), "");
    // И окно, которое открыла команда, для следующей фразы ничего не значит.
    room.phrase();
    assert_eq!(room.hands().len(), 0);
    assert_eq!(room.said(), "рядом: закрой всё");
    // Прощание с именем кончает беседу, а не уходит делом.
    room.phrase();
    let bye = TalkHeard::Bye(Farewell::Aloud);
    assert_eq!(room.front.talk_heard.back(), Some(&bye));
    let last = room.front.pending.back();
    assert!(!matches!(last, Some(EarEvent::Final { .. })));
}

/// Окно разговора и вопрос «да или нет» открыты ещё до беседы: через них она рукам ничего не отдаёт.
#[test]
fn what_was_open_before_the_talk_is_closed_to_nameless_phrases() {
    let mut room = room(&["альфред открой блокнот", "закрой всё", "да", "да"]);
    room.front.talk(false);
    room.phrase();
    assert_eq!(room.front.alts.len(), 1);
    // Принято по окну, но ход ещё занят прошлой просьбой, и из неё же рождается беседа.
    room.phrase();
    assert_eq!(room.front.alts.len(), 2);
    room.front.talk(true);
    assert_eq!(*room.hands(), ["альфред открой блокнот".into()]);
    assert_eq!((room.front.alts.len(), room.front.audios.len()), (1, 1));
    assert_eq!(room.said(), "рядом: закрой всё");
    // На один вопрос один ответ: второе «да» пришло раньше, чем цикл разобрал первое.
    room.front.expect_answer(true);
    room.phrase();
    assert_eq!(*room.hands(), ["да".into()]);
    room.phrase();
    assert_eq!(room.hands().len(), 0);
    assert_eq!(room.said(), "рядом: да");
}

#[test]
fn he_does_not_hear_himself() {
    let mut room = room(&["расскажите подробнее", "мне грустно расскажите подробнее"]);
    // Звучит его голос, и колонки слышны в микрофоне.
    room.sounds.store(true, Ordering::Release);
    room.phrase();
    assert_eq!(room.said(), "");
    assert!(room.events.try_iter().any(|e| e == LoopEvent::Ignored));
    room.sounds.store(false, Ordering::Release);
    room.quiet(20);
    // Голос зазвучал поверх реплики: слышно то, что сказано до него.
    room.speech(4);
    room.sounds.store(true, Ordering::Release);
    room.speech(4);
    room.quiet(8);
    assert_eq!(room.said(), "рядом: мне грустно");
    assert_eq!(room.hands().len(), 0);
}

#[test]
fn he_gives_way_until_his_first_word() {
    let mut room = room(&["и ещё", "и потом", "стоп"]);
    room.front.begin_turn();
    room.front.yields(true);
    let answer = room.front.cancel.clone();
    room.phrase();
    assert!(answer.is_cancelled());
    assert!(!room.front.has_spoken());
    assert!(!room.front.cancel.is_cancelled(), "следующий ход живой");
    assert_eq!(room.said(), "рядом: и ещё");
    // Заговорил: дальше речь рядом его не обрывает, даже в паузе между его фразами.
    room.front.begin_turn();
    room.front.yields(true);
    let answer = room.front.cancel.clone();
    room.front.say("Понимаю.", &answer);
    room.sounds.store(false, Ordering::Release);
    room.quiet(20);
    room.phrase();
    assert!(room.front.has_spoken() && !answer.is_cancelled());
    assert_eq!(room.said(), "рядом: и потом");
    // «Стоп» обрывает и ответ, и беседу; событие о ней одно на начало и одно на конец.
    room.phrase();
    assert!(answer.is_cancelled() && !room.front.is_talking());
    let talking: Vec<bool> = (room.events.try_iter())
        .filter_map(|e| match e {
            LoopEvent::Talking { on } => Some(on),
            _ => None,
        })
        .collect();
    assert_eq!(talking, [true, false]);
}

#[test]
fn do_not_listen_ends_the_talk_without_a_name() {
    let mut room = room(&["не слушай", "открой блокнот"]);
    room.phrase();
    assert!(room.front.is_asleep() && !room.front.is_talking());
    room.phrase();
    assert_eq!(room.hands().len(), 0);
}
