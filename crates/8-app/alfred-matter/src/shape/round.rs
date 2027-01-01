//! Круглые тела и брусок. Формулы расстояний общеизвестные, выведены для этих же тел заново.

use std::f32::consts::TAU;

use super::Surface;
use crate::dice::Dice;
use crate::math::{V3, add, cross, dot, len, lerp, scale, sub, unit};

/// Эллипсоид с тремя радиусами.
pub(super) struct Ball(pub(super) V3);

impl Surface for Ball {
    fn distance(&self, p: V3) -> f32 {
        let near = len(std::array::from_fn(|i| p[i] / self.0[i]));
        let slope = len(std::array::from_fn(|i| p[i] / (self.0[i] * self.0[i])));
        if slope < 1e-9 {
            return -self.0.into_iter().fold(f32::INFINITY, f32::min);
        }
        near * (near - 1.0) / slope
    }

    fn area(&self) -> f32 {
        let [a, b, c] = self.0;
        let mean = ((a * b).powf(1.6) + (a * c).powf(1.6) + (b * c).powf(1.6)) / 3.0;
        2.0 * TAU * mean.powf(1.0 / 1.6)
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        let least = self.0.into_iter().fold(f32::INFINITY, f32::min);
        loop {
            let z = dice.swing();
            let (sin, cos) = (dice.roll() * TAU).sin_cos();
            let flat = (1.0 - z * z).sqrt();
            let way = [flat * cos, flat * sin, z];
            // Растянутый шар густеет на вытянутых концах, лишнее отбрасывается.
            let stretch = len(std::array::from_fn(|i| way[i] / self.0[i]));
            if dice.roll() / least <= stretch {
                return std::array::from_fn(|i| way[i] * self.0[i]);
            }
        }
    }
}

/// Брусок со скруглёнными рёбрами.
pub(super) struct Block {
    half: V3,
    round: f32,
}

impl Block {
    pub(super) fn new(size: V3, round: f32) -> Self {
        let half = scale(size, 0.5);
        let most = half.into_iter().fold(f32::INFINITY, f32::min);
        Self {
            half,
            round: round.min(most),
        }
    }

    fn faces(&self) -> [f32; 3] {
        let [a, b, c] = self.half;
        [b * c, a * c, a * b]
    }
}

impl Surface for Block {
    fn distance(&self, p: V3) -> f32 {
        let q: V3 = std::array::from_fn(|i| p[i].abs() - self.half[i] + self.round);
        let inside = q[0].max(q[1]).max(q[2]).min(0.0);
        len(q.map(|v| v.max(0.0))) + inside - self.round
    }

    fn area(&self) -> f32 {
        self.faces().into_iter().sum::<f32>() * 8.0
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        let faces = self.faces();
        let mut left = dice.roll() * faces.into_iter().sum::<f32>();
        let mut axis = 0;
        while axis < 2 && left > faces[axis] {
            left -= faces[axis];
            axis += 1;
        }
        let side = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
        let flat: V3 = std::array::from_fn(|i| {
            let along = if i == axis { side } else { dice.swing() };
            along * self.half[i]
        });
        // Плоская грань со скруглёнными рёбрами: точку у ребра сводим на скругление.
        let core: V3 = std::array::from_fn(|i| {
            let most = self.half[i] - self.round;
            flat[i].clamp(-most, most)
        });
        let out = sub(flat, core);
        if self.round <= 0.0 || len(out) < 1e-6 {
            return flat;
        }
        add(core, scale(unit(out), self.round))
    }
}

/// Стержень с разной толщиной концов и круглыми шапками.
pub(super) struct Rod {
    from: V3,
    along: V3,
    side: [V3; 2],
    radii: [f32; 2],
    long: f32,
}

impl Rod {
    pub(super) fn new(ends: [V3; 2], radii: [f32; 2]) -> Self {
        let mut along = sub(ends[1], ends[0]);
        if len(along) < 1e-3 {
            along = [0.0, 1e-3, 0.0];
        }
        let way = unit(along);
        let other = if way[0].abs() < 0.8 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let across = unit(sub(other, scale(way, dot(other, way))));
        Self {
            from: ends[0],
            side: [across, cross(way, across)],
            radii,
            long: len(along),
            along,
        }
    }

    fn parts(&self) -> [f32; 3] {
        let [a, b] = self.radii;
        [TAU * 0.5 * (a + b) * self.long, TAU * a * a, TAU * b * b]
    }
}

impl Surface for Rod {
    fn distance(&self, p: V3) -> f32 {
        let [a, b] = self.radii;
        let out = sub(p, self.from);
        // Один конец целиком внутри другого: остаётся один шар.
        if (a - b).abs() >= self.long {
            let end = if a > b { [0.0; 3] } else { self.along };
            return len(sub(out, end)) - a.max(b);
        }
        let whole = self.long * self.long;
        let thin = a - b;
        let slant = whole - thin * thin;
        let y = dot(out, self.along);
        let z = y - whole;
        let off = sub(scale(out, whole), scale(self.along, y));
        let (x2, y2, z2) = (dot(off, off), y * y * whole, z * z * whole);
        let k = thin.signum() * thin * thin * x2;
        if z.signum() * slant * z2 > k {
            return (x2 + z2).sqrt() / whole - b;
        }
        if y.signum() * slant * y2 < k {
            return (x2 + y2).sqrt() / whole - a;
        }
        ((x2 * slant / whole).sqrt() + y * thin) / whole - a
    }

    fn area(&self) -> f32 {
        self.parts().into_iter().sum()
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        let [wall, low, high] = self.parts();
        let pick = dice.roll() * (wall + low + high);
        if pick < wall {
            self.wall(dice)
        } else {
            self.cap(usize::from(pick >= wall + low), dice)
        }
    }
}

impl Rod {
    fn around(&self, dice: &mut Dice) -> V3 {
        let (sin, cos) = (dice.roll() * TAU).sin_cos();
        add(scale(self.side[0], cos), scale(self.side[1], sin))
    }

    fn wall(&self, dice: &mut Dice) -> V3 {
        let t = dice.roll();
        let r = lerp(self.radii[0], self.radii[1], t);
        let out = scale(self.around(dice), r);
        add(add(self.from, scale(self.along, t)), out)
    }

    /// Круглая шапка у начала (`0`) или у конца (`1`).
    fn cap(&self, end: usize, dice: &mut Dice) -> V3 {
        let r = self.radii[end];
        let up = dice.roll();
        let flat = scale(self.around(dice), (1.0 - up * up).sqrt() * r);
        let (at, way) = if end == 0 { (0.0, -1.0) } else { (1.0, 1.0) };
        let tip = add(scale(self.along, at), scale(unit(self.along), up * r * way));
        add(self.from, add(flat, tip))
    }
}

/// Сколько звеньев трубки меряется разом. Числа, лежащие рядом, процессор считает по нескольку за
/// одно действие, а трубок в фигуре бывает сотня, как бородок у пера.
const TOGETHER: usize = 8;

type Row = [f32; TOGETHER];

/// Пачка звеньев, разложенная рядами: сначала все x, потом все y, потом все z.
struct Links {
    from: [Row; 3],
    along: [Row; 3],
    /// Единица на квадрат длины.
    short: Row,
    /// Толщина в начале звена и сколько прибавляется к его концу.
    thick: [Row; 2],
    /// Шар, в котором лежит вся пачка.
    middle: V3,
    reach: f32,
}

impl Links {
    /// Неполная пачка дополняется последним звеном: ближе от этого трубка не станет.
    fn new(rods: &[Rod]) -> Self {
        let row = |of: &dyn Fn(&Rod) -> f32| -> Row {
            std::array::from_fn(|i| of(&rods[i.min(rods.len() - 1)]))
        };
        let ends = |rod: &Rod| [rod.from, add(rod.from, rod.along)];
        let middle = super::middle_of(&rods.iter().flat_map(ends).collect::<Vec<_>>());
        let reach = rods.iter().flat_map(|rod| {
            let thick = rod.radii[0].max(rod.radii[1]);
            ends(rod).map(|end| len(sub(end, middle)) + thick)
        });
        Self {
            middle,
            reach: reach.fold(0.0, f32::max),
            from: std::array::from_fn(|k| row(&|rod| rod.from[k])),
            along: std::array::from_fn(|k| row(&|rod| rod.along[k])),
            short: row(&|rod| 1.0 / (rod.long * rod.long)),
            thick: [
                row(&|rod| rod.radii[0]),
                row(&|rod| rod.radii[1] - rod.radii[0]),
            ],
        }
    }

    /// До шара вокруг пачки: ни одно звено ближе не бывает.
    fn at_least(&self, p: V3) -> f32 {
        len(sub(p, self.middle)) - self.reach
    }

    fn distance(&self, p: V3) -> f32 {
        let mut nearest = [f32::MAX; TOGETHER];
        for (i, nearest) in nearest.iter_mut().enumerate() {
            let out = [0, 1, 2].map(|k| p[k] - self.from[k][i]);
            let along = [0, 1, 2].map(|k| self.along[k][i]);
            let t = (dot(out, along) * self.short[i]).clamp(0.0, 1.0);
            let r = self.thick[0][i] + self.thick[1][i] * t;
            *nearest = len(sub(out, scale(along, t))) - r;
        }
        nearest.into_iter().fold(f32::MAX, f32::min)
    }
}

/// Гладкая трубка: много коротких стержней подряд.
pub(super) struct Tube {
    rods: Vec<Rod>,
    links: Vec<Links>,
    area: f32,
}

impl Tube {
    pub(super) fn new(path: &[V3], radii: &[f32]) -> Self {
        let last = path.len().saturating_sub(1).max(1);
        let thick = |at: usize| {
            let spot = at as f32 / last as f32 * (radii.len() - 1) as f32;
            let low = (spot as usize).min(radii.len() - 1);
            let high = (low + 1).min(radii.len() - 1);
            lerp(radii[low], radii[high], spot - low as f32)
        };
        let rods: Vec<Rod> = path
            .windows(2)
            .enumerate()
            .map(|(i, ends)| Rod::new([ends[0], ends[1]], [thick(i), thick(i + 1)]))
            .collect();
        let walls: f32 = rods.iter().map(|rod| rod.parts()[0]).sum();
        // Шапки есть только у концов трубки: между звеньями они спрятаны внутри.
        let caps = rods.first().map_or(0.0, |rod| rod.parts()[1])
            + rods.last().map_or(0.0, |rod| rod.parts()[2]);
        Self {
            area: walls + caps,
            links: rods.chunks(TOGETHER).map(Links::new).collect(),
            rods,
        }
    }
}

impl Surface for Tube {
    fn distance(&self, p: V3) -> f32 {
        // Начать с пачки, которая может оказаться ближе всех: остальные после неё почти всегда уже
        // не нужны, и длинная кривая меряется так же быстро, как короткая.
        let bounds = self.links.iter().map(|link| link.at_least(p));
        let first = bounds.enumerate().min_by(|a, b| a.1.total_cmp(&b.1));
        let first = first.map_or(0, |(number, _)| number);
        let mut nearest = self
            .links
            .get(first)
            .map_or(f32::MAX, |link| link.distance(p));
        for (number, link) in self.links.iter().enumerate() {
            if number != first && link.at_least(p) < nearest {
                nearest = nearest.min(link.distance(p));
            }
        }
        nearest
    }

    fn area(&self) -> f32 {
        self.area
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        let mut left = dice.roll() * self.area;
        for rod in &self.rods {
            let [wall, ..] = rod.parts();
            if left <= wall {
                return rod.wall(dice);
            }
            left -= wall;
        }
        let (Some(first), Some(last)) = (self.rods.first(), self.rods.last()) else {
            return [0.0; 3];
        };
        if left <= first.parts()[1] {
            first.cap(0, dice)
        } else {
            last.cap(1, dice)
        }
    }

    fn cost(&self) -> f32 {
        2.0 + 0.8 * self.links.len() as f32
    }
}

/// Кольцо или его дуга; середина дуги смотрит вверх.
pub(super) struct Ring {
    radius: f32,
    thick: f32,
    half: f32,
}

impl Ring {
    pub(super) fn new(radius: f32, thick: f32, arc: f32) -> Self {
        Self {
            radius,
            thick: thick.min(radius),
            half: arc.to_radians() / 2.0,
        }
    }
}

impl Surface for Ring {
    fn distance(&self, p: V3) -> f32 {
        let whole = self.half >= TAU / 2.0 - 1e-3;
        // Дуга одинакова слева и справа, поэтому считается одна половина.
        if whole || p[0].abs().atan2(p[1]) <= self.half {
            let off = p[0].hypot(p[1]) - self.radius;
            return off.hypot(p[2]) - self.thick;
        }
        let (sin, cos) = self.half.sin_cos();
        let end = [
            p[0].abs() - sin * self.radius,
            p[1] - cos * self.radius,
            p[2],
        ];
        len(end) - self.thick
    }

    fn area(&self) -> f32 {
        2.0 * self.half * self.radius * TAU * self.thick
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        loop {
            let (sin, cos) = (dice.roll() * TAU).sin_cos();
            let out = self.radius + self.thick * cos;
            if dice.roll() * (self.radius + self.thick) <= out {
                let (x, y) = (dice.swing() * self.half).sin_cos();
                return [out * x, out * y, self.thick * sin];
            }
        }
    }
}
