//! Витки. Точки стоят через равные отрезки пути, поэтому место на узоре и время связаны прямо.

use std::f32::consts::{PI, TAU};

use super::{Face, Grain, Path, levels, peak};

/// Спираль от середины к краю.
#[derive(Clone, Copy, Debug)]
pub(super) struct Coil {
    /// Расстояние между витками.
    pitch: f32,
    /// Откуда начинается.
    pub(super) inner: f32,
    /// Где кончается.
    pub(super) outer: f32,
    turns: f32,
    /// Рост длины пути с углом и вся длина.
    grow: f32,
    long: f32,
}

impl Coil {
    fn new(radius: f32, pitch: f32, inner: f32) -> Self {
        let turns = ((radius - pitch * 0.5 - inner) / pitch).max(1.0);
        let grow = pitch / (4.0 * PI);
        let whole = turns * TAU;
        Self {
            pitch,
            inner,
            outer: inner + pitch * turns,
            turns,
            grow,
            long: grow * whole * whole + inner * whole,
        }
    }

    /// Угол, до которого тянется такая доля пути.
    fn angle(&self, time: f32) -> f32 {
        let far = self.long * time.clamp(0.0, 1.0);
        ((self.inner * self.inner + 4.0 * self.grow * far).sqrt() - self.inner) / (2.0 * self.grow)
    }

    fn place(&self, angle: f32) -> [f32; 2] {
        let r = self.inner + self.pitch * angle / TAU;
        [angle.sin() * r, -angle.cos() * r]
    }

    pub(super) fn at(&self, time: f32) -> [f32; 2] {
        self.place(self.angle(time))
    }

    /// Доля пути до этого угла.
    pub(super) fn time(&self, angle: f32) -> f32 {
        let angle = angle.clamp(0.0, self.turns * TAU);
        (self.grow * angle * angle + self.inner * angle) / self.long
    }

    /// Ближайшее к точке место спирали, углом.
    pub(super) fn near(&self, [x, y]: [f32; 2]) -> f32 {
        let turn = x.atan2(-y).rem_euclid(TAU);
        let ring = ((x.hypot(y) - self.inner) / self.pitch - turn / TAU)
            .round()
            .clamp(0.0, self.turns.ceil());
        (turn + TAU * ring).clamp(0.0, self.turns * TAU)
    }

    /// Куда пришёл палец, который вёл от угла `from`.
    pub(super) fn follow(&self, from: f32, at: [f32; 2]) -> f32 {
        let mut step = at[0].atan2(-at[1]) - from.rem_euclid(TAU);
        step -= TAU * (step / TAU).round();
        let turned = (from + step).clamp(0.0, self.turns * TAU);
        let off = at[0].hypot(at[1]) - self.inner - self.pitch * turned / TAU;
        if off.abs() > self.pitch * 1.7 {
            self.near(at)
        } else {
            turned
        }
    }
}

pub(super) fn face(room: [f32; 2], loud: &[u8], small: bool) -> Face {
    let side = room[0].min(room[1]).max(12.0);
    let middle = [room[0] / 2.0, room[1] / 2.0];
    let (pitch, inner, gap) = if small {
        (side * 0.128, side * 0.105, 0.98)
    } else {
        ((side / 50.0).clamp(6.4, 10.5), side * 0.135, 0.95)
    };
    let coil = Coil::new(side / 2.0, pitch, inner);
    let count = ((coil.long / (pitch * gap)) as usize).max(8);
    let even = if small {
        levels(loud, count)
    } else {
        Vec::new()
    };
    let grains = (0..count)
        .map(|n| {
            let time = (n as f32 + 0.5) / count as f32;
            let [x, y] = coil.at(time);
            let r = if small {
                side * (0.014 + 0.046 * even.get(n).copied().unwrap_or(0.0))
            } else {
                pitch * (0.085 + 0.375 * peak(loud, n, count).powf(0.95))
            };
            Grain {
                at: [middle[0] + x, middle[1] + y],
                r,
                time,
            }
        })
        .collect();
    Face {
        grains,
        sand: Vec::new(),
        pitch,
        head: if small { side * 0.07 } else { pitch * 0.52 },
        core: inner,
        path: Path::Coil { coil, middle },
        turned: 0.0,
    }
}
