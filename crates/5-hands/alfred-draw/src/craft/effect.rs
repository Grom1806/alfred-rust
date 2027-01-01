//! Что сделал инструмент: по листу до и после одного движения.
//!
//! Движение ломаное: из левого верхнего угла рамки вниз, потом в правый нижний. Кисть повторяет
//! излом, линия идёт напрямик, прямоугольник и овал видят только начало и конец. Поэтому одного
//! движения хватает, чтобы различить их, не зная подписей.

use serde::{Deserialize, Serialize};

use crate::canvas::Bitmap;
use crate::scene::Rgb;

/// Действие инструмента.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// Ведёт след за мышью: кисть, карандаш.
    Free,
    /// Прямая от начала до конца.
    Line,
    /// Контур прямоугольника в рамке.
    Rect,
    /// Контур овала в рамке.
    Oval,
    /// Другая замкнутая фигура в рамке.
    Ready,
    /// Заливает область одного цвета.
    Fill,
    /// След есть, но пользы от него не видно.
    Other,
    /// На листе ничего не изменилось.
    Nothing,
    /// Открыл окно, сдвинул лист или не отменился: больше не трогать.
    Harmful,
}

/// Точка снимка.
pub type Dot = (i32, i32);

/// След принадлежит кривой, если он не дальше этого, пикселей.
const NEAR: i32 = 5;
/// Какая доля кривой должна быть покрыта и какая доля следа лежать на ней.
const COVERED: f32 = 0.9;
const PURE: f32 = 0.85;
/// Закрашено больше этой доли листа: это заливка.
const FLOOD: f32 = 0.5;
/// Меньше этого пикселей — не след, а мигание курсора.
const MIN_INK: usize = 24;

/// Изменившиеся точки.
fn ink(before: &Bitmap, after: &Bitmap) -> Vec<Dot> {
    if before.w != after.w || before.h != after.h {
        return Vec::new();
    }
    let w = before.w;
    before
        .px
        .iter()
        .zip(&after.px)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| ((i % w) as i32, (i / w) as i32))
        .collect()
}

/// Точки ломаной через пиксель-другой.
fn along(path: &[Dot]) -> Vec<Dot> {
    let mut out = Vec::new();
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
        out.extend(
            (0..=n)
                .step_by(2)
                .map(|i| (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n)),
        );
    }
    out
}

/// Контур овала в рамке.
#[must_use]
pub fn oval(a: Dot, b: Dot) -> Vec<Dot> {
    let (cx, cy) = ((a.0 + b.0) as f32 / 2.0, (a.1 + b.1) as f32 / 2.0);
    let (rx, ry) = ((b.0 - a.0) as f32 / 2.0, (b.1 - a.1) as f32 / 2.0);
    (0..=72)
        .map(|i| {
            let t = i as f32 * std::f32::consts::TAU / 72.0;
            (
                (cx + rx * t.cos()).round() as i32,
                (cy + ry * t.sin()).round() as i32,
            )
        })
        .collect()
}

/// Совпадает ли след с кривой: она покрыта им, а лишнего мало.
fn matches(ink: &[Dot], curve: &[Dot]) -> bool {
    let curve = along(curve);
    if curve.is_empty() || ink.is_empty() {
        return false;
    }
    let near = |p: &Dot, set: &[Dot]| {
        set.iter()
            .any(|q| (p.0 - q.0).abs() <= NEAR && (p.1 - q.1).abs() <= NEAR)
    };
    let covered = curve.iter().filter(|p| near(p, ink)).count() as f32 / curve.len() as f32;
    if covered < COVERED {
        return false;
    }
    ink.iter().filter(|p| near(p, &curve)).count() as f32 / ink.len() as f32 >= PURE
}

/// Замыкает ли след область: из середины рамки не выйти наружу, не перейдя след.
fn encloses(before: &Bitmap, after: &Bitmap, a: Dot, b: Dot) -> bool {
    let (x0, y0, x1, y1) = (a.0 - 6, a.1 - 6, b.0 + 6, b.1 + 6);
    if x0 < 0 || y0 < 0 || x1 >= after.w as i32 || y1 >= after.h as i32 {
        return false;
    }
    let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let changed = |x: i32, y: i32| {
        let (x, y) = (x as usize, y as usize);
        before.at(x, y) != after.at(x, y)
    };
    let start = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
    if changed(start.0, start.1) {
        return false;
    }
    let mut seen = vec![false; w * h];
    let mut todo = vec![start];
    while let Some((x, y)) = todo.pop() {
        if x == x0 || y == y0 || x == x1 || y == y1 {
            return false;
        }
        let i = (y - y0) as usize * w + (x - x0) as usize;
        if seen[i] || changed(x, y) {
            continue;
        }
        seen[i] = true;
        todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    seen.iter().filter(|s| **s).count() > 100
}

/// Одного ли цвета след: у сглаженного края есть промежуточные цвета, и заливка оставит кайму.
#[must_use]
pub fn is_clean(before: &Bitmap, after: &Bitmap, color: Rgb) -> bool {
    before
        .px
        .iter()
        .zip(&after.px)
        .all(|(a, b)| a == b || *b == color)
}

/// Решить, что сделало движение `path` (ломаная, углы рамки — её первая и последняя точки).
#[must_use]
pub fn judge(before: &Bitmap, after: &Bitmap, path: &[Dot]) -> Effect {
    let (Some(&a), Some(&b)) = (path.first(), path.last()) else {
        return Effect::Nothing;
    };
    let ink = ink(before, after);
    if ink.len() < MIN_INK {
        return Effect::Nothing;
    }
    if ink.len() as f32 > before.px.len() as f32 * FLOOD {
        return Effect::Fill;
    }
    let frame = [a, (b.0, a.1), b, (a.0, b.1), a];
    if matches(&ink, path) {
        Effect::Free
    } else if matches(&ink, &[a, b]) {
        Effect::Line
    } else if matches(&ink, &frame) {
        Effect::Rect
    } else if matches(&ink, &oval(a, b)) {
        Effect::Oval
    } else if encloses(before, after, a, b) {
        Effect::Ready
    } else {
        Effect::Other
    }
}
