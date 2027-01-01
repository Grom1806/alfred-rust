//! Живой показ: фразы рассказчика и линии его картины.
//!
//! Мозг присылает их быстрее, чем голос говорит. Фраза уходит «Материи» в тот миг, когда зазвучала,
//! и её линии вместе с ней: пока слышно «корабль входит в шлюз», он и входит. Без голоса фразы идут
//! со скоростью чтения. Чистая логика: ни процесса, ни часов.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::stage::{PER_CHAR, reading};
use super::{Cue, Looks, Part};

/// Прошлая фраза уже должна была кончиться, а о следующей ни слуху ни духу: голос пропал.
const SILENT: Duration = Duration::from_secs(6);
/// Сколько стоит дорассказанная картина: рассмотреть её и спросить ещё.
const LOOKED_AT: Duration = Duration::from_secs(40);
/// Хозяин заговорил, глядя на картину: она дожидается ответа.
const ASKED: Duration = Duration::from_mins(1);
/// Рассказ, о конце которого никто не сказал.
const FORGOTTEN: Duration = Duration::from_mins(5);

/// Последняя линия рассказа: рисовать больше нечего.
const END: &str = "end";

#[derive(Debug, Clone, Copy)]
enum Sound {
    /// Голос ещё не сказал.
    Unknown,
    At(Instant),
    /// Фраза не прозвучит, её только читают.
    Never,
}

#[derive(Debug)]
struct Phrase {
    id: u64,
    text: Box<str>,
    lines: Vec<Box<str>>,
    sound: Sound,
    told: Instant,
}

/// Рассказ, который идёт, и картина, которая после него стоит.
#[derive(Debug, Default)]
pub(super) struct Story {
    /// Фразы, которые ещё не зазвучали.
    waiting: VecDeque<Phrase>,
    /// Строки, которые пора отдать «Материи».
    out: Vec<String>,
    /// Показ на экране, и вот до какого срока.
    leaves: Option<Instant>,
    /// Когда замолчит начатая фраза, примерно.
    quiet: Option<Instant>,
    ended: bool,
    drawn: bool,
    /// Знак под картиной, о котором «Материя» уже знает.
    sign: Option<&'static str>,
    /// Когда замолчит фраза, после которой пора показать, что он думает.
    thinks: Option<Instant>,
}

impl Story {
    /// Экран занят показом или вот-вот будет: остальное лицо ждёт.
    pub(super) fn is_on(&self) -> bool {
        self.leaves.is_some() || !self.waiting.is_empty()
    }

    /// На экране картина, и её можно продолжить.
    pub(super) const fn is_drawn(&self) -> bool {
        self.leaves.is_some() && self.drawn
    }

    /// Когда разбудить, если ничего не произойдёт.
    pub(super) fn until(&self) -> Option<Instant> {
        let next = self.waiting.front().map(|p| due(p, self.quiet));
        [next, self.leaves, self.thinks].into_iter().flatten().min()
    }

    /// Стоящая картина занимает экран, а хозяину всё равно нужно видеть, что его слышат и о нём
    /// думают: `state` лица уходит знаком под ней. Пока звучит рассказ, думать вслух незачем.
    pub(super) fn sign(&mut self, state: Option<&'static str>, now: Instant) {
        let state = state.filter(|_| self.is_drawn());
        let thinking = state == Some("think");
        let told = self.ended && self.waiting.is_empty();
        let speaks = self.quiet.filter(|quiet| *quiet > now);
        self.thinks = speaks.filter(|_| thinking && told);
        let sign = state.filter(|_| !thinking || told && speaks.is_none());
        if self.is_on() && sign != self.sign {
            let name = sign.unwrap_or("off");
            self.out.push(format!(r#"{{"sign":"{name}"}}"#));
        }
        self.sign = sign;
    }

    /// Рассказчик отдал фразу голосу.
    pub(super) fn told(&mut self, id: u64, text: Box<str>, now: Instant) {
        self.waiting.push_back(Phrase {
            id,
            text,
            lines: Vec::new(),
            sound: Sound::Unknown,
            told: now,
        });
    }

    /// Линия к последней фразе; если та уже звучит, рисуется сразу.
    pub(super) fn draw(&mut self, line: Box<str>, now: Instant) {
        if let Some(p) = self.waiting.back_mut() {
            p.lines.push(line);
        } else if self.leaves.is_some() {
            self.give(&line, now);
        }
    }

    /// Голос назвал миг, в который зазвучит фраза; `None`: не зазвучит.
    pub(super) fn sounds(&mut self, id: u64, at: Option<Instant>) {
        if let Some(p) = self.waiting.iter_mut().find(|p| p.id == id) {
            p.sound = at.map_or(Sound::Never, Sound::At);
        }
    }

    pub(super) fn cue(&mut self, cue: &Cue, now: Instant) {
        match cue {
            Cue::Do(..) | Cue::Ask | Cue::Rest | Cue::Stopped => self.close(),
            Cue::Looks(Looks::Away | Looks::Hide(None | Some(Part::Pictures | Part::All))) => {
                self.close();
            }
            // Пока рисовать нечего, держать экран не за чем: думающий мозг виден фигурой.
            Cue::Busy { long: true } if !self.drawn => self.close(),
            Cue::Say(text) if !text.trim().is_empty() => self.close(),
            Cue::Cut | Cue::Hush => self.hush(now),
            Cue::Called | Cue::Heard | Cue::Telling | Cue::Busy { .. } => {
                self.leaves = self.leaves.map(|at| at.max(now + ASKED));
            }
            _ => {}
        }
    }

    /// Начать фразы, чей миг пришёл, и убрать картину, на которую насмотрелись.
    pub(super) fn tick(&mut self, now: Instant) {
        let mut quiet = self.quiet;
        while let Some(p) = self.waiting.pop_front_if(|p| due(p, quiet) <= now) {
            self.start(&p, now);
            quiet = self.quiet;
        }
        if self.leaves.is_some_and(|at| at <= now) {
            self.close();
        }
    }

    /// Забрать строки для «Материи».
    pub(super) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.out)
    }

    /// «Материя» упала вместе с картиной; недосказанное начнёт новую.
    pub(super) fn lost(&mut self) {
        *self = Self {
            waiting: std::mem::take(&mut self.waiting),
            quiet: self.quiet,
            ..Self::default()
        };
    }

    fn close(&mut self) {
        *self = Self::default();
    }

    /// Голос оборвали: картина остаётся, продолжения у неё не будет.
    fn hush(&mut self, now: Instant) {
        self.waiting.clear();
        self.quiet = Some(now);
        if self.leaves.is_some() && !self.ended {
            self.give(END, now);
        }
    }

    fn start(&mut self, phrase: &Phrase, now: Instant) {
        let chars = u32::try_from(phrase.text.chars().count()).unwrap_or(u32::MAX);
        let next = self.waiting.front().map(|p| p.sound);
        let lasts = match (phrase.sound, next) {
            // Её только читают, и картина под ней идёт так же неспешно.
            (Sound::Never, _) => Some(reading(chars)),
            (_, Some(Sound::At(next))) => Some(next.saturating_duration_since(now)),
            _ => None,
        };
        let text = serde_json::Value::from(&*phrase.text);
        let seconds = lasts.map_or_else(String::new, |s| {
            format!(r#","seconds":{:.2}"#, s.as_secs_f32())
        });
        self.out.push(format!(
            r#"{{"state":"say","text":{text},"show":true{seconds}}}"#
        ));
        self.quiet = Some(now + lasts.unwrap_or(PER_CHAR * chars));
        self.leaves = Some(now + FORGOTTEN);
        self.ended = false;
        // Свою фразу «Материя» пишет на месте знака сама.
        self.sign = None;
        for line in &phrase.lines {
            self.give(line, now);
        }
    }

    fn give(&mut self, line: &str, now: Instant) {
        self.out
            .push(format!(r#"{{"draw":{}}}"#, serde_json::Value::from(line)));
        if line == END {
            self.ended = true;
            self.leaves = Some(self.quiet.map_or(now, |q| q.max(now)) + LOOKED_AT);
        } else {
            self.drawn = true;
        }
    }
}

/// Когда начинать фразу; `quiet`: когда замолчит прошлая.
fn due(phrase: &Phrase, quiet: Option<Instant>) -> Instant {
    let after = quiet.map_or(phrase.told, |q| q.max(phrase.told));
    match phrase.sound {
        Sound::At(at) => at,
        Sound::Never => after,
        Sound::Unknown => after + SILENT,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::{ActionId, Deed};
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_picture_starts_with_its_phrase_and_stands_after_the_last_one() {
        let t = Instant::now();
        let mut s = Story::default();
        s.told(1, "Вот лиса.".into(), t);
        s.draw("use fox".into(), t);
        s.told(2, "Она бежит.".into(), t);
        s.sounds(1, Some(t + ms(300)));
        s.sounds(2, Some(t + ms(1500)));
        // Пока голос молчит, на экране прежнее.
        s.tick(t + ms(299));
        assert!(s.take().is_empty() && s.is_on() && !s.is_drawn());
        assert_eq!(s.until(), Some(t + ms(300)));
        s.tick(t + ms(300));
        assert_eq!(
            s.take(),
            [
                r#"{"state":"say","text":"Вот лиса.","show":true,"seconds":1.20}"#,
                r#"{"draw":"use fox"}"#
            ]
        );
        assert!(s.is_drawn());
        s.tick(t + ms(1500));
        assert_eq!(
            s.take(),
            [r#"{"state":"say","text":"Она бежит.","show":true}"#]
        );
        // Мозг дописывает линии, когда фраза уже звучит.
        s.draw("move run fox".into(), t + ms(1600));
        s.draw(END.into(), t + ms(1700));
        assert_eq!(
            s.take(),
            [r#"{"draw":"move run fox"}"#, r#"{"draw":"end"}"#]
        );
        // Спросил, глядя на картину: она ждёт ответа и продолжается.
        let asked = t + LOOKED_AT;
        s.cue(&Cue::Heard, asked);
        s.cue(&Cue::Telling, asked + ms(2000));
        s.tick(asked + ms(30_000));
        assert!(s.is_drawn());
        s.told(3, "Хвост рыжий.".into(), asked + ms(30_000));
        s.draw(END.into(), asked + ms(30_000));
        s.sounds(3, Some(asked + ms(30_100)));
        s.tick(asked + ms(30_100));
        assert_eq!(s.take().len(), 2);
        let leaves = s.until().unwrap();
        s.tick(leaves);
        assert!(!s.is_on() && !s.is_drawn() && s.until().is_none());
    }

    #[test]
    fn without_a_voice_phrases_go_at_the_pace_of_reading() {
        let t = Instant::now();
        let mut s = Story::default();
        for id in 1..=3 {
            s.told(id, "Десять бук".into(), t);
        }
        // Первая не прозвучит, о второй голос не сказал ничего.
        s.sounds(1, None);
        s.tick(t);
        assert_eq!(s.take().len(), 1);
        let read = t + reading(10);
        assert_eq!(s.until(), Some(read + SILENT));
        s.sounds(2, None);
        s.sounds(3, None);
        s.tick(read);
        assert_eq!(s.take().len(), 1);
        s.tick(read + reading(10));
        assert_eq!(s.take().len(), 1);
    }

    #[test]
    fn a_standing_picture_stays_while_he_is_heard_and_thought_about() {
        let t = Instant::now();
        let mut s = Story::default();
        s.told(1, "Вот лиса.".into(), t);
        s.draw("use fox".into(), t);
        s.sounds(1, Some(t));
        s.tick(t);
        s.draw(END.into(), t);
        s.take();
        s.sign(Some("listen"), t);
        assert_eq!(s.take(), [r#"{"sign":"listen"}"#]);
        // Мозг взялся сразу, а фраза ещё звучит: сперва её дослушать.
        s.cue(&Cue::Busy { long: true }, t);
        s.sign(Some("think"), t);
        assert_eq!(s.take(), [r#"{"sign":"off"}"#]);
        let quiet = s.until().unwrap();
        s.sign(Some("think"), quiet);
        assert_eq!(s.take(), [r#"{"sign":"think"}"#]);
        assert!(s.is_drawn());
        s.cue(&Cue::Do(ActionId::new(1), Deed::default()), quiet);
        s.sign(None, quiet);
        assert!(!s.is_on() && s.take().is_empty());
    }

    #[test]
    fn a_broken_voice_keeps_the_picture_and_a_deed_takes_its_place() {
        let t = Instant::now();
        let mut s = Story::default();
        let begin = |s: &mut Story| {
            s.told(1, "Вот лиса.".into(), t);
            s.draw("use fox".into(), t);
            s.told(2, "Она бежит.".into(), t);
            s.sounds(1, Some(t));
            s.tick(t);
            s.take()
        };
        begin(&mut s);
        s.cue(&Cue::Cut, t);
        s.cue(&Cue::Hush, t);
        assert_eq!(s.take(), [r#"{"draw":"end"}"#]);
        assert_eq!(s.until(), Some(t + LOOKED_AT));
        // Отметка оборванной фразы приходит следом и ничего не начинает.
        s.sounds(2, None);
        s.tick(t);
        assert!(s.take().is_empty() && s.is_drawn());
        for cue in [
            Cue::Stopped,
            Cue::Do(ActionId::new(1), Deed::default()),
            Cue::Say("Пять часов.".into()),
        ] {
            s.close();
            begin(&mut s);
            s.cue(&cue, t);
            assert!(!s.is_on() && s.take().is_empty(), "{cue:?}");
        }
    }
}
