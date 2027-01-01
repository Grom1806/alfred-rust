//! Дюны: гряды от дальней к ближней. Гребень это громкость, ближняя гряда закрывает дальнюю, а на
//! тёмном склоне, где запись уже прошла, лежат песчинки.

use std::f32::consts::PI;

use super::{Face, Grain, Path, levels};
use crate::kit::{mix, rest, spread};

/// Поле гряд.
#[derive(Clone, Debug)]
pub(super) struct Dunes {
    room: [f32; 2],
    ridges: usize,
    /// Сколько громкостей на гряде.
    knots: usize,
    levels: Vec<f32>,
    /// Самый высокий гребень и верхний край первой гряды.
    tall: f32,
    top: f32,
}

/// Пустое место под ближней грядой.
const FLOOR: f32 = 10.0;

impl Dunes {
    fn new([wide, high]: [f32; 2], loud: &[u8]) -> Self {
        let ridges = ((high / 46.0).round() as usize).clamp(4, 10);
        let knots = ((wide / 26.0).round() as usize).clamp(10, 34);
        let raw = levels(loud, ridges * knots);
        // Соседние громкости сглажены вдоль гряды: у настоящих дюн нет зубцов.
        let mut smooth = Vec::with_capacity(raw.len());
        for ridge in raw.chunks(knots) {
            for i in 0..ridge.len() {
                let near = |at: Option<usize>, weight: f32| {
                    at.and_then(|at| ridge.get(at))
                        .map(|v| (v * weight, weight))
                };
                let all = [
                    near(i.checked_sub(1), 1.0),
                    near(Some(i), 2.0),
                    near(Some(i + 1), 1.0),
                ];
                let (sum, weight) = all
                    .into_iter()
                    .flatten()
                    .fold((0.0, 0.0), |(s, w), (v, k)| (s + v, w + k));
                smooth.push(sum / weight);
            }
        }
        let tall = (high / ridges as f32 * 1.75).clamp(8.0, high * 0.42);
        Self {
            room: [wide, high],
            ridges,
            knots,
            levels: smooth,
            tall,
            top: tall * 0.9 + 6.0,
        }
    }

    /// Насколько гряда близко: 0 дальняя, 1 ближняя.
    fn near(&self, ridge: usize) -> f32 {
        ridge as f32 / (self.ridges - 1) as f32
    }

    fn base(&self, ridge: usize) -> f32 {
        self.top + (self.room[1] - self.top - FLOOR) * self.near(ridge).powf(1.12)
    }

    fn wide(&self, ridge: usize) -> f32 {
        (self.room[0] - 8.0) * mix(0.74, 1.0, self.near(ridge))
    }

    fn left(&self, ridge: usize) -> f32 {
        (self.room[0] - self.wide(ridge)) / 2.0
    }

    /// Высота гребня над этим местом; за краем гряды её нет.
    fn crest(&self, ridge: usize, x: f32) -> Option<f32> {
        let along = (x - self.left(ridge)) / self.wide(ridge);
        if !(0.0..=1.0).contains(&along) {
            return None;
        }
        let place = along * (self.knots - 1) as f32;
        let i = (place as usize).min(self.knots - 2);
        let level = |at: usize| {
            let at = at.min(self.knots - 1);
            self.levels
                .get(ridge * self.knots + at)
                .copied()
                .unwrap_or(0.0)
        };
        let height = curve(
            [
                level(i.saturating_sub(1)),
                level(i),
                level(i + 1),
                level(i + 2),
            ],
            place - i as f32,
        );
        let edge = (PI * along.clamp(0.0001, 0.9999)).sin().powf(0.42);
        let tall = self.tall * mix(0.6, 1.0, self.near(ridge));
        Some(self.base(ridge) - tall * height.clamp(0.0, 1.1) * edge)
    }

    /// Закрывает ли это место гряда ближе.
    fn hidden(&self, ridge: usize, x: f32, y: f32) -> bool {
        (ridge + 1..self.ridges).any(|near| self.crest(near, x).is_some_and(|top| y > top - 1.2))
    }

    fn time(&self, ridge: usize, x: f32) -> f32 {
        (ridge as f32 + (x - self.left(ridge)) / self.wide(ridge)) / self.ridges as f32
    }

    pub(super) fn at(&self, time: f32) -> [f32; 2] {
        let far = time.clamp(0.0, 0.999_99) * self.ridges as f32;
        let ridge = (far as usize).min(self.ridges - 1);
        let x = self.left(ridge) + (far - ridge as f32) * self.wide(ridge);
        [x, self.crest(ridge, x).unwrap_or_else(|| self.base(ridge))]
    }

    pub(super) fn time_at(&self, [x, y]: [f32; 2]) -> f32 {
        let off = |ridge: usize| {
            let (left, wide) = (self.left(ridge), self.wide(ridge));
            let x = x.clamp(left + 0.1, left + wide - 0.1);
            self.crest(ridge, x).map_or(f32::MAX, |top| (y - top).abs())
        };
        let ridge = (0..self.ridges)
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .unwrap_or(0);
        let along = ((x - self.left(ridge)) / self.wide(ridge)).clamp(0.0, 0.999);
        (ridge as f32 + along) / self.ridges as f32
    }

    /// Точки гребня через равные отрезки пути.
    fn trace(&self, ridge: usize, into: &mut Vec<Grain>) {
        const STEP: f32 = 0.5;
        let size = mix(0.62, 1.0, self.near(ridge));
        let (left, wide) = (self.left(ridge), self.wide(ridge));
        let mut from = [left, self.crest(ridge, left + 0.01).unwrap_or(0.0)];
        let mut gone = 0.0;
        let mut x = left + STEP;
        while x < left + wide {
            let y = self.crest(ridge, x).unwrap_or(from[1]);
            gone += (x - from[0]).hypot(y - from[1]);
            from = [x, y];
            if gone >= 4.7 * size {
                gone = 0.0;
                if !self.hidden(ridge, x, y) {
                    into.push(Grain {
                        at: [x, y],
                        r: 1.85 * size,
                        time: self.time(ridge, x),
                    });
                }
            }
            x += STEP;
        }
    }

    /// Песчинки: гуще на склоне, который отвернулся от света.
    fn scatter(&self, ridge: usize, into: &mut Vec<Grain>) {
        let size = mix(0.62, 1.0, self.near(ridge));
        let (left, wide) = (self.left(ridge), self.wide(ridge));
        let next = if ridge + 1 < self.ridges {
            self.base(ridge + 1) - self.base(ridge)
        } else {
            FLOOR
        };
        let deep = next + self.tall * 0.75;
        let cell = 3.9 * size;
        let mut x = left + 2.0;
        let mut n = ridge * 100_003;
        while x < left + wide - 2.0 {
            let rim = ((x - left) / (wide * 0.05))
                .min((left + wide - x) / (wide * 0.09))
                .min(1.0);
            let top = self.crest(ridge, x).unwrap_or(0.0);
            let beside = |by: f32| self.crest(ridge, x + by).unwrap_or(top);
            let shade = spread(-0.05, 0.75, (beside(4.0) - beside(-4.0)) / 8.0);
            let mut y = top + cell * 0.9;
            while y < (self.room[1] - 2.0).min(top + deep) {
                n += 3;
                let down = (y - top) / deep;
                let chance = (0.16 + 0.95 * shade) * (1.0 - down).powf(1.7) * rim;
                let at = [
                    x + (rest(n + 1) - 0.5) * cell * 0.9,
                    y + (rest(n + 2) - 0.5) * cell * 0.9,
                ];
                y += cell;
                let on = at[0] >= left && at[0] <= left + wide;
                if rest(n) <= chance && on && !self.hidden(ridge, at[0], at[1]) {
                    into.push(Grain {
                        at,
                        r: (0.62 + 0.55 * shade * (1.0 - down)) * size + 0.12,
                        time: self.time(ridge, at[0]),
                    });
                }
            }
            x += cell;
        }
    }
}

/// Гладкая линия через четыре соседние высоты, `t` между второй и третьей.
fn curve([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

pub(super) fn face(room: [f32; 2], loud: &[u8]) -> Face {
    let dunes = Dunes::new([room[0].max(60.0), room[1].max(40.0)], loud);
    let (mut grains, mut sand) = (Vec::new(), Vec::new());
    for ridge in 0..dunes.ridges {
        dunes.trace(ridge, &mut grains);
        dunes.scatter(ridge, &mut sand);
    }
    Face {
        grains,
        sand,
        pitch: 6.0,
        head: 5.4,
        core: 0.0,
        path: Path::Dunes(Box::new(dunes)),
        turned: 0.0,
    }
}
