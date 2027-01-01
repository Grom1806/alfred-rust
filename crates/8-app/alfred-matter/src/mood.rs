//! Чем фигура занята в беседе: слушает, кивает, записывает, думает, говорит.
//!
//! Здесь решается, что из этого видно сейчас и насколько. Как оно выглядит, описано в самой фигуре
//! позами её частей, поэтому собеседником может стать любой персонаж, а не один человечек.

use std::f32::consts::TAU;

use serde::Deserialize;

/// Занятие, для которого у части фигуры может быть своя поза.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    /// Слушает: хозяин говорит.
    Hear,
    /// Записывает за ним.
    Write,
    /// Думает над ответом.
    Think,
    /// Говорит сам.
    Say,
    /// Кивает: хозяин договорил мысль.
    Agree,
    /// Открывает рот в такт своему голосу.
    Voice,
}

/// Сколько занятий в [`Mood`].
const KINDS: usize = 6;

/// Насколько видно каждое занятие, от 0 до 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moods([f32; KINDS]);

impl Moods {
    /// Насколько видно `mood`.
    pub fn of(&self, mood: Mood) -> f32 {
        self.0[mood as usize]
    }

    /// То же самое, но `mood` видно на `share`.
    #[must_use]
    pub fn with(mut self, mood: Mood, share: f32) -> Self {
        self.0[mood as usize] = share;
        self
    }
}

/// Чей сейчас ход в беседе.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    /// Беседы нет.
    #[default]
    Nobody,
    /// Говорит хозяин.
    Listen,
    /// Он договорил, и над ответом думают.
    Think,
    /// Говорит собеседник.
    Say,
}

/// Собеседник во времени: из хода беседы и громкости складывается то, что он делает.
#[derive(Clone, Debug, Default)]
pub struct Mind {
    turn: Turn,
    /// Сколько секунд идёт этот ход, сколько из них звучал голос и сколько уже тихо.
    lasts: f32,
    sounded: f32,
    quiet: f32,
    /// Сколько секунд речи хозяина ещё без кивка.
    owed: f32,
    /// Сколько секунд идёт кивок; меньше нуля, пока он только ждёт.
    nod: Option<f32>,
    /// Показанное догоняет `led`, а то догоняет цель: движение начинается мягко, без рывка.
    led: Moods,
    now: Moods,
}

impl Mind {
    /// Ход перешёл к `turn`.
    pub fn pass(&mut self, turn: Turn) {
        /// Столько он собирается из точек: до этого здороваться некому.
        const SITS_DOWN: f32 = 2.0;
        if turn == self.turn {
            return;
        }
        if self.turn == Turn::Nobody {
            self.nod = Some(-SITS_DOWN);
            self.owed = 0.0;
        }
        self.turn = turn;
        self.lasts = 0.0;
        self.sounded = 0.0;
    }

    /// Прошло `dt` секунд, голос звучит с громкостью `level` от 0 до 1.
    pub fn live(&mut self, level: f32, dt: f32) {
        /// Тише этого не голос.
        const AUDIBLE: f32 = 0.05;
        /// За столько секунд цель почти догнана.
        const SOFT: f32 = 0.16;
        self.lasts += dt;
        self.quiet += dt;
        if level > AUDIBLE {
            self.quiet = 0.0;
            self.sounded += dt;
            if self.turn == Turn::Listen {
                self.owed += dt;
            }
        }
        let quick = 1.0 - (-dt / SOFT).exp();
        for mood in [Mood::Hear, Mood::Write, Mood::Think, Mood::Say] {
            let wanted = if self.is_at(mood) { 1.0 } else { 0.0 };
            let (led, now) = (self.led.of(mood), self.now.of(mood));
            self.led = self.led.with(mood, led + (wanted - led) * quick);
            self.now = self.now.with(mood, now + (led - now) * quick);
        }
        let nod = self.nod(dt);
        self.now = self.now.with(Mood::Agree, nod);
    }

    /// Чем он занят, если `voice` это громкость его собственного голоса.
    pub fn moods(&self, voice: f32) -> Moods {
        self.now.with(Mood::Voice, voice)
    }

    /// Слышно ли сейчас хозяина, а не его самого.
    pub fn hears(&self) -> bool {
        matches!(self.turn, Turn::Listen | Turn::Think)
    }

    fn is_at(&self, mood: Mood) -> bool {
        /// Столько он дописывает сказанное, прежде чем задуматься.
        const NOTES: f32 = 1.0;
        match (self.turn, mood) {
            (Turn::Listen, Mood::Hear) => self.sounded > 0.0 && self.quiet < 2.0,
            // Пишет не всё подряд: послушал, записал, снова поднял глаза.
            (Turn::Listen, Mood::Write) => self.quiet < 0.9 && self.sounded % 7.0 > 3.2,
            (Turn::Think, Mood::Write) => self.lasts < NOTES,
            (Turn::Think, Mood::Think) => self.lasts >= NOTES,
            (Turn::Say, Mood::Say) => self.sounded > 0.0 && self.quiet < 0.8,
            _ => false,
        }
    }

    /// Кивнуть, когда хозяин договорил: в его паузе или как только ход перешёл дальше.
    fn nod(&mut self, dt: f32) -> f32 {
        /// Короче этого ещё не мысль, а такая тишина уже пауза.
        const THOUGHT: f32 = 1.2;
        const PAUSE: f32 = 0.55;
        /// Два кивка подряд, второй слабее.
        const TAKES: f32 = 1.3;
        if self.owed > THOUGHT && (self.quiet > PAUSE || self.turn != Turn::Listen) {
            self.owed = 0.0;
            self.nod = Some(0.0);
        }
        let since = self.nod.map(|since| since + dt);
        self.nod = since.filter(|since| *since < TAKES);
        let part = self.nod.map_or(0.0, |since| since.max(0.0) / TAKES);
        (part * TAU).sin().powi(2) * (1.0 - 0.6 * part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(mind: &mut Mind, level: f32, seconds: f32) -> Moods {
        for _ in 0..(seconds * 60.0) as usize {
            mind.live(level, 1.0 / 60.0);
        }
        mind.moods(0.0)
    }

    #[test]
    fn he_listens_writes_nods_thinks_and_answers() {
        let mut mind = Mind::default();
        mind.pass(Turn::Listen);
        // Пока молчат, он просто сидит.
        let still = live(&mut mind, 0.0, 4.0);
        assert!(still.of(Mood::Hear) < 0.01 && still.of(Mood::Write) < 0.01);

        let hears = live(&mut mind, 0.5, 3.0);
        assert!(hears.of(Mood::Hear) > 0.9 && hears.of(Mood::Write) < 0.01);
        assert!(live(&mut mind, 0.5, 2.0).of(Mood::Write) > 0.9);

        // Кивает в паузе, а не посреди слова, и только один раз.
        assert!(mind.moods(0.0).of(Mood::Agree) < 0.01);
        let nods: Vec<f32> = (0..240)
            .map(|_| live(&mut mind, 0.0, 1.0 / 60.0).of(Mood::Agree))
            .collect();
        let first = nods.iter().position(|share| *share > 0.5).unwrap_or(0);
        assert!((33..60).contains(&first), "{first}");
        assert!(nods[150..].iter().all(|share| *share < 0.01));

        mind.pass(Turn::Think);
        assert!(live(&mut mind, 0.0, 0.9).of(Mood::Write) > 0.8);
        assert!(live(&mut mind, 0.0, 1.5).of(Mood::Think) > 0.8);
        mind.pass(Turn::Say);
        let says = live(&mut mind, 0.5, 1.5);
        assert!(says.of(Mood::Say) > 0.9 && says.of(Mood::Think) < 0.02);
    }
}
