//! Плоские контуры и гладкие кривые: сплайн, расстояние до многоугольника, точка внутри него.

use crate::dice::Dice;
use crate::math::V3;

/// Точка контура.
pub(super) type V2 = [f32; 2];

/// Гладкая кривая через точки, по `steps` отрезков между соседними.
pub fn spline(through: &[V3], steps: usize, closed: bool) -> Vec<V3> {
    let count = through.len();
    if count < 2 {
        return through.to_vec();
    }
    // Соседи слева и справа от отрезка; у открытой кривой крайняя точка повторяется.
    let near = |at: usize, by: usize| {
        if closed {
            through[(at + by + count - 1) % count]
        } else {
            through[(at + by).saturating_sub(1).min(count - 1)]
        }
    };
    let spans = if closed { count } else { count - 1 };
    let mut out = Vec::with_capacity(spans * steps + 1);
    for span in 0..spans {
        let [a, b, c, d] = std::array::from_fn(|by| near(span, by));
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            out.push(std::array::from_fn(|k| {
                0.5 * (2.0 * b[k]
                    + (c[k] - a[k]) * t
                    + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * t * t
                    + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * t * t * t)
            }));
        }
    }
    out.push(if closed {
        through[0]
    } else {
        through[count - 1]
    });
    out
}

/// Внутренность контуров, нарезанная рядами по высоте: случайная точка попадает внутрь сразу. Если
/// бросать точки наугад в прямоугольник вокруг, на тонком или перекрученном контуре почти все они
/// уходят мимо, и лепка одной фигуры тянется минутами.
pub(super) struct Rows {
    low: f32,
    step: f32,
    /// Сколько площади в этом ряду и во всех под ним.
    sums: Vec<f32>,
}

impl Rows {
    const COUNT: usize = 192;

    pub(super) fn new(lines: &[Vec<V2>], low: f32, high: f32) -> Self {
        let step = (high - low).max(0.0) / Self::COUNT as f32;
        let mut sum = 0.0;
        let sums = (0..Self::COUNT).map(|row| {
            let inside = spans(lines, low + (row as f32 + 0.5) * step);
            sum += inside.iter().map(|[a, b]| b - a).sum::<f32>() * step;
            sum
        });
        Self {
            sums: sums.collect(),
            low,
            step,
        }
    }

    /// Площадь внутри контуров.
    pub(super) fn area(&self) -> f32 {
        self.sums.last().copied().unwrap_or(0.0)
    }

    /// Случайная точка внутри; `None`, если внутри ничего нет.
    pub(super) fn touch(&self, lines: &[Vec<V2>], dice: &mut Dice) -> Option<V2> {
        let sum = dice.roll() * self.area();
        let row = self.sums.partition_point(|&before| before <= sum);
        // У самого края ряда контура может не быть, тогда берётся середина: там он есть точно.
        for along in [dice.roll(), 0.5] {
            let y = self.low + (row as f32 + along) * self.step;
            let inside = spans(lines, y);
            let mut left = dice.roll() * inside.iter().map(|[a, b]| b - a).sum::<f32>();
            for [a, b] in inside {
                if left < b - a {
                    return Some([a + left, y]);
                }
                left -= b - a;
            }
        }
        None
    }
}

/// Отрезки высоты `y`, которые лежат внутри контуров, слева направо.
fn spans(lines: &[Vec<V2>], y: f32) -> Vec<[f32; 2]> {
    let mut cuts = Vec::new();
    for line in lines {
        let edges = line.iter().zip(line.iter().cycle().skip(1));
        cuts.extend(edges.filter_map(|(&a, &b)| crossing(a, b, y)));
    }
    cuts.sort_unstable_by(f32::total_cmp);
    cuts.as_chunks::<2>().0.to_vec()
}

/// Где отрезок пересекает высоту `y`.
fn crossing(a: V2, b: V2, y: f32) -> Option<f32> {
    ((a[1] > y) != (b[1] > y)).then(|| (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0])
}

/// Расстояние до замкнутых контуров, внутри меньше нуля. Контур внутри контура считается дырой.
pub(super) fn polygon_distance(lines: &[Vec<V2>], [x, y]: V2) -> f32 {
    let mut best = f32::INFINITY;
    let mut inside = false;
    for line in lines {
        let Some(mut a) = line.last().copied() else {
            continue;
        };
        for &b in line {
            best = best.min(edge_square(a, b, [x, y]));
            if crossing(a, b, y).is_some_and(|cut| x < cut) {
                inside = !inside;
            }
            a = b;
        }
    }
    let far = best.sqrt();
    if inside { -far } else { far }
}

/// Квадрат расстояния до отрезка.
pub(super) fn edge_square(a: V2, b: V2, p: V2) -> f32 {
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
    let long = (ex * ex + ey * ey).max(1e-9);
    let t = ((wx * ex + wy * ey) / long).clamp(0.0, 1.0);
    let (dx, dy) = (wx - ex * t, wy - ey * t);
    dx * dx + dy * dy
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::svg::outline_from_svg;
    use super::*;

    #[test]
    fn a_thin_or_twisted_outline_still_gets_its_dots() {
        // Восьмёрка: обходы половин гасят друг друга, а площадь у неё есть. И полоска наискось,
        // которая занимает сотую часть прямоугольника вокруг.
        let twisted = "M0 0L10 10L10 0L0 10Z";
        let thin = "M0 0L1000 1000L1000 1005L0 5Z";
        for (drawn, area) in [(twisted, 50.0), (thin, 5000.0)] {
            let lines = outline_from_svg(drawn).unwrap();
            let high = lines[0].iter().map(|p| p[1]).fold(0.0, f32::max);
            let rows = Rows::new(&lines, 0.0, high);
            assert!((rows.area() / area - 1.0).abs() < 0.02, "{}", rows.area());
            let mut dice = Dice::new(5);
            for _ in 0..200 {
                let spot = rows.touch(&lines, &mut dice).unwrap();
                assert!(polygon_distance(&lines, spot) < 1e-3, "{spot:?}");
            }
        }
    }
}
