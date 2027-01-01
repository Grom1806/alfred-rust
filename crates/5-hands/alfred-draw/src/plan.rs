//! План мазков: сцена, вписанная в прямоугольник холста на экране. Заливка рисуется самой кистью
//! (строки кисти змейкой внутри контура), а не инструментом «Заливка»: заливка пустого холста
//! залила бы всё, а у контура с зазором «утекла» бы. Порядок фигур сохраняется.

use crate::scene::{Rgb, Scene, Shape};

/// Предел точек плана мазков.
pub const MAX_PLAN_POINTS: usize = 80_000;
/// Толщины кисти Paint (пикселей), из которых выбирается ближайшая.
pub const SIZES: [u8; 4] = [1, 3, 5, 8];

/// Точка экрана в пикселях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenPt {
    /// По горизонтали.
    pub x: i32,
    /// По вертикали.
    pub y: i32,
}

/// Прямоугольник холста на экране: `left..right`, `top..bottom` (правый и нижний края не входят).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasRect {
    /// Левый край.
    pub left: i32,
    /// Верхний край.
    pub top: i32,
    /// Правый край.
    pub right: i32,
    /// Нижний край.
    pub bottom: i32,
}

impl CanvasRect {
    /// Ширина.
    #[must_use]
    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    /// Высота.
    #[must_use]
    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// Достаточно ли велик, чтобы на нём рисовать.
    #[must_use]
    pub const fn usable(&self) -> bool {
        self.width() >= 64 && self.height() >= 64
    }

    /// Лежит ли точка внутри (с запасом в пиксель от края).
    #[must_use]
    pub const fn contains(&self, p: ScreenPt) -> bool {
        p.x > self.left && p.x < self.right - 1 && p.y > self.top && p.y < self.bottom - 1
    }

    /// Ближайшая точка внутри прямоугольника.
    #[must_use]
    pub fn clamp(&self, p: ScreenPt) -> ScreenPt {
        ScreenPt {
            x: p.x
                .clamp(self.left + 1, (self.right - 2).max(self.left + 1)),
            y: p.y.clamp(self.top + 1, (self.bottom - 2).max(self.top + 1)),
        }
    }
}

/// Один мазок: кнопка зажата на первой точке и отпускается на последней.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stroke {
    /// Точки на экране, все внутри холста.
    pub pts: Vec<ScreenPt>,
    /// Цвет.
    pub color: Rgb,
    /// Толщина кисти из [`SIZES`].
    pub size: u8,
}

/// План мазков.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Мазки по порядку.
    pub strokes: Vec<Stroke>,
}

impl Plan {
    /// Сколько всего точек.
    #[must_use]
    pub fn points(&self) -> usize {
        self.strokes.iter().map(|s| s.pts.len()).sum()
    }
}

/// Ближайшая толщина кисти к `px` пикселям.
#[must_use]
pub fn size_for(px: f32) -> u8 {
    SIZES
        .into_iter()
        .min_by(|a, b| {
            (f32::from(*a) - px)
                .abs()
                .total_cmp(&(f32::from(*b) - px).abs())
        })
        .unwrap_or(1)
}

/// Масштаб вписывания сцены в холст (поле 4%).
#[must_use]
pub fn fit_scale(scene: &Scene, rect: CanvasRect) -> f32 {
    let (rw, rh) = (rect.width() as f32, rect.height() as f32);
    let margin = rw.min(rh) * 0.04;
    ((rw - 2.0 * margin) / scene.w).min((rh - 2.0 * margin) / scene.h)
}

/// Вписать сцену в холст и разложить на мазки одной толщины `size` (она же шаг строк заливки,
/// поэтому заливка без щелей).
#[must_use]
pub fn build_plan(scene: &Scene, rect: CanvasRect, size: u8) -> Plan {
    let mut plan = Plan::default();
    if !rect.usable() || scene.w <= 0.0 || scene.h <= 0.0 {
        return plan;
    }
    let (rw, rh) = (rect.width() as f32, rect.height() as f32);
    let scale = fit_scale(scene, rect);
    let ox = rect.left as f32 + (rw - scene.w * scale) / 2.0;
    let oy = rect.top as f32 + (rh - scene.h * scale) / 2.0;
    let map = |p: crate::scene::Pt| (ox + p.x * scale, oy + p.y * scale);
    let mut total = 0;
    for shape in &scene.shapes {
        if total >= MAX_PLAN_POINTS {
            break;
        }
        let before = plan.strokes.len();
        shape_strokes(shape, &map, rect, size, &mut plan.strokes);
        total += plan.strokes[before..]
            .iter()
            .map(|s| s.pts.len())
            .sum::<usize>();
    }
    plan
}

fn to_screen(rect: CanvasRect, x: f32, y: f32) -> ScreenPt {
    rect.clamp(ScreenPt {
        x: x.round() as i32,
        y: y.round() as i32,
    })
}

fn shape_strokes(
    shape: &Shape,
    map: &dyn Fn(crate::scene::Pt) -> (f32, f32),
    rect: CanvasRect,
    size: u8,
    out: &mut Vec<Stroke>,
) {
    if let Some(color) = shape.fill {
        let polys: Vec<Vec<(f32, f32)>> = shape
            .subs
            .iter()
            .filter(|s| s.pts.len() >= 3)
            .map(|s| s.pts.iter().map(|p| map(*p)).collect())
            .collect();
        hatch(&polys, color, size, rect, out);
    }
    if let Some(color) = shape.stroke {
        for sub in &shape.subs {
            let mut pts: Vec<ScreenPt> = Vec::with_capacity(sub.pts.len() + 1);
            for p in sub.pts.iter().chain(sub.closed.then(|| &sub.pts[0])) {
                let (x, y) = map(*p);
                let sp = to_screen(rect, x, y);
                if pts.last() != Some(&sp) {
                    pts.push(sp);
                }
            }
            match pts.len() {
                0 => {}
                // Точка: короткий мазок на месте.
                1 => out.push(Stroke {
                    pts: vec![pts[0], pts[0]],
                    color,
                    size,
                }),
                _ => out.push(Stroke { pts, color, size }),
            }
        }
    }
}

/// Выпустить накопленную змейку мазком (одна точка — не мазок).
fn flush(snake: &mut Vec<ScreenPt>, out: &mut Vec<Stroke>, color: Rgb, size: u8) {
    if snake.len() >= 2 {
        out.push(Stroke {
            pts: std::mem::take(snake),
            color,
            size,
        });
    } else {
        snake.clear();
    }
}

/// Заливка строками кисти по правилу чёт-нечет. Подряд идущие строки с одним промежутком
/// соединяются в один мазок змейкой по краям контура.
fn hatch(polys: &[Vec<(f32, f32)>], color: Rgb, size: u8, rect: CanvasRect, out: &mut Vec<Stroke>) {
    let step = f32::from(size.max(1));
    let half = step / 2.0;
    let (mut ymin, mut ymax) = (f32::MAX, f32::MIN);
    for &(_, y) in polys.iter().flatten() {
        ymin = ymin.min(y);
        ymax = ymax.max(y);
    }
    if ymin > ymax {
        return;
    }
    let first = (ymin + half).ceil();
    let last = (ymax - half).floor();
    let rows: Vec<f32> = if last < first {
        vec![((ymin + ymax) / 2.0).round()]
    } else {
        let n = ((last - first) / step).floor() as usize;
        (0..=n).map(|k| first + k as f32 * step).collect()
    };
    let mut snake: Vec<ScreenPt> = Vec::new();
    let mut left_to_right = true;
    for y in rows {
        let spans = spans_at(polys, y);
        if spans.len() == 1 {
            let (a, b) = spans[0];
            let (xa, xb) = if b - a > step {
                (a + half, b - half)
            } else {
                ((a + b) / 2.0, (a + b) / 2.0)
            };
            let (p, q) = (
                to_screen(rect, xa.ceil(), y),
                to_screen(rect, xb.floor().max(xa.ceil()), y),
            );
            if left_to_right {
                snake.extend([p, q]);
            } else {
                snake.extend([q, p]);
            }
            left_to_right = !left_to_right;
        } else {
            flush(&mut snake, out, color, size);
            left_to_right = true;
            for (a, b) in spans {
                let (xa, xb) = if b - a > step {
                    (a + half, b - half)
                } else {
                    ((a + b) / 2.0, (a + b) / 2.0)
                };
                let (p, q) = (
                    to_screen(rect, xa.ceil(), y),
                    to_screen(rect, xb.floor().max(xa.ceil()), y),
                );
                out.push(Stroke {
                    pts: vec![p, q],
                    color,
                    size,
                });
            }
        }
    }
    flush(&mut snake, out, color, size);
}

/// Промежутки внутри контуров на горизонтали `y` (чёт-нечет), по возрастанию `x`.
pub(crate) fn spans_at(polys: &[Vec<(f32, f32)>], y: f32) -> Vec<(f32, f32)> {
    let mut xs: Vec<f32> = Vec::new();
    for poly in polys {
        let n = poly.len();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a.1 <= y && y < b.1) || (b.1 <= y && y < a.1) {
                xs.push(a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1));
            }
        }
    }
    xs.sort_by(f32::total_cmp);
    xs.as_chunks::<2>()
        .0
        .iter()
        .map(|[a, b]| (*a, *b))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Pt, SubPath};

    fn square(fill: bool) -> Scene {
        let sub = SubPath {
            pts: vec![
                Pt::new(0.0, 0.0),
                Pt::new(10.0, 0.0),
                Pt::new(10.0, 10.0),
                Pt::new(0.0, 10.0),
            ],
            closed: true,
        };
        Scene {
            w: 10.0,
            h: 10.0,
            shapes: vec![Shape {
                subs: vec![sub],
                fill: fill.then_some(Rgb(9, 9, 9)),
                stroke: Some(Rgb(1, 1, 1)),
                stroke_w: 1.0,
            }],
        }
    }

    #[test]
    fn plan_stays_inside_the_canvas_and_fills_with_a_snake() {
        let rect = CanvasRect {
            left: 50,
            top: 80,
            right: 450,
            bottom: 380,
        };
        let plan = build_plan(&square(true), rect, 3);
        assert!(plan.points() > 50);
        assert!(
            plan.strokes
                .iter()
                .flat_map(|s| &s.pts)
                .all(|p| rect.contains(*p))
        );
        // Выпуклая фигура: заливка одним мазком, затем контур.
        assert_eq!(plan.strokes.len(), 2);
        assert_eq!(plan.strokes[0].color, Rgb(9, 9, 9));
        assert_eq!(plan.strokes[1].pts.len(), 5);
    }
}
