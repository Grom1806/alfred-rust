//! Знак под стоящей картиной или листом: хозяина слышат, о нём думают или с ним говорят, а картине
//! это не мешает.
//!
//! Точек всего горсть, поэтому они лежат в слое надписей: сцену с картиной трогать не нужно.

use serde::Deserialize;

use super::notes::{Look, Note};
use crate::form::Rect;
use crate::math::lerp;

/// Что знак говорит хозяину.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sign {
    /// Слышу или говорю: волна по громкости голоса.
    Listen,
    /// Думаю: несколько точек перебегают.
    Think,
    /// Знака нет.
    Off,
}

/// Точек в волне.
const DOTS: u8 = 15;
/// Из стольких складывается раздумье.
const THINKS: u8 = 4;
/// Радиус точки и ширина её кромки.
const RADIUS: f32 = 2.6;
const RIM: f32 = 1.2;

/// Знак, как он сейчас выглядит.
#[derive(Debug, Default)]
pub struct Mark {
    /// Насколько он собран, от 0 до 1.
    shown: f32,
    /// 0: волна, 1: раздумье; между ними точки в пути.
    form: f32,
    /// Сглаженная громкость: сырая дрожала бы.
    loud: f32,
    time: f32,
}

impl Mark {
    /// Виден ли он ещё: пока да, нужны кадры.
    pub fn is_seen(&self) -> bool {
        self.shown > 0.0
    }

    /// Прошло `dt` секунд. Отдаёт точки с серединой в `at`; `None` значит, что знак расходится.
    pub fn turn(
        &mut self,
        sign: Option<Sign>,
        level: f32,
        at: [f32; 2],
        zoom: f32,
        dt: f32,
    ) -> Vec<Note> {
        let soft = |rate: f32| 1.0 - (-dt * rate).exp();
        let sign = sign.filter(|sign| *sign != Sign::Off);
        if let Some(sign) = sign {
            let form = if sign == Sign::Think { 1.0 } else { 0.0 };
            // Только появившийся знак сразу той формы, о которой просят.
            let turns = if self.is_seen() { soft(8.0) } else { 1.0 };
            self.form = lerp(self.form, form, turns);
        }
        let to = if sign.is_some() { 1.0 } else { 0.0 };
        self.shown = lerp(self.shown, to, soft(9.0));
        if sign.is_none() && self.shown < 0.02 {
            *self = Self::default();
            return Vec::new();
        }
        let loud = level.clamp(0.0, 1.0).powf(1.5);
        // Голос поднимает волну сразу, а опадает она мягко.
        let rate = if loud > self.loud { 18.0 } else { 5.0 };
        self.loud = lerp(self.loud, loud, soft(rate));
        self.time += dt;

        let dots: Vec<([f32; 2], f32)> = (0..DOTS).map(|i| self.dot(i)).collect();
        let note = |look, [x, y]: [f32; 2], r: f32| Note {
            text: "".into(),
            look,
            place: Rect {
                x: at[0] + (x - r) * zoom,
                y: at[1] + (y - r) * zoom,
                w: 2.0 * r * zoom,
                h: 2.0 * r * zoom,
            },
            tie: None,
            shown: self.shown,
            read: 1.0,
            grown: 0.0,
        };
        let rims = dots
            .iter()
            .map(|(spot, r)| note(Look::Rim, *spot, r + RIM * self.shown));
        let beads = dots.iter().map(|(spot, r)| note(Look::Bead, *spot, *r));
        rims.chain(beads).collect()
    }

    /// Место точки `i` относительно середины знака и её радиус.
    fn dot(&self, i: u8) -> ([f32; 2], f32) {
        let n = f32::from(i);
        let from_middle = n - f32::from(DOTS - 1) / 2.0;
        let edge = from_middle / f32::from(DOTS.div_ceil(2));
        let high = (1.0 - edge * edge) * (1.2 + 14.0 * self.loud);
        let wave = [from_middle * 9.0, high * (n * 0.8 - self.time * 7.0).sin()];

        // Точки волны сходятся в несколько, и по ним пробегает горб с передышкой в конце.
        let k = f32::from(i * THINKS / DOTS);
        let runs = (self.time * 3.6) % f32::from(THINKS + 1) - 0.5;
        let hump = (-(k - runs) * (k - runs) * 2.2).exp();
        let think = [(k - f32::from(THINKS - 1) / 2.0) * 17.0, -6.0 * hump];

        let [x, y] = [0, 1].map(|axis| lerp(wave[axis], think[axis], self.form));
        let radius = RADIUS + 1.4 * hump * self.form;
        // Расходясь, точки разлетаются и мельчают.
        let apart = 1.0 - self.shown;
        let spot = [x * (1.0 + 0.6 * apart), y + 16.0 * apart * (n * 2.4).sin()];
        (spot, radius * self.shown)
    }
}
