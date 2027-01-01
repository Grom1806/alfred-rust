//! Рисунок из точек: собирается, когда окно открыли, и расступается под рукой.

use std::f32::consts::TAU;

use super::piece::{Desk, Piece, id};
use crate::kit::{Rect, Ui, ease, mix, rest};

/// Столько точка летит на своё место, и столько последняя отстаёт от первой.
const FLY: f64 = 0.42;
const LAG: f64 = 0.34;

/// Чем нарисована точка.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    Ink,
    Pale,
    Live,
}

/// Рисунок.
pub(super) struct Picture {
    n: usize,
    /// Столбец, строка и краска каждой точки.
    dots: Vec<(f32, f32, Paint)>,
    /// Сколько столбцов и строк.
    size: [f32; 2],
    /// Начал собираться.
    since: Option<f64>,
}

impl Picture {
    /// Крупнее клетка не бывает.
    const CELL: f32 = 26.0;
    /// Выше рисунок не бывает.
    const HIGH: f32 = 380.0;

    pub(super) fn new(n: usize, rows: &[String]) -> Self {
        let mut dots = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            for (x, sign) in row.chars().enumerate() {
                let paint = match sign {
                    '#' => Paint::Ink,
                    'o' => Paint::Pale,
                    'r' => Paint::Live,
                    _ => continue,
                };
                dots.push((x as f32, y as f32, paint));
            }
        }
        // Пустые поля вокруг рисунка ничего не значат, он встаёт посередине сам.
        let edge = |pick: fn(&(f32, f32, Paint)) -> f32| {
            let low = dots.iter().map(pick).fold(f32::MAX, f32::min);
            let high = dots.iter().map(pick).fold(0.0, f32::max);
            (low, high - low + 1.0)
        };
        let ((left, wide), (top, high)) = (edge(|dot| dot.0), edge(|dot| dot.1));
        for dot in &mut dots {
            dot.0 -= left;
            dot.1 -= top;
        }
        Self {
            n,
            dots,
            size: [wide, high],
            since: None,
        }
    }

    fn cell(&self, wide: f32) -> f32 {
        let [across, down] = self.size;
        (wide / across).min(Self::HIGH / down).min(Self::CELL)
    }
}

impl Piece for Picture {
    fn high(&mut self, _ui: &mut Ui<'_>, wide: f32) -> f32 {
        self.cell(wide) * self.size[1]
    }

    fn least(&self) -> f32 {
        110.0
    }

    fn likes(&self) -> f32 {
        (self.size[0] * Self::CELL).clamp(280.0, 460.0)
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, _desk: &mut Desk) {
        let cell = self.cell(place.w);
        let [across, down] = self.size;
        let left = place.x + (place.w - cell * across) / 2.0;
        let middle = [across / 2.0, down / 2.0];
        let far = middle[0].hypot(middle[1]).max(1.0);
        let since = ui.now() - *self.since.get_or_insert(ui.now());
        let still = !ui.may_move();
        if since < FLY + LAG && !still {
            ui.stay_awake();
        }
        let touch = ui.touch(id("picture", self.n, 0), place);
        let reach = (cell * 3.4).max(34.0);
        let (ink, pale, live) = (ui.look.ink, ui.look.pale, ui.look.live);
        for (n, (column, row, paint)) in self.dots.iter().enumerate() {
            let off = [column + 0.5 - middle[0], row + 0.5 - middle[1]];
            // Собирается от середины к краям, и каждая точка прилетает со своей стороны.
            let lag = LAG * f64::from(off[0].hypot(off[1]) / far);
            let t = if still {
                1.0
            } else {
                ease(((since - lag) / FLY) as f32)
            };
            let from = rest(n) * TAU;
            let away = (1.0 - t) * cell * (1.5 + 3.0 * rest(n + 977));
            let mut x = left + (column + 0.5) * cell + from.cos() * away;
            let mut y = place.y + (row + 0.5) * cell + from.sin() * away;
            if touch.warm > 0.0 && !still {
                let (dx, dy) = (x - touch.at[0], y - touch.at[1]);
                let near = dx.hypot(dy) + 0.1;
                if near < reach {
                    let push = (1.0 - near / reach).powi(2) * reach * 0.42 * touch.warm;
                    x += dx / near * push;
                    y += dy / near * push;
                }
            }
            let (size, paint) = match paint {
                Paint::Ink => (0.42, ink),
                Paint::Pale => (0.34, pale),
                Paint::Live => (0.45, live),
            };
            ui.dot([x, y], cell * mix(0.1, size, t), paint);
        }
    }
}
