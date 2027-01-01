//! Когда зазвучит фраза: сервис вместе со звуком присылает времена букв.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::Sounds;

/// Букв в секунду у спокойной русской речи: мера, когда времён в ответе нет.
const PACE: f64 = 12.5;

/// Времена букв одной порции звука, от её начала. Разбирается отдельно от звука: чужая перемена в
/// этом поле не должна лишить Альфреда голоса.
#[derive(Deserialize)]
struct Timed {
    alignment: Option<Letters>,
}

#[derive(Deserialize)]
struct Letters {
    chars: Vec<Box<str>>,
    // В справке встречаются оба написания.
    #[serde(rename = "charStartTimesMs", alias = "char_start_times_ms")]
    starts: Vec<f64>,
}

/// Отметки фраз одной реплики. Не прозвучавшие бросаются вместе с ней.
#[derive(Default)]
pub(super) struct Moments {
    /// Букв во всём отданном тексте.
    sent: u32,
    /// Букв, чей звук уже пришёл.
    voiced: f64,
    /// Какую букву ждут и кому сказать, когда она зазвучит.
    waiting: VecDeque<(u32, Sounds)>,
}

/// Знаки препинания и пробелы сервис вправе менять, буквы и цифры нет.
pub(super) fn letters(text: &str) -> u32 {
    u32::try_from(text.chars().filter(|c| c.is_alphanumeric()).count()).unwrap_or(u32::MAX)
}

fn after(at: Instant, secs: f64) -> Instant {
    at + Duration::try_from_secs_f64(secs).unwrap_or_default()
}

impl Moments {
    /// Текст ушёл сервису; `sounds` ждёт его первой буквы.
    pub(super) fn text(&mut self, text: &str, sounds: Option<Sounds>) {
        self.waiting.extend(sounds.map(|s| (self.sent, s)));
        self.sent = self.sent.saturating_add(letters(text));
    }

    /// Порция звука зазвучит в миг `begins` и продлится `lasts`; `answer` ответ с временами букв,
    /// если сервис их присылает.
    pub(super) fn sound(&mut self, answer: Option<&str>, begins: Instant, lasts: Duration) {
        let timed = answer.and_then(|a| serde_json::from_str::<Timed>(a).ok());
        let Some(timed) = timed.and_then(|t| t.alignment) else {
            self.by_pace(begins, lasts);
            return;
        };
        for (letter, start) in timed.chars.iter().zip(timed.starts) {
            let count = letters(letter);
            if count > 0 {
                self.reach(self.voiced, after(begins, start / 1000.0));
                self.voiced += f64::from(count);
            }
        }
    }

    /// Времён нет: буквы идут ровно.
    fn by_pace(&mut self, begins: Instant, lasts: Duration) {
        let spoken = self.voiced + lasts.as_secs_f64() * PACE;
        // Прозвучать может только отданное.
        let until = spoken.min(f64::from(self.sent));
        while let Some((letter, _)) = self.waiting.front()
            && f64::from(*letter) < until
        {
            let ahead = (f64::from(*letter) - self.voiced).max(0.0);
            self.reach(self.voiced + ahead, after(begins, ahead / PACE));
        }
        self.voiced = until;
    }

    /// Буква с номером `letter` звучит в миг `at`.
    fn reach(&mut self, letter: f64, at: Instant) {
        while let Some((_, sounds)) = self
            .waiting
            .pop_front_if(|(wanted, _)| f64::from(*wanted) <= letter)
        {
            sounds(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    /// Отметка, чей миг приходит в канал; брошенная закрывает его.
    fn mark() -> (Option<Sounds>, Receiver<Instant>) {
        let (tx, rx) = channel();
        let sounds: Sounds = Box::new(move |at| {
            let _ = tx.send(at);
        });
        (Some(sounds), rx)
    }

    #[test]
    fn a_phrase_is_marked_by_its_first_letter() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        let mut m = Moments::default();
        let ((one, first), (two, second), (three, third)) = (mark(), mark(), mark());
        m.text("Да. ", one);
        m.text("«Он» тут. ", two);
        m.text("Всё. ", three);
        // Порция кончается на середине второй фразы, а пробелов сервис прислал больше.
        let one = r#"{"alignment":{"chars":["Д","а","."," "," ","«","О"],
            "charStartTimesMs":[40,90,150,200,240,260,300],"charDurationsMs":[1,1,1,1,1,1,1]}}"#;
        m.sound(Some(one), now, ms(400));
        assert_eq!(first.try_recv().unwrap(), now + ms(40));
        assert_eq!(second.try_recv().unwrap(), now + ms(300));
        assert!(third.try_recv().is_err());
        let two = r#"{"alignment":{"chars":["н","»","т","у","т","В"],
            "char_start_times_ms":[0,10,20,30,40,70]}}"#;
        m.sound(Some(two), now + ms(400), ms(200));
        assert_eq!(third.try_recv().unwrap(), now + ms(470));
    }

    #[test]
    fn without_times_the_pace_tells_and_an_unspoken_phrase_is_dropped() {
        let now = Instant::now();
        let mut m = Moments::default();
        let ((one, first), (two, second), (three, third)) = (mark(), mark(), mark());
        m.text(&"а".repeat(25), one);
        m.text(&"б".repeat(25), two);
        m.sound(None, now, Duration::from_secs(3));
        assert_eq!(first.try_recv().unwrap(), now);
        assert_eq!(second.try_recv().unwrap(), now + Duration::from_secs(2));
        m.text("в", three);
        drop(m);
        assert!(third.recv().is_err());
    }
}
