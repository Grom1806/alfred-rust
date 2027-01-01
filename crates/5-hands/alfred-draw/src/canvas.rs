//! Виртуальный холст: пиксели образца и будущего рисунка, палитра, размытие и оценка сходства.

use resvg::tiny_skia;

use crate::raster::Image;
use crate::scene::Rgb;

/// Проходов уточнения палитры.
const PALETTE_ROUNDS: usize = 8;
/// Точек образца, по которым строится палитра.
const PALETTE_SAMPLES: usize = 12_000;

impl Rgb {
    /// Расстояние до цвета в единицах яркости, 0..255.
    #[must_use]
    pub fn dist(self, other: Self) -> f32 {
        (self.dist2(other) as f32 / 9.0).sqrt()
    }
}

/// Непрозрачные пиксели, строки сверху вниз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    /// Ширина.
    pub w: usize,
    /// Высота.
    pub h: usize,
    /// Цвета.
    pub px: Vec<Rgb>,
}

impl Bitmap {
    /// Чистый белый холст.
    #[must_use]
    pub fn white(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![Rgb(255, 255, 255); w * h],
        }
    }

    /// Вписать картинку в холст по центру с сохранением пропорций; прозрачное становится белым.
    #[must_use]
    pub fn fit(image: &Image, w: usize, h: usize) -> Option<Self> {
        let (iw, ih) = (image.width as usize, image.height as usize);
        if iw == 0 || ih == 0 || image.rgba.len() < iw * ih * 4 {
            return None;
        }
        let scale = (w as f32 / iw as f32).min(h as f32 / ih as f32);
        let tw = ((iw as f32 * scale) as usize).clamp(1, w);
        let th = ((ih as f32 * scale) as usize).clamp(1, h);
        let (ox, oy) = ((w - tw) / 2, (h - th) / 2);
        let mut out = Self::white(w, h);
        for y in 0..th {
            let ys = y * ih / th..((y + 1) * ih / th).max(y * ih / th + 1).min(ih);
            for x in 0..tw {
                let xs = x * iw / tw..((x + 1) * iw / tw).max(x * iw / tw + 1).min(iw);
                let (mut sum, mut n) = ([0u32; 3], 0u32);
                for sy in ys.clone() {
                    for p in image.rgba[(sy * iw + xs.start) * 4..(sy * iw + xs.end) * 4]
                        .as_chunks::<4>()
                        .0
                    {
                        let a = u32::from(p[3]);
                        for (s, c) in sum.iter_mut().zip(p) {
                            *s += (u32::from(*c) * a + 255 * (255 - a)) / 255;
                        }
                        n += 1;
                    }
                }
                let c = sum.map(|s| (s / n.max(1)) as u8);
                out.px[(oy + y) * w + ox + x] = Rgb(c[0], c[1], c[2]);
            }
        }
        Some(out)
    }

    /// Пиксель внутри холста.
    #[must_use]
    pub fn at(&self, x: usize, y: usize) -> Rgb {
        self.px[y * self.w + x]
    }

    /// Перепад яркости в точке (Собель).
    #[must_use]
    pub fn gradient(&self, x: usize, y: usize) -> (f32, f32) {
        let l = |dx: isize, dy: isize| {
            let c = self.at(
                x.saturating_add_signed(dx).min(self.w - 1),
                y.saturating_add_signed(dy).min(self.h - 1),
            );
            0.3 * f32::from(c.0) + 0.59 * f32::from(c.1) + 0.11 * f32::from(c.2)
        };
        (
            l(1, -1) + 2.0 * l(1, 0) + l(1, 1) - l(-1, -1) - 2.0 * l(-1, 0) - l(-1, 1),
            l(-1, 1) + 2.0 * l(0, 1) + l(1, 1) - l(-1, -1) - 2.0 * l(0, -1) - l(1, -1),
        )
    }

    /// Провести кистью по ломаной: круглой или, если `square`, квадратной (у программ тонкая
    /// кисть квадратна, у Paint это до 5 пикселей).
    pub fn stroke(&mut self, pts: &[(f32, f32)], color: Rgb, size: u8, square: bool) {
        let Some(&first) = pts.first() else { return };
        self.dab(first, color, size, square);
        for w in pts.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let n = dx.abs().max(dy.abs()).ceil().max(1.0) as u32;
            for i in 1..=n {
                let t = i as f32 / n as f32;
                self.dab((w[0].0 + dx * t, w[0].1 + dy * t), color, size, square);
            }
        }
    }

    fn dab(&mut self, (cx, cy): (f32, f32), color: Rgb, size: u8, square: bool) {
        let r = f32::from(size) / 2.0;
        // Чётная кисть стоит на стыке пикселей, нечётная на пикселе.
        let shift = if size.is_multiple_of(2) { 0.5 } else { 0.0 };
        let (cx, cy) = (cx.round() - shift, cy.round() - shift);
        let clip = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        for y in clip((cy - r).ceil(), self.h)..clip((cy + r).floor() + 1.0, self.h) {
            let dy = y as f32 - cy;
            // Квадратная кисть: в каждой строке полная ширина.
            let half = if square {
                r
            } else {
                (r * r - dy * dy).max(0.0).sqrt()
            };
            let (a, b) = (
                clip((cx - half).ceil(), self.w),
                clip((cx + half).floor() + 1.0, self.w),
            );
            if a < b {
                self.px[y * self.w + a..y * self.w + b].fill(color);
            }
        }
    }

    /// Палитра образца: сначала самые непохожие друг на друга цвета (яркие мелочи не теряются),
    /// затем уточнение средними.
    #[must_use]
    pub fn palette(&self, count: usize) -> Vec<Rgb> {
        let every = (self.px.len() / PALETTE_SAMPLES).max(1);
        let samples: Vec<Rgb> = self.px.iter().copied().step_by(every).collect();
        let Some(&first) = samples.first() else {
            return Vec::new();
        };
        let mut palette = vec![first];
        let mut far: Vec<u32> = samples.iter().map(|c| c.dist2(first)).collect();
        while palette.len() < count {
            let Some((i, &d)) = far.iter().enumerate().max_by_key(|(_, d)| **d) else {
                break;
            };
            if d == 0 {
                break;
            }
            let next = samples[i];
            palette.push(next);
            for (f, c) in far.iter_mut().zip(&samples) {
                *f = (*f).min(c.dist2(next));
            }
        }
        for _ in 0..PALETTE_ROUNDS {
            let mut sums = vec![([0u32; 3], 0u32); palette.len()];
            for &c in &samples {
                let i = (0..palette.len())
                    .min_by_key(|&i| palette[i].dist2(c))
                    .unwrap_or(0);
                let (s, n) = &mut sums[i];
                s[0] += u32::from(c.0);
                s[1] += u32::from(c.1);
                s[2] += u32::from(c.2);
                *n += 1;
            }
            for (p, (s, n)) in palette.iter_mut().zip(sums) {
                let mean = |v: u32| v.checked_div(n).map(|v| v as u8);
                if let (Some(r), Some(g), Some(b)) = (mean(s[0]), mean(s[1]), mean(s[2])) {
                    *p = Rgb(r, g, b);
                }
            }
        }
        palette
    }

    /// Файл PNG.
    #[must_use]
    pub fn png(&self) -> Option<Vec<u8>> {
        let mut map = tiny_skia::Pixmap::new(self.w as u32, self.h as u32)?;
        for (to, c) in map
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&self.px)
        {
            *to = [c.0, c.1, c.2, 255];
        }
        map.encode_png().ok()
    }
}

/// Размытие квадратом радиуса `r`: крупная кисть не должна гнаться за мелочами.
#[must_use]
pub fn blur(src: &Bitmap, r: usize) -> Bitmap {
    if r == 0 {
        return src.clone();
    }
    let rows = blur_lines(&src.px, src.w, src.h, r);
    // Второй проход идёт по столбцам: первый вернул картинку повёрнутой.
    let px = blur_lines(&rows, src.h, src.w, r);
    Bitmap {
        w: src.w,
        h: src.h,
        px,
    }
}

/// Размыть строки длины `w` бегущей суммой и вернуть результат, где строки стали столбцами.
fn blur_lines(px: &[Rgb], w: usize, h: usize, r: usize) -> Vec<Rgb> {
    let mut out = vec![Rgb(0, 0, 0); w * h];
    for y in 0..h {
        let line = &px[y * w..(y + 1) * w];
        let mut sum = [0u32; 3];
        let mut n = 0;
        let mut shift = |c: Rgb, add: bool| {
            for (s, v) in sum.iter_mut().zip([c.0, c.1, c.2]) {
                *s = if add {
                    *s + u32::from(v)
                } else {
                    *s - u32::from(v)
                };
            }
            n = if add { n + 1 } else { n - 1 };
            (sum, n)
        };
        for c in &line[..r.min(w)] {
            shift(*c, true);
        }
        for x in 0..w {
            let mut now = ([0; 3], 0);
            if x + r < w {
                now = shift(line[x + r], true);
            }
            if x > r {
                now = shift(line[x - r - 1], false);
            }
            if now.1 == 0 {
                // Окно шире строки: ни одного сдвига, сумма прежняя.
                shift(line[x], true);
                now = shift(line[x], false);
            }
            let (s, n) = now;
            out[x * h + y] = Rgb((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8);
        }
    }
    out
}

/// Сходство только в местах деталей: там, где у образца есть перепады (края фигур, мелкие
/// предметы). Общая оценка прощает потерянные детали, потому что на них мало пикселей: лодка и
/// человек на озере почти не двигали её, а картина становилась неузнаваемой. Смотреть вместе с
/// [`score`]; «узнаваемо» — когда низшая из двух высока.
#[must_use]
pub fn detail_score(a: &Bitmap, b: &Bitmap) -> f32 {
    if a.w != b.w || a.h != b.h || a.px.is_empty() {
        return 0.0;
    }
    let flat = {
        let n = a.px.len() as u64;
        let m = |f: fn(&Rgb) -> u8| (a.px.iter().map(|c| u64::from(f(c))).sum::<u64>() / n) as u8;
        Rgb(m(|c| c.0), m(|c| c.1), m(|c| c.2))
    };
    let (mut wrong, mut scale) = (0.0_f64, 0.0_f64);
    for y in 0..a.h {
        for x in 0..a.w {
            let (gx, gy) = a.gradient(x, y);
            // Вес места: 0 на ровном, 1 на заметном перепаде.
            let weight = f64::from((gx.hypot(gy) / 60.0).min(1.0));
            if weight > 0.0 {
                wrong += weight * f64::from(a.at(x, y).dist(b.at(x, y)));
                scale += weight * f64::from(a.at(x, y).dist(flat));
            }
        }
    }
    if scale == 0.0 {
        return 100.0;
    }
    (100.0 * (1.0 - wrong / scale)).max(0.0) as f32
}

/// Сходство рисунка `b` с образцом `a`: 100 означает точное совпадение, 0 — не лучше листа,
/// залитого одним средним цветом. Глаз ищет перепады, поэтому простая близость цветов не годится:
/// с ней неузнаваемая мазня получала больше восьмидесяти.
#[must_use]
pub fn score(a: &Bitmap, b: &Bitmap) -> f32 {
    if a.w != b.w || a.h != b.h || a.px.is_empty() {
        return 0.0;
    }
    let mut sum = [0u64; 3];
    for c in &a.px {
        for (s, v) in sum.iter_mut().zip([c.0, c.1, c.2]) {
            *s += u64::from(v);
        }
    }
    let mean = sum.map(|s| (s / a.px.len() as u64) as u8);
    let flat = Rgb(mean[0], mean[1], mean[2]);
    let (mut wrong, mut scale) = (0.0_f64, 0.0_f64);
    for (x, y) in a.px.iter().zip(&b.px) {
        wrong += f64::from(x.dist(*y));
        scale += f64::from(x.dist(flat));
    }
    if scale == 0.0 {
        return if wrong == 0.0 { 100.0 } else { 0.0 };
    }
    (100.0 * (1.0 - wrong / scale)).max(0.0) as f32
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn a_lost_small_detail_barely_moves_the_overall_score_but_drops_the_detail_score() {
        // Образец: серое поле с тёмным предметом посередине; рисунок — то же поле без предмета.
        let mut target = Bitmap::white(120, 80);
        target.stroke(&[(0.0, 40.0), (119.0, 40.0)], Rgb(120, 120, 120), 80, true);
        target.stroke(&[(55.0, 40.0), (65.0, 40.0)], Rgb(10, 10, 10), 10, true);
        let mut flat = Bitmap::white(120, 80);
        flat.stroke(&[(0.0, 40.0), (119.0, 40.0)], Rgb(120, 120, 120), 80, true);
        let (all, detail) = (score(&target, &flat), detail_score(&target, &flat));
        assert!(detail + 15.0 < all, "{all} {detail}");
        assert!(detail_score(&target, &target) > 99.0);
    }
}
