//! Живой узор: прошедшее тёмное, впереди светлое, от головы бегут волны голоса, палец раздвигает
//! точки, а новая запись перетекает из прежней.

use std::f32::consts::PI;

use crate::face::{Face, Kind};
use crate::kit::{Ink, Rect, Ui, mix, smooth};

/// Сколько прежний узор перетекает в новый.
const FLOW: f64 = 0.95;

/// Из чего сделан узор: сменилось что-нибудь из этого, и его надо собрать заново.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Made {
    pub(super) kind: Kind,
    pub(super) room: [f32; 2],
    /// Номер записи и её громкости.
    pub(super) wave: u64,
}

/// Узор и то, из чего он сейчас перетекает.
#[derive(Debug, Default)]
pub(super) struct Pattern {
    face: Option<Face>,
    was: Option<Face>,
    since: f64,
    made: Made,
}

/// Что сейчас происходит с записью.
#[derive(Clone, Copy, Debug)]
pub(super) struct Now {
    /// Какая часть прошла, от 0 до 1.
    pub(super) time: f32,
    /// Громкость этого мига, от 0 до 1.
    pub(super) level: f32,
    /// Палец на узоре.
    pub(super) finger: Option<[f32; 2]>,
    /// Какой миг под указателем: там встанет кольцо.
    pub(super) aim: Option<f32>,
}

impl Pattern {
    /// Собрать узор, если он ещё не такой.
    pub(super) fn set(&mut self, made: Made, loud: &[u8], now: f64, still: bool) {
        if self.face.is_some() && self.made == made {
            return;
        }
        let face = Face::new(made.kind, made.room, loud);
        let was = self.face.replace(face);
        // Окно тянут за край: узор просто растёт вместе с ним, перетекать ему не из чего.
        let stretched = self.made.kind == made.kind && self.made.wave == made.wave;
        self.made = made;
        if stretched || still {
            self.was = None;
        } else if let Some(was) = was {
            self.was = Some(was);
            self.since = now;
        }
    }

    pub(super) fn face(&mut self) -> Option<&mut Face> {
        self.face.as_mut()
    }

    /// Нарисовать узор в этом месте.
    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, now: &Now) {
        let flow = ((ui.now() - self.since) / FLOW) as f32;
        if flow >= 1.0 {
            self.was = None;
        }
        let Some(face) = &self.face else { return };
        if self.was.is_some() {
            ui.stay_awake();
        }
        let (ink, pale, live) = (ui.look.ink, ui.look.pale, ui.look.live);
        let mover = Mover {
            place,
            head: face.at(now.time),
            now,
            beat: ui.now(),
            size: (place.w.min(place.h) / 500.0).max(0.6),
            reach: (face.pitch * 2.7).max(20.0),
            was: self.was.as_ref().map(|was| (was, flow)),
        };
        let passed = face.passed(now.time);
        if self.was.is_none() {
            let gone = face.sand_passed(now.time);
            for (n, grain) in face.sand.iter().enumerate() {
                let at = [place.x + grain.at[0], place.y + grain.at[1]];
                ui.dot(at, grain.r, if n < gone { ink } else { pale });
            }
        }
        let count = face.grains.len();
        // Сначала то, что впереди: прошедшее ложится поверх.
        for (from, to, paint) in [(passed, count, pale), (0, passed, ink)] {
            for (n, grain) in face.grains.iter().enumerate().take(to).skip(from) {
                let [x, y, r] = mover.at(n, count, [grain.at[0], grain.at[1], grain.r]);
                ui.dot([x, y], r, paint);
            }
        }
        if self.was.is_none() || flow > 0.6 {
            let [x, y] = mover.head;
            let r = face.head * (1.0 + 0.46 * now.level);
            ui.dot([place.x + x, place.y + y], r, live);
        }
        if let Some(aim) = now.aim {
            let [x, y] = face.at(aim);
            ring(ui, [place.x + x, place.y + y], face.head * 1.45, live);
        }
    }
}

/// Кольцо из точек вокруг мига под указателем.
fn ring(ui: &mut Ui<'_>, [x, y]: [f32; 2], r: f32, ink: Ink) {
    const BEADS: usize = 12;
    for n in 0..BEADS {
        let (sin, cos) = (n as f32 / BEADS as f32 * 2.0 * PI).sin_cos();
        ui.dot([x + sin * r, y + cos * r], 1.15, ink);
    }
}

/// Куда сдвинута точка узора в этот миг.
struct Mover<'a> {
    place: Rect,
    head: [f32; 2],
    now: &'a Now,
    beat: f64,
    size: f32,
    reach: f32,
    was: Option<(&'a Face, f32)>,
}

impl Mover<'_> {
    fn at(&self, n: usize, count: usize, [mut x, mut y, mut r]: [f32; 3]) -> [f32; 3] {
        if let Some((was, flow)) = self.was {
            let old = was.grains.get(n * was.grains.len() / count.max(1));
            if let Some(old) = old {
                let k = smooth(flow * 1.78 - n as f32 / count as f32 * 0.5);
                // По дороге точки расходятся веером, а не едут строем.
                let arc = (PI * k).sin();
                let stray = |by: usize, wide: usize| (n * by % wide) as f32 - wide as f32 / 2.0;
                x = mix(old.at[0], x, k) + arc * stray(37, 17) * 1.7;
                y = mix(old.at[1], y, k) + arc * stray(53, 19) * 1.7;
                r = mix(old.r, r, k) * (1.0 - 0.3 * arc);
            }
        }
        let (size, level) = (self.size, self.now.level);
        if level > 0.02 {
            let (dx, dy) = (x - self.head[0], y - self.head[1]);
            let far = dx.hypot(dy) + 0.1;
            if far < 150.0 * size {
                let beat = f64::from(far * 0.26 / size) - self.beat * 13.0;
                let push = level * 4.6 * size * (-far / (44.0 * size)).exp() * beat.sin() as f32;
                x += dx / far * push;
                y += dy / far * push;
                r *= 1.0 + push * 0.05;
            }
        }
        if let Some(finger) = self.now.finger {
            let (dx, dy) = (x + self.place.x - finger[0], y + self.place.y - finger[1]);
            let far = dx.hypot(dy) + 0.1;
            if far < self.reach {
                let near = 1.0 - far / self.reach;
                let push = near * near * self.reach * 0.36;
                x += dx / far * push;
                y += dy / far * push;
                r *= 1.0 + near * 0.5;
            }
        }
        [x + self.place.x, y + self.place.y, r]
    }
}

/// Маленький узор записи: строка списка, знак окна. `time`: сколько прошло, если она играет.
pub(super) fn small(ui: &mut Ui<'_>, face: &Face, at: [f32; 2], time: Option<f32>, warm: f32) {
    let (ink, pale, live) = (ui.look.ink, ui.look.pale, ui.look.live);
    let passed = time.map_or(0, |time| face.passed(time));
    let ahead = pale.mix(ink, if time.is_some() { 0.0 } else { warm });
    let count = face.grains.len().max(1) as f32;
    for (n, grain) in face.grains.iter().enumerate() {
        let swell = ui.wave_over(warm, n as f32 / count);
        let paint = if n < passed { ink } else { ahead };
        ui.dot(
            [at[0] + grain.at[0], at[1] + grain.at[1]],
            grain.r * swell,
            paint,
        );
    }
    if let Some(time) = time {
        let [x, y] = face.at(time);
        ui.dot([at[0] + x, at[1] + y], face.head, live);
    }
}

/// Знак плеера в строке с названием. `time`: какая часть записи прошла.
pub(super) fn sign(ui: &mut Ui<'_>, [x, y]: [f32; 2], time: f32) {
    const RINGS: [(f32, usize); 3] = [(3.7, 7), (6.7, 13), (9.7, 19)];
    let (ink, pale, live) = (ui.look.ink, ui.look.pale, ui.look.live);
    let all: usize = RINGS.iter().map(|(_, beads)| beads).sum();
    let gone = (time * all as f32).round() as usize;
    let mut n = 0;
    for (r, beads) in RINGS {
        for bead in 0..beads {
            let (sin, cos) = (bead as f32 / beads as f32 * 2.0 * PI).sin_cos();
            let paint = if n < gone { ink } else { pale };
            ui.dot([x + sin * r, y - cos * r], 1.1, paint);
            n += 1;
        }
    }
    ui.dot([x, y], 1.7, live);
}
