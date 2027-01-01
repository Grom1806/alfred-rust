//! Объекты сцены в пикселях листа и их очередь: одинаковый цвет берётся сразу для всех, кого можно.

use super::effect::{Effect, oval};
use super::objects::{Form, Object, SHEET};
use crate::brush::Brushes;
use crate::scene::Rgb;

/// Толщина контура, пикселей: тоньше заливка может протечь.
pub(crate) const OUTLINE: u8 = 3;
/// Готовая фигура меньше этого, пикселей, рисуется кистью.
pub(super) const MIN_READY: i32 = 24;
/// Насколько вперёд ищем объекты того же цвета, чтобы не менять краску лишний раз.
const LOOK_AHEAD: usize = 60;

pub(super) type Px = (i32, i32);

/// Закрашиваемые строки формы: `y`, левый и правый край включительно.
pub(super) type Rows = Vec<(i32, i32, i32)>;

/// Объект в пикселях листа.
pub(super) struct Shape {
    pub(super) form: Pixel,
    pub(super) color: Rgb,
    /// Рамка с запасом на толщину.
    area: (i32, i32, i32, i32),
}

pub(super) enum Pixel {
    /// Ломаная контура и строки внутри него. `frame`: рамка, если такую фигуру умеет сама программа.
    Closed {
        edge: Vec<Px>,
        rows: Rows,
        frame: Option<(Px, Px, Effect)>,
    },
    Open(Vec<Px>, u8),
    Ready(Box<str>, Px, Px),
}

/// Строки внутри многоугольника, чёт-нечет.
fn rows_of(poly: &[(f32, f32)], w: i32, h: i32) -> Rows {
    let mut out = Rows::new();
    let top = poly.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let bottom = poly.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    let polys = [poly.to_vec()];
    for y in (top.floor() as i32).max(0)..=(bottom.ceil() as i32).min(h - 1) {
        for (a, b) in crate::plan::spans_at(&polys, y as f32 + 0.01) {
            let (a, b) = ((a.ceil() as i32).max(0), (b.floor() as i32).min(w - 1));
            if a <= b {
                out.push((y, a, b));
            }
        }
    }
    out
}

/// Пересекаются ли рамки.
fn meet(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

/// Размер листа и кисти, которыми он рисуется.
pub(super) struct Scale<'a> {
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) brushes: &'a Brushes,
}

impl Scale<'_> {
    /// Ближайшая кисть к ширине `px`.
    fn brush(&self, px: f32) -> u8 {
        self.brushes
            .sizes
            .iter()
            .map(|s| s.0)
            .min_by(|a, b| {
                (f32::from(*a) - px)
                    .abs()
                    .total_cmp(&(f32::from(*b) - px).abs())
            })
            .unwrap_or(OUTLINE)
    }

    /// Самая тонкая кисть, через контур которой заливка не течёт.
    pub(super) fn outline(&self) -> u8 {
        self.brushes
            .sizes
            .iter()
            .map(|s| s.0)
            .filter(|w| *w >= OUTLINE)
            .min()
            .unwrap_or_else(|| self.brush(f32::from(OUTLINE)))
    }

    /// Объект в пикселях; `None`: на листе от него ничего нет.
    pub(super) fn shape(&self, o: &Object) -> Option<Shape> {
        let (w, h) = (self.w, self.h);
        let (sx, sy) = (w as f32 / SHEET.0, h as f32 / SHEET.1);
        let px = |x: f32, y: f32| ((x * sx).round() as i32, (y * sy).round() as i32);
        let clamp = |p: Px| (p.0.clamp(0, w - 1), p.1.clamp(0, h - 1));
        let closed = |poly: Vec<(f32, f32)>, frame| {
            let rows = rows_of(&poly, w, h);
            if rows.is_empty() {
                return None;
            }
            let mut edge: Vec<Px> = poly
                .iter()
                .map(|p| clamp((p.0.round() as i32, p.1.round() as i32)))
                .collect();
            edge.dedup();
            edge.push(edge[0]);
            Some(Pixel::Closed { edge, rows, frame })
        };
        let (form, pad) = match &o.form {
            Form::Rect(a, b) => {
                let ((x0, y0), (x1, y1)) = (px(a.x, a.y), px(b.x, b.y));
                // Рамка внутрь на половину контура: прямоугольник не толстеет.
                let half = f32::from(self.outline() / 2);
                let (x0, y0) = (x0 as f32 + half, y0 as f32 + half);
                let (x1, y1) = (
                    (x1 as f32 - half - 1.0).max(x0),
                    (y1 as f32 - half - 1.0).max(y0),
                );
                if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
                    let mid = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                    let thin = (x1 - x0).min(y1 - y0) + 2.0 * half + 1.0;
                    let line = if x1 - x0 > y1 - y0 {
                        vec![(x0 as i32, mid.1 as i32), (x1 as i32, mid.1 as i32)]
                    } else {
                        vec![(mid.0 as i32, y0 as i32), (mid.0 as i32, y1 as i32)]
                    };
                    let line = line.into_iter().map(clamp).collect();
                    (Pixel::Open(line, self.brush(thin)), 3)
                } else {
                    (
                        closed(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)], None)?,
                        3,
                    )
                }
            }
            Form::Oval(a, b) => {
                let (a, b) = (px(a.x, a.y), px(b.x, b.y));
                let small = (b.0 - a.0).min(b.1 - a.1);
                if small <= 5 && (b.0 - a.0).max(b.1 - a.1) <= 8 {
                    let mid = clamp(((a.0 + b.0) / 2, (a.1 + b.1) / 2));
                    (Pixel::Open(vec![mid], self.brush(small as f32)), 6)
                } else {
                    let inside = a.0 > 2 && a.1 > 2 && b.0 < w - 3 && b.1 < h - 3;
                    let frame = (inside && small >= MIN_READY).then_some((a, b, Effect::Oval));
                    let ring = oval(a, b)
                        .into_iter()
                        .map(|(x, y)| (x as f32, y as f32))
                        .collect();
                    (closed(ring, frame)?, 3)
                }
            }
            Form::Closed(pts) => (
                closed(pts.iter().map(|p| (p.x * sx, p.y * sy)).collect(), None)?,
                3,
            ),
            Form::Open(pts, width) => {
                let line: Vec<Px> = pts.iter().map(|p| px(p.x, p.y)).collect();
                if line
                    .iter()
                    .all(|p| p.0 < 0 || p.1 < 0 || p.0 >= w || p.1 >= h)
                {
                    return None;
                }
                let size = self.brush(width * (sx + sy) / 2.0);
                let mut line: Vec<Px> = line.into_iter().map(clamp).collect();
                line.dedup();
                (Pixel::Open(line, size), i32::from(size) / 2 + 2)
            }
            Form::Ready(name, a, b) => (
                Pixel::Ready(name.clone(), clamp(px(a.x, a.y)), clamp(px(b.x, b.y))),
                4,
            ),
        };
        let area = bounds(&form, pad);
        Some(Shape {
            form,
            color: o.color,
            area,
        })
    }
}

/// Следующие объекты одного цвета: первый и те, кого можно нарисовать вместе с ним, не нарушив
/// порядка слоёв.
pub(super) fn next_batch(queue: &mut Vec<Shape>) -> Vec<Shape> {
    let color = queue[0].color;
    let mut taken = vec![0];
    let mut skipped: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (i, s) in queue.iter().enumerate().skip(1).take(LOOK_AHEAD) {
        if s.color == color && !skipped.iter().any(|k| meet(*k, s.area)) {
            taken.push(i);
        } else {
            skipped.push(s.area);
        }
    }
    let mut out = Vec::with_capacity(taken.len());
    let mut n = 0;
    queue.retain_mut(|s| {
        let take = taken.contains(&n);
        n += 1;
        if take {
            out.push(Shape {
                form: std::mem::replace(&mut s.form, Pixel::Open(Vec::new(), 1)),
                color: s.color,
                area: s.area,
            });
        }
        !take
    });
    out
}

fn bounds(form: &Pixel, pad: i32) -> (i32, i32, i32, i32) {
    let pts: Vec<Px> = match form {
        Pixel::Closed { edge, .. } => edge.clone(),
        Pixel::Open(line, _) => line.clone(),
        Pixel::Ready(_, a, b) => vec![*a, *b],
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (x, y) in pts {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    (x0 - pad, y0 - pad, x1 + pad, y1 + pad)
}
