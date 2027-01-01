//! Первое знакомство: хозяин читает десять фраз, Альфред считает, сколько понял. Ничего из
//! прочитанного не исполняется, звук остаётся в папке слуха на этом ПК.

// Голосовая цепь собирается только на Windows, здесь разговор проверяется без неё.
#![cfg_attr(not(windows), allow(dead_code))]

use std::io;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use alfred_ear::{Ear, EarEvent, PREROLL, Recognizer};
use alfred_run::AudioFrame;
use alfred_voice::Tts;
use alfred_voice_records::{FIRST_PHRASES, FirstPhrases, Outcome};

const HELLO: &str = "Давайте проверим, как я вас слышу. Прочитайте вслух десять коротких фраз, \
     я их только запишу и ничего не сделаю. Запись останется на этом компьютере. \
     Не хотите, скажите «пропустить».";
const AGAIN: &str = "Не расслышал. Прочитайте ещё раз или скажите «пропустить».";
const SKIPPED: &str = "Хорошо, пропускаем.";
const LATER: &str = "Я вас не слышу. Проверьте, тот ли микрофон выбран в Windows и не выключен \
     ли он. К фразам вернёмся в другой раз.";

/// Самая долгая фраза, отсчётов: 20 с.
const LONGEST: usize = 16_000 * 20;
/// Дольше этого своей речи не ждём.
const OWN_SPEECH: Duration = Duration::from_secs(25);
/// Столько читают букву, если голоса нет и слова только на экране.
const READ_CHAR: Duration = Duration::from_millis(60);

/// Чем и где идёт разговор.
pub(crate) struct First<'a, R: Recognizer, T: Tts> {
    pub(crate) ear: &'a mut Ear<R>,
    pub(crate) mic: &'a Receiver<AudioFrame>,
    pub(crate) tts: &'a mut T,
    /// Показать фразу и держать её на экране; `None`: лица нет, фраза произносится.
    pub(crate) show: Option<&'a dyn Fn(&str)>,
    /// Понял ли Альфред услышанное (второе) как написанное (первое).
    pub(crate) understood: &'a mut dyn FnMut(&str, &str) -> bool,
    pub(crate) store: &'a FirstPhrases,
    /// Сколько ждать начала фразы.
    pub(crate) patience: Duration,
}

/// Одна прочитанная фраза.
struct Read {
    pcm: Vec<i16>,
    text: String,
}

impl<R: Recognizer, T: Tts> First<'_, R, T> {
    /// Провести знакомство и записать итог.
    pub(crate) fn run(mut self) -> io::Result<Outcome> {
        self.store.begin()?;
        self.say(HELLO);
        let outcome = self.read_all()?;
        let last = match outcome {
            Outcome::Done(n) => format!(
                "Готово, понял {n} из {}. Стереть записи можно словами «удали мои записи голоса».",
                FIRST_PHRASES.len()
            ),
            Outcome::Skipped => SKIPPED.to_owned(),
            Outcome::Later => LATER.to_owned(),
        };
        // Незаконченное не храним: числа из него не выйдет, а голос хозяина лежал бы зря.
        if !matches!(outcome, Outcome::Done(_)) {
            self.store.erase()?;
        }
        self.store.finish(outcome)?;
        self.say(&last);
        self.ear.reset();
        Ok(outcome)
    }

    fn read_all(&mut self) -> io::Result<Outcome> {
        let mut good = 0;
        for (n, phrase) in FIRST_PHRASES.iter().enumerate() {
            let mut read = self.ask(phrase);
            if read.as_ref().is_none_or(|r| r.text.is_empty()) {
                self.say(AGAIN);
                read = self.ask(phrase).or(read);
            }
            let Some(read) = read else {
                return Ok(Outcome::Later);
            };
            if is_skip(&read.text) {
                return Ok(Outcome::Skipped);
            }
            // Звук есть, а слов нет с первой же фразы: дело в микрофоне, дальше читать незачем.
            if n == 0 && read.text.is_empty() {
                return Ok(Outcome::Later);
            }
            let ok = !read.text.is_empty() && (self.understood)(phrase, &read.text);
            good += usize::from(ok);
            self.store.save(n, &read.pcm, &read.text, ok)?;
        }
        Ok(Outcome::Done(good))
    }

    /// Показать фразу и дождаться, пока её прочтут. `None`: тишина или слух сорвался.
    fn ask(&mut self, phrase: &str) -> Option<Read> {
        if let Some(show) = self.show {
            show(phrase);
        } else {
            self.say(&format!("Повторите: {phrase}."));
        }
        // Накопленное, пока говорил Альфред, к чтению не относится.
        while self.mic.try_recv().is_ok() {}
        self.ear.reset();
        self.listen()
    }

    fn listen(&mut self) -> Option<Read> {
        let mut pcm: Vec<i16> = Vec::new();
        let mut events = Vec::new();
        let mut heard = false;
        let until = Instant::now() + self.patience;
        loop {
            if !heard && Instant::now() >= until {
                return None;
            }
            let frame = self.mic.recv_timeout(self.patience).ok()?;
            // Пишется сырой звук микрофона: на нём потом сравнивают распознаватели.
            pcm.extend_from_slice(&frame);
            if !heard && pcm.len() > PREROLL {
                pcm.drain(..pcm.len() - PREROLL);
            }
            events.clear();
            self.ear.push(&frame, &mut events).ok()?;
            heard |= events.contains(&EarEvent::SpeechStarted);
            let ended = events.contains(&EarEvent::SpeechEnded);
            if ended || pcm.len() > LONGEST {
                let text = events.iter().find_map(|e| match e {
                    EarEvent::Final { text } => Some(text.to_string()),
                    _ => None,
                });
                return Some(Read {
                    pcm,
                    text: text.unwrap_or_default(),
                });
            }
        }
    }

    /// Сказать и дождаться конца: иначе Альфред записал бы себя.
    fn say(&mut self, text: &str) {
        let begun = Instant::now();
        let said = self.tts.begin_for(text).is_ok()
            && self.tts.speak_chunk(text).is_ok()
            && self.tts.end().is_ok();
        let sounds = self.tts.sound_probe().filter(|_| said);
        let mut sounded = false;
        while begun.elapsed() < OWN_SPEECH && sounds.as_ref().and_then(|p| p()) == Some(true) {
            sounded = true;
            std::thread::sleep(Duration::from_millis(50));
        }
        if !sounded {
            let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
            std::thread::sleep((READ_CHAR * chars).min(self.patience));
        }
    }
}

/// «Пропустить» и его близкие; имя рядом не мешает.
fn is_skip(text: &str) -> bool {
    let words = words(text);
    let said: Vec<&str> = words.iter().map(String::as_str).collect();
    matches!(
        said.as_slice(),
        ["пропустить"
            | "пропусти"
            | "пропускаем"
            | "пропускай"
            | "стоп"
            | "хватит"
            | "отмена"]
            | ["не", "хочу" | "надо" | "буду"]
    )
}

/// Те же ли это слова: без знаков, регистра, «ё» и имени Альфреда.
pub(crate) fn same_words(a: &str, b: &str) -> bool {
    words(a) == words(b)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !alfred_turn::is_own_name(&w.to_lowercase()))
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_ear::{EarError, FRAME, VadConfig};
    use alfred_voice::FakeTts;
    use std::cell::RefCell;
    use std::sync::mpsc::channel;

    struct Script(Vec<&'static str>);

    impl Recognizer for Script {
        fn accept(&mut self, _: &[i16]) -> Result<(), EarError> {
            Ok(())
        }
        fn partial(&mut self) -> Option<&str> {
            None
        }
        fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
            Ok((!self.0.is_empty()).then(|| self.0.remove(0).into()))
        }
        fn reset(&mut self) {}
    }

    /// Хозяин отвечает голосом на каждую показанную фразу, пока есть ответы.
    fn meet(tag: &str, answers: Vec<&'static str>) -> (FirstPhrases, Outcome, usize) {
        let home = std::env::temp_dir().join(format!("alf-first-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let store = FirstPhrases::new(&home);
        let cfg = VadConfig {
            end_silence_ms: 100,
            ..VadConfig::default()
        };
        let speaks = answers.len();
        let mut ear = Ear::with_config(Script(answers), cfg);
        let (tx, mic) = channel::<AudioFrame>();
        let voice: Vec<i16> = (0..FRAME)
            .map(|i| if i % 4 < 2 { 6000 } else { -6000 })
            .collect();
        let shown = RefCell::new(0);
        let late = std::sync::Mutex::new(Vec::new());
        let show = |_: &str| {
            *shown.borrow_mut() += 1;
            if *shown.borrow() > speaks {
                return;
            }
            // Звук идёт чуть позже показа: раньше него он считался бы накопленным.
            let (tx, voice) = (tx.clone(), voice.clone());
            late.lock().unwrap().push(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                for f in 0..50 {
                    let pcm = if (5..25).contains(&f) {
                        voice.clone()
                    } else {
                        vec![0; FRAME]
                    };
                    let _ = tx.send(pcm.into_boxed_slice());
                }
            }));
        };
        let outcome = First {
            ear: &mut ear,
            mic: &mic,
            tts: &mut FakeTts::default(),
            show: Some(&show),
            understood: &mut |a, b| same_words(a, b),
            store: &store,
            patience: Duration::from_millis(400),
        }
        .run()
        .unwrap();
        let shown = *shown.borrow();
        (store, outcome, shown)
    }

    #[test]
    fn ten_phrases_are_recorded_and_counted() {
        let mut said = FIRST_PHRASES.to_vec();
        said[0] = "алфред открой калькулятор";
        said[4] = "открой юлу";
        let (store, outcome, _) = meet("ten", said);
        assert_eq!(outcome, Outcome::Done(9));
        assert_eq!((store.count(), store.is_due()), (10, false));
        // Полсекунды до речи и сама речь: начало слова в записи есть.
        let wav = std::fs::metadata(store.dir().join("01.wav")).unwrap().len();
        assert!(wav > 25 * FRAME as u64 * 2, "{wav}");
        std::fs::remove_dir_all(store.dir().parent().unwrap()).unwrap();
    }

    #[test]
    fn skipping_or_silence_keeps_no_voice() {
        let (store, outcome, shown) = meet("skip", vec![FIRST_PHRASES[0], "Пропустить."]);
        assert_eq!((outcome, shown), (Outcome::Skipped, 2));
        assert_eq!((store.count(), store.is_due()), (0, false));
        std::fs::remove_dir_all(store.dir().parent().unwrap()).unwrap();

        let (store, outcome, shown) = meet("quiet", Vec::new());
        assert_eq!((outcome, shown), (Outcome::Later, 2));
        assert_eq!((store.count(), store.is_due()), (0, true));
        std::fs::remove_dir_all(store.dir().parent().unwrap()).unwrap();
    }
}
