//! Звонок со стороны слуха: тон из микрофона убирается, а слова отбоя гасят его без имени.

use alfred_ear::EarEvent;

use super::Ring;
use super::tone::Notches;
use super::words::{Off, off};

/// Столько после звонка тон ещё возвращается: буфер динамика, эхо комнаты и кадры, которые ждали
/// слуха, отсчётов (1,5 с).
const TAIL: u64 = 24_000;
/// Слово, начатое не позже этого после отбоя, ещё о звонке: хозяин не успел услышать, что стало тихо,
/// отсчётов (0,7 с).
const LATE_WORD: u64 = 11_200;

/// Что слуху делать с событием, пока звенит.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sifted {
    /// Отдать дальше.
    Pass(EarEvent),
    /// Отдать дальше другие слова: просьбу без отбоя перед ней. Звук фразы им уже не соответствует,
    /// ни в банк голоса, ни второму слуху он не годится.
    Rest(EarEvent),
    /// Слова были о звонке: дальше им идти незачем.
    Taken,
}

/// Звонок и то, что слух о нём помнит.
pub(crate) struct RingEar {
    ring: Ring,
    notches: Notches,
    clean: Vec<i16>,
    /// Позиция в звуке, где он последний раз звенел.
    rang: Option<u64>,
    /// Фраза идёт поверх звонка: слова отбоя в ней о нём, даже если он только что смолк.
    over: bool,
}

impl RingEar {
    pub(crate) fn new(ring: Ring) -> Self {
        Self {
            ring,
            notches: Notches::new(),
            clean: Vec::new(),
            rang: None,
            over: false,
        }
    }

    /// Кадр, который кончается на позиции `at`, без тона звонка.
    pub(crate) fn clean<'a>(&'a mut self, pcm: &'a [i16], at: u64) -> &'a [i16] {
        let echoes = self.is_within(at, TAIL);
        if self.ring.is_on() {
            if !echoes {
                self.notches = Notches::new();
            }
            self.rang = Some(at);
        } else if !echoes {
            return pcm;
        }
        self.clean.clear();
        self.notches.clean(pcm, &mut self.clean);
        &self.clean
    }

    /// Звенел ли он не раньше чем `most` отсчётов назад.
    fn is_within(&self, at: u64, most: u64) -> bool {
        self.rang.is_some_and(|rang| at < rang + most)
    }

    pub(crate) const fn ring(&self) -> &Ring {
        &self.ring
    }

    /// Говорит ли хозяин после этого кадра.
    pub(crate) fn owner_speaks(&self, on: bool) {
        self.ring.owner_speaks(on);
    }

    /// Разобрать событие слуха на позиции `at`. `voice`: звучит голос Альфреда, и отбой тогда
    /// относится и к нему.
    pub(crate) fn sift(&mut self, event: EarEvent, at: u64, voice: bool) -> Sifted {
        let is_on = self.ring.is_on();
        let (text, sure, last) = match &event {
            EarEvent::SpeechStarted => {
                self.over = is_on || self.is_within(at, LATE_WORD);
                return Sifted::Pass(event);
            }
            EarEvent::SpeechEnded => return Sifted::Pass(event),
            EarEvent::Partial { text, stable } => (text, *stable, false),
            EarEvent::Final { text } => (text, true, true),
        };
        self.over |= is_on;
        if !self.over {
            return Sifted::Pass(event);
        }
        self.over = !last;
        let said = off(text);
        if said == Off::No || (last && said == Off::Maybe) {
            return Sifted::Pass(event);
        }
        // Слово ещё может измениться, а по имени или одному «слышу» не ясно, что будет дальше.
        if !sure || said == Off::Maybe || (said == Off::Heard && !last) {
            return Sifted::Taken;
        }
        self.ring.hush();
        let text: Box<str> = match said {
            Off::Then(rest) => rest.into(),
            _ if voice => "стоп".into(),
            _ => return Sifted::Taken,
        };
        Sifted::Rest(if last {
            EarEvent::Final { text }
        } else {
            EarEvent::Partial { text, stable: true }
        })
    }
}
