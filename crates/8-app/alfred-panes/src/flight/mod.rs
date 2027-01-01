//! Полёт: окно собирается из точек, которые выходят из знака Альфреда, и так же уходит в него.
//!
//! Здесь только счёт: где каждая точка в эту секунду, какого она размера и цвета. Рисует её слой
//! поверх экрана, `sys::veil`. Все места в точках экрана, поэтому масштаб у знака и у окна может
//! быть разный.
//!
//! Стая это лист окна, скрученный в жгут. У каждой точки есть место на листе, и соседи по листу
//! летят рядом: жгут выходит из знака, вертится, распускается и ложится на сетку. Оттого в нём видны
//! складки, а не россыпь.

mod cloth;
mod road;
mod run;

use std::f32::consts::PI;

use crate::kit::{Ink, mix, rest, spread};
use crate::look::Palette;
pub use cloth::Cloth;
use cloth::{colors, ranks};
use road::{Bird, Road, noise};
pub use run::{Run, Step};

/// Такую долю шага занимает радиус точки, когда она села: видно, что лист собран из точек.
const LANDED: f32 = 0.36;

/// Точка слоя, как её читает видеокарта.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Grain {
    /// Середина от угла слоя.
    pub at: [f32; 2],
    /// Радиус. Меньше нуля: точка села в свою клетку и срастается с соседними.
    pub r: f32,
    /// Краска, всегда плотная.
    pub ink: [u8; 4],
}

/// Знак Альфреда, из которого выходят точки: четыре в ряд.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    /// Середина ряда.
    pub at: [f32; 2],
    /// Между соседними.
    pub gap: f32,
    /// Радиус точки.
    pub r: f32,
}

/// Кадр окна, который раздают точкам. Без `Debug`: в кадре может быть личное.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    /// Ширина и высота в точках экрана.
    pub size: [u32; 2],
    /// По четыре байта на точку, синий первым, строка за строкой.
    pub pixels: &'a [u8],
}

/// Где окно и знак. Места от угла главного экрана, как их называет Windows.
#[derive(Clone, Copy, Debug)]
pub struct Ground {
    /// Левый верхний угол окна.
    pub corner: [i32; 2],
    /// Точек экрана в единице Windows у этого окна.
    pub scale: f32,
    /// Знак.
    pub sign: Sign,
    /// Все экраны вместе: угол и размер. Дальше них слой не нужен.
    pub desk: [i32; 4],
}

/// Сколько длится каждая часть полёта, в секундах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Пока из знака не вышла последняя точка.
    leave: f32,
    /// Дорога самой неспешной точки.
    fly: f32,
    /// Пока севшая точка не сомкнулась с соседними.
    close: f32,
}

impl Pace {
    /// Обычное окно: три четверти секунды.
    pub const USUAL: Self = Self {
        leave: 0.25,
        fly: 0.39,
        close: 0.11,
    };
    /// Тихое окно: полсекунды.
    pub const QUIET: Self = Self {
        leave: 0.16,
        fly: 0.26,
        close: 0.08,
    };

    /// Весь полёт.
    pub const fn whole(self) -> f32 {
        self.leave + self.fly + self.close
    }
}

/// Полёт одного окна.
#[derive(Clone)]
pub struct Flight {
    birds: Vec<Bird>,
    /// Точки кадра: память занята один раз на весь полёт.
    grains: Vec<Grain>,
    cloth: Cloth,
    road: Road,
    pace: Pace,
    layer: [i32; 4],
}

impl Flight {
    /// Раздать точкам кадр окна и посчитать дорогу каждой.
    pub fn new(picture: Picture<'_>, ground: &Ground, pace: Pace, look: &Palette) -> Self {
        let scale = ground.scale;
        let cloth = Cloth::new(ground.corner.map(|v| v as f32), picture.size, scale);
        let road = Road::new(ground.sign, &cloth, scale);
        let ranks = ranks(&cloth, &road, scale);
        let birds = colors(picture, &cloth, look.paper)
            .into_iter()
            .zip(ranks)
            .enumerate()
            .map(|(n, (goal, rank))| {
                let to = cloth.place(n);
                let [along, aside] = road.split(to);
                let [h0, h1, h2, h3, h4] = [2, 3, 4, 5, 6].map(|k| rest(n * 7 + k));
                let u = (aside / road.across).clamp(-1.0, 1.0);
                let v = ((along - road.deep[0]) / road.deep[1]).clamp(0.0, 1.0);
                // Лист свёрнут в трубку и помят: соседи остаются рядом, но складки у каждой части свои.
                let [x, y] = to.map(|v| v * 0.006 / scale);
                let turn =
                    PI * 0.95 * u + (noise(x + 11.0, y + 5.0) - 0.5) * 5.5 + (h0 - 0.5) * 0.22;
                let k = ((turn.sin() + 1.0) * 2.0).floor().min(3.0);
                Bird {
                    to,
                    along,
                    aside,
                    leaves: rank * pace.leave,
                    haste: 1.0 / (pace.fly * mix(0.90, 1.0, h1)),
                    knot: ((k - 1.5) / 1.5).asin(),
                    turn,
                    wide: mix(0.45, 1.35, noise(u * 1.7 + 20.0, v * 1.7)) * mix(0.92, 1.05, h2),
                    off: [h2, h3].map(|h| {
                        let v = h * 2.0 - 1.0;
                        v * v.abs() * 20.0 * scale
                    }),
                    size: scale * mix(1.0, 2.5, h3 * h3),
                    airy: airy(h4, look, goal),
                    goal,
                }
            })
            .collect::<Vec<_>>();
        let mut flight = Self {
            grains: vec![Grain::default(); birds.len()],
            birds,
            cloth,
            road,
            pace,
            layer: [0; 4],
        };
        flight.settle(ground);
        flight
    }

    /// Найти место слоя: в нём помещается весь полёт и тень под окном, а лишнего нет.
    fn settle(&mut self, ground: &Ground) {
        // Каждой пятой точки хватает: соседи летят рядом с ней.
        const EACH: usize = 5;
        const MOMENTS: u8 = 11;
        let pad = 40.0 * ground.scale;
        let shade = 44.0 * ground.scale;
        let (corner, room) = (self.cloth.corner, self.cloth.room);
        let mut low = [0, 1].map(|n| corner[n] - shade);
        let mut high = [0, 1].map(|n| corner[n] + room[n] + shade);
        let row = 1.5 * self.road.sign.gap;
        let ends = [-row, row].map(|x| [self.road.sign.at[0] + x, self.road.sign.at[1]]);
        let seen = self.birds.iter().step_by(EACH).flat_map(|bird| {
            (1..MOMENTS).map(|k| {
                let s = f32::from(k) / f32::from(MOMENTS);
                self.road.air(bird, s, bird.leaves + s / bird.haste).0
            })
        });
        for at in seen.chain(ends) {
            for n in [0, 1] {
                low[n] = low[n].min(at[n] - pad);
                high[n] = high[n].max(at[n] + pad);
            }
        }
        let [x, y, wide, tall] = ground.desk;
        let (from, to) = ([x, y], [x + wide, y + tall]);
        let low = [0, 1].map(|n| (low[n].floor() as i32).max(from[n]));
        let high = [0, 1].map(|n| (high[n].ceil() as i32).min(to[n]));
        self.layer = [
            low[0],
            low[1],
            (high[0] - low[0]).max(1),
            (high[1] - low[1]).max(1),
        ];
        let shift = |at: [f32; 2]| [at[0] - low[0] as f32, at[1] - low[1] as f32];
        self.cloth.corner = shift(self.cloth.corner);
        self.road.sign.at = shift(self.road.sign.at);
        for (n, bird) in self.birds.iter_mut().enumerate() {
            bird.to = self.cloth.place(n);
        }
    }

    /// Место слоя на экранах: угол и размер.
    pub fn layer(&self) -> [i32; 4] {
        self.layer
    }

    /// Лист, на который садятся точки, от угла слоя.
    pub fn cloth(&self) -> Cloth {
        self.cloth
    }

    /// Сколько полёт длится.
    pub fn whole(&self) -> f32 {
        self.pace.whole()
    }

    /// Все точки в секунду `t`: в начале они в знаке, в конце лист сомкнут.
    pub fn at(&mut self, t: f32) -> &[Grain] {
        let (landed, whole) = (self.cloth.step() * LANDED, self.cloth.whole());
        // Знак появляется раньше, чем из него выходит первая точка.
        let born = self.road.sign.r * spread(0.0, 0.05, t);
        for (bird, grain) in self.birds.iter().zip(&mut self.grains) {
            let s = (t - bird.leaves) * bird.haste;
            *grain = if s <= 0.0 {
                Grain {
                    at: self.road.start(bird),
                    r: born,
                    ink: dense(bird.airy),
                }
            } else if s < 1.0 {
                let (at, near) = self.road.air(bird, s, t);
                let small = mix(self.road.sign.r, bird.size * near, spread(0.0, 0.15, s));
                let hue = spread(0.55, 0.92, s);
                let paint = [0, 1, 2].map(|k| mix(bird.airy[k], bird.goal[k], hue));
                Grain {
                    at,
                    r: mix(small, landed, spread(0.6, 1.0, s)),
                    ink: dense(paint),
                }
            } else {
                let since = (s - 1.0) / bird.haste;
                Grain {
                    at: bird.to,
                    r: -mix(landed, whole, spread(0.0, self.pace.close, since)),
                    ink: dense(bird.goal),
                }
            };
        }
        &self.grains
    }
}

fn dense(paint: [f32; 3]) -> [u8; 4] {
    let [r, g, b] = paint.map(|v| v as u8);
    [r, g, b, 255]
}

fn plain(ink: Ink) -> [f32; 3] {
    let [r, g, b, _] = ink.0;
    [r, g, b].map(f32::from)
}

/// Краска в воздухе. Под стаей может быть что угодно, поэтому в ней есть и светлые точки, и тёмные.
fn airy(chance: f32, look: &Palette, goal: [f32; 3]) -> [f32; 3] {
    match chance {
        c if c < 0.52 => plain(look.paper),
        c if c < 0.74 => plain(look.pale),
        c if c < 0.86 => plain(look.ink),
        _ => goal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно посередине, плотный экран, угол экрана и окно, стоящее на самом знаке.
    const CASES: [([u32; 2], [i32; 2], f32, Pace); 4] = [
        ([940, 630], [490, 184], 1.0, Pace::USUAL),
        ([1410, 945], [255, 40], 1.5, Pace::USUAL),
        ([400, 170], [1500, 842], 1.0, Pace::QUIET),
        ([1920, 1040], [0, 0], 1.0, Pace::USUAL),
    ];

    fn flight((size, corner, scale, pace): ([u32; 2], [i32; 2], f32, Pace)) -> (Flight, Sign) {
        let pixels = vec![200; size[0] as usize * size[1] as usize * 4];
        let picture = Picture {
            size,
            pixels: &pixels,
        };
        let sign = Sign {
            at: [960.0, 1018.0],
            gap: 17.0,
            r: 2.6,
        };
        let ground = Ground {
            corner,
            scale,
            sign,
            desk: [0, 0, 1920, 1080],
        };
        (
            Flight::new(picture, &ground, pace, &Palette::default()),
            sign,
        )
    }

    #[test]
    fn at_the_end_the_points_close_the_sheet_without_a_gap() {
        for case in CASES {
            let (mut flight, _) = flight(case);
            let (cloth, end) = (flight.cloth(), flight.whole());
            assert!(cloth.len() <= 16_000, "{case:?}");
            for n in [0, 1] {
                let laid = cloth.cell[n] * cloth.count[n] as f32;
                assert!((laid - case.0[n] as f32).abs() < 0.01, "{case:?}");
            }
            // Круг достаёт до угла своей клетки и ещё на полточки: край сглажен и у него плотный.
            let corner = cloth.cell[0].hypot(cloth.cell[1]) / 2.0 + 0.5;
            for (n, grain) in flight.at(end).iter().enumerate() {
                assert_eq!(grain.at, cloth.place(n), "{case:?}");
                assert!(-grain.r >= corner, "{case:?} {grain:?}");
            }
        }
    }

    #[test]
    fn at_the_start_every_point_is_in_the_sign() {
        for case in CASES {
            let (mut flight, sign) = flight(case);
            let [x, y, ..] = flight.layer().map(|v| v as f32);
            let ways = [-1.5, -0.5, 0.5, 1.5];
            let places = ways.map(|k| [sign.at[0] + k * sign.gap - x, sign.at[1] - y]);
            let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
            let mut used = [false; 4];
            for grain in flight.at(0.0) {
                let own = places.iter().position(|place| far(*place, grain.at) < 0.1);
                used[own.unwrap()] = true;
            }
            assert_eq!(used, [true; 4], "{case:?}");
        }
    }

    #[test]
    fn the_layer_holds_the_whole_flight() {
        for case in CASES {
            let (mut flight, _) = flight(case);
            let [x, y, wide, high] = flight.layer();
            let end = flight.whole();
            // За краем экранов точек всё равно не видно, а больше нигде они не режутся.
            let held = |at: f32, far: i32, from: i32, desk: i32| {
                (at >= 0.0 || from == 0) && (at <= far as f32 || from + far == desk)
            };
            for k in 0..=60 {
                for grain in flight.at(end * k as f32 / 60.0) {
                    let [gx, gy] = grain.at;
                    let ok = held(gx, wide, x, 1920) && held(gy, high, y, 1080);
                    assert!(ok, "{case:?} кадр {k}: {grain:?} не в слое {wide}x{high}");
                }
            }
        }
    }
}
