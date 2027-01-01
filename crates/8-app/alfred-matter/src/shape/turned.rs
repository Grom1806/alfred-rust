//! Тела из плоского профиля: точёное вокруг оси y и вытянутое по z.

use std::f32::consts::TAU;

use super::Surface;
use super::outline::{Rows, V2, edge_square, polygon_distance};
use crate::dice::Dice;
use crate::math::{V3, lerp};

/// Точёное тело.
pub(super) struct Lathe {
    /// Замкнутый профиль сплошного тела или линия стенки.
    line: Vec<Vec<V2>>,
    /// Пояса: два конца и площадь.
    belts: Vec<(V2, V2, f32)>,
    area: f32,
    wall: Option<f32>,
}

impl Lathe {
    pub(super) fn new(profile: &[V2], wall: Option<f32>) -> Self {
        let mut line = profile.to_vec();
        if wall.is_none() {
            // Сплошное тело закрывается донышком и крышкой до самой оси.
            if let Some(first) = line.first().copied().filter(|p| p[0] > 0.0) {
                line.insert(0, [0.0, first[1]]);
            }
            if let Some(last) = line.last().copied().filter(|p| p[0] > 0.0) {
                line.push([0.0, last[1]]);
            }
        }
        let belts: Vec<_> = line
            .windows(2)
            .map(|ends| {
                let (a, b) = (ends[0], ends[1]);
                let wide = (a[0] - b[0]).hypot(a[1] - b[1]);
                (a, b, TAU / 2.0 * (a[0] + b[0]) * wide)
            })
            .collect();
        Self {
            area: belts.iter().map(|belt| belt.2).sum(),
            belts,
            line: vec![line],
            wall,
        }
    }
}

impl Surface for Lathe {
    fn distance(&self, p: V3) -> f32 {
        let spot = [p[0].hypot(p[2]), p[1]];
        let nearest = |edges: &mut dyn Iterator<Item = &(V2, V2, f32)>| {
            edges
                .map(|(a, b, _)| edge_square(*a, *b, spot))
                .fold(f32::INFINITY, f32::min)
                .sqrt()
        };
        if let Some(wall) = self.wall {
            return nearest(&mut self.belts.iter()) - wall;
        }
        // Ось вращения поверхностью не считается: внутри тела до неё «близко», а края там нет.
        let mut skin = self.belts.iter().filter(|(a, b, _)| a[0] + b[0] > 0.0);
        let far = nearest(&mut skin);
        if polygon_distance(&self.line, spot) < 0.0 {
            -far
        } else {
            far
        }
    }

    fn area(&self) -> f32 {
        self.area
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        let mut left = dice.roll() * self.area;
        let mut belt = 0;
        while belt + 1 < self.belts.len() && left > self.belts[belt].2 {
            left -= self.belts[belt].2;
            belt += 1;
        }
        let Some(&(a, b, _)) = self.belts.get(belt) else {
            return [0.0; 3];
        };
        // Широкий край пояса длиннее узкого, поэтому точек на нём больше.
        let widest = a[0].max(b[0]);
        let mut t = dice.roll();
        for _ in 0..20 {
            if dice.roll() * widest <= lerp(a[0], b[0], t) {
                break;
            }
            t = dice.roll();
        }
        let [r, y] = [0, 1].map(|k| lerp(a[k], b[k], t));
        // У стенки две стороны, а точка нужна одна: наружная. Посередине стенки было бы непонятно,
        // куда она смотрит.
        let [out, up] = self
            .wall
            .map_or([0.0; 2], |wall| outward(a, b).map(|v| v * wall));
        let (sin, cos) = (dice.roll() * TAU).sin_cos();
        [(r + out) * cos, y + up, (r + out) * sin]
    }

    fn cost(&self) -> f32 {
        let belts = self.belts.len() as f32;
        // Сплошному нужно ещё узнать, внутри ли точка.
        self.wall.map_or(3.0 + 0.8 * belts, |_| 1.0 + 0.4 * belts)
    }
}

/// Наружу от пояса: от оси, а у лежащего пояса вверх.
fn outward(a: V2, b: V2) -> V2 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let long = along[0].hypot(along[1]).max(1e-6);
    let side = if along[1].abs() > 1e-4 {
        along[1]
    } else {
        -along[0]
    };
    [along[1], -along[0]].map(|v| v / long * side.signum())
}

/// Плоский контур, вытянутый по z.
pub(super) struct Flat {
    lines: Vec<Vec<V2>>,
    rows: Rows,
    half: f32,
    round: f32,
    edges: Vec<(V2, V2, f32)>,
    rim: f32,
}

impl Flat {
    pub(super) fn new(lines: Vec<Vec<V2>>, thick: f32, round: f32) -> Self {
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut edges = Vec::new();
        for line in &lines {
            for (i, &b) in line.iter().enumerate() {
                let a = line[(i + line.len() - 1) % line.len()];
                edges.push((a, b, (a[0] - b[0]).hypot(a[1] - b[1])));
                (low, high) = (low.min(b[1]), high.max(b[1]));
            }
        }
        Self {
            rim: edges.iter().map(|edge| edge.2).sum(),
            edges,
            rows: Rows::new(&lines, low, high),
            half: thick / 2.0,
            round,
            lines,
        }
    }
}

impl Surface for Flat {
    fn distance(&self, p: V3) -> f32 {
        let across = polygon_distance(&self.lines, [p[0], p[1]]) + self.round;
        let along = p[2].abs() - self.half + self.round;
        let outside = across.max(0.0).hypot(along.max(0.0));
        across.max(along).min(0.0) + outside - self.round
    }

    fn area(&self) -> f32 {
        (self.rows.area() + self.rim * self.half) * 2.0
    }

    fn touch(&self, dice: &mut Dice) -> V3 {
        if dice.roll() * self.area() < self.rows.area() * 2.0
            && let Some([x, y]) = self.rows.touch(&self.lines, dice)
        {
            let side = if dice.roll() < 0.5 { 1.0 } else { -1.0 };
            return [x, y, side * self.half];
        }
        let mut left = dice.roll() * self.rim;
        let mut edge = 0;
        while edge + 1 < self.edges.len() && left > self.edges[edge].2 {
            left -= self.edges[edge].2;
            edge += 1;
        }
        let Some(&(a, b, _)) = self.edges.get(edge) else {
            return [0.0; 3];
        };
        let t = dice.roll();
        [
            lerp(a[0], b[0], t),
            lerp(a[1], b[1], t),
            dice.swing() * self.half,
        ]
    }

    fn cost(&self) -> f32 {
        2.0 + 0.2 * self.edges.len() as f32
    }
}
