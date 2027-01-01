//! Дорога от знака к окну и место точки на ней.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::{Cloth, Sign};
use crate::kit::{mix, rest, spread};

/// Дорога от знака к окну.
#[derive(Clone, Copy, Debug)]
pub(super) struct Road {
    pub(super) sign: Sign,
    /// Куда она ведёт и что у неё сбоку.
    up: [f32; 2],
    side: [f32; 2],
    /// Толщина жгута и то, насколько дорога выгнута.
    rope: f32,
    bend: f32,
    /// Окно вдоль дороги: от какой её точки и сколько.
    pub(super) deep: [f32; 2],
    /// Половина ширины окна поперёк дороги.
    pub(super) across: f32,
}

impl Road {
    pub(super) fn new(sign: Sign, cloth: &Cloth, scale: f32) -> Self {
        let half = cloth.room.map(|side| side / 2.0);
        let way = [0, 1].map(|n| cloth.corner[n] + half[n] - sign.at[n]);
        let far = way[0].hypot(way[1]);
        // Окно может стоять и прямо на знаке: тогда точки поднимаются.
        let up = if far < 1.0 {
            [0.0, -1.0]
        } else {
            way.map(|part| part / far)
        };
        let side = [-up[1], up[0]];
        let along = |way: [f32; 2]| half[0] * way[0].abs() + half[1] * way[1].abs();
        let (deep, across) = (along(up), along(side));
        let reach = far + deep;
        // Дорога вбок выгибается вверх: под ней край экрана.
        let over = if side[1] > 0.0 { -1.0 } else { 1.0 };
        Self {
            sign,
            up,
            side,
            rope: (across * 0.42).min(reach * 0.30).max(24.0 * scale),
            bend: reach * (0.05 + 0.16 * up[0].abs()) * over,
            deep: [far - deep, 2.0 * deep],
            across,
        }
    }

    /// Место, отсчитанное вдоль дороги и поперёк неё.
    pub(super) fn split(&self, at: [f32; 2]) -> [f32; 2] {
        let [x, y] = [at[0] - self.sign.at[0], at[1] - self.sign.at[1]];
        [
            x * self.up[0] + y * self.up[1],
            x * self.side[0] + y * self.side[1],
        ]
    }

    /// Точка знака, из которой она выходит.
    pub(super) fn start(&self, bird: &Bird) -> [f32; 2] {
        let [x, y] = self.sign.at;
        [x + 1.5 * self.sign.gap * wave(bird.knot), y]
    }

    /// Где точка в воздухе, когда пройдена доля `s` её дороги, и насколько она близко к зрителю.
    pub(super) fn air(&self, bird: &Bird, s: f32, t: f32) -> ([f32; 2], f32) {
        let left = 1.0 - s;
        // Быстро из знака, мягко на место.
        let gone = 1.0 - left * left * left * left.sqrt();
        let high = 4.0 * s * left;
        let bulge = spread(-0.10, 0.45, s) * (1.0 - spread(0.50, 1.0, s));
        let turn = bird.turn + 5.2 * t - 3.4 * s;
        let (sin, cos) = (wave(turn), wave(turn + FRAC_PI_2));
        let x = bird.aside * spread(0.22, 1.0, s)
            + self.rope * bird.wide * bulge * sin
            + (self.bend + bird.off[0]) * high;
        let y = bird.along * gone + self.rope * 0.30 * bulge * cos + bird.off[1] * high;
        // Четыре струи из точек знака свиваются в одну.
        let row = 1.5 * self.sign.gap * (1.0 - spread(0.0, 0.42, s)) * wave(bird.knot + 11.0 * s);
        let at = [
            self.sign.at[0] + self.up[0] * y + self.side[0] * x + row,
            self.sign.at[1] + self.up[1] * y + self.side[1] * x,
        ];
        (at, 1.0 + 0.45 * cos * bulge)
    }
}

/// Одна точка: куда сядет и как летит.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bird {
    pub(super) to: [f32; 2],
    /// То же место вдоль дороги и поперёк неё.
    pub(super) along: f32,
    pub(super) aside: f32,
    /// Когда выходит и какую долю дороги проходит за секунду.
    pub(super) leaves: f32,
    pub(super) haste: f32,
    /// Из которой точки знака: угол, под которым она видна в скрученном ряду.
    pub(super) knot: f32,
    /// Где она в поперечнике жгута: угол и как далеко от середины.
    pub(super) turn: f32,
    pub(super) wide: f32,
    /// Своё место в толще стаи, чтобы летящие рядом не слились в нить.
    pub(super) off: [f32; 2],
    pub(super) size: f32,
    /// Краска в воздухе и на листе.
    pub(super) airy: [f32; 3],
    pub(super) goal: [f32; 3],
}

/// Синус с ошибкой в тысячную: для полёта этого хватает, а считать его на каждую точку дешевле.
fn wave(a: f32) -> f32 {
    // Прибавка держит число выше нуля: тогда отбросить целые обороты значит просто округлить вниз.
    let turns = a / TAU + 64.0;
    let p = (turns - turns as i32 as f32) * 2.0 - 1.0;
    let y = 4.0 * p * (p.abs() - 1.0);
    y + 0.225 * (y * y.abs() - y)
}

/// Плавный шум от 0 до 1.
pub(super) fn noise(x: f32, y: f32) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let (u, v) = (spread(0.0, 1.0, x - left), spread(0.0, 1.0, y - top));
    let at = |dx: i32, dy: i32| {
        let (x, y) = (left as i32 + dx, top as i32 + dy);
        rest(x.wrapping_mul(7_919).wrapping_add(y.wrapping_mul(104_729)) as u32 as usize)
    };
    let row = |dy: i32| mix(at(0, dy), at(1, dy), u);
    mix(row(0), row(1), v)
}
