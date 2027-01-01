//! Куда растечётся заливка и чем докрыть остальное: расчёт по листу-двойнику.

use super::shapes::{Px, Rows};
use crate::canvas::Bitmap;
use crate::scene::Rgb;

/// Насколько цвета различаются в самом далёком канале.
pub(super) fn gap(a: Rgb, b: Rgb) -> u8 {
    a.0.abs_diff(b.0)
        .max(a.1.abs_diff(b.1))
        .max(a.2.abs_diff(b.2))
}

/// Отступ от края куска для точек сверки, пикселей.
const EDGE: usize = 4;

/// Кусок фона, который зальётся одним щелчком.
pub(super) struct Spot {
    /// Номера точек листа.
    pub(super) dots: Vec<usize>,
    /// Цвет фона под щелчком.
    pub(super) from: Rgb,
}

impl Spot {
    /// Кусок одного цвета вокруг `seed`. `None`: краска вышла бы за форму или не отличила бы
    /// контур от фона. Цвета ближе `slack` заливка считает одним.
    pub(super) fn around(
        sheet: &Bitmap,
        seed: Px,
        mask: &Mask,
        color: Rgb,
        slack: u8,
    ) -> Option<Self> {
        let from = sheet.at(seed.0 as usize, seed.1 as usize);
        if gap(from, color) <= slack {
            return None;
        }
        let (w, h) = (sheet.w as i32, sheet.h as i32);
        let mut seen = vec![false; sheet.px.len()];
        let mut todo = vec![seed];
        let mut dots = Vec::new();
        while let Some((x, y)) = todo.pop() {
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let i = (y * w + x) as usize;
            if seen[i] || gap(sheet.px[i], from) > slack {
                continue;
            }
            if !mask.has(x, y) {
                return None;
            }
            seen[i] = true;
            dots.push(i);
            todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        Some(Self { dots, from })
    }

    /// Куда щёлкнуть и где потом смотреть, легла ли заливка: точка подальше от края и две далеко
    /// от неё.
    pub(super) fn marks(&self, w: usize) -> [Px; 3] {
        let middle = self.middle(w);
        // У самого края цвет может быть сглажен: смотрим с отступом.
        let mut own = vec![false; self.dots.iter().max().map_or(0, |d| d + 1)];
        for &d in &self.dots {
            own[d] = true;
        }
        let has = |i: Option<usize>| i.is_some_and(|i| own.get(i) == Some(&true));
        let deep = |d: usize| {
            let x = d % w;
            x >= EDGE
                && x + EDGE < w
                && [EDGE, w * EDGE, (w + 1) * EDGE, (w - 1) * EDGE]
                    .iter()
                    .all(|s| has(d.checked_sub(*s)) && has(d.checked_add(*s)))
        };
        let inner: Vec<Px> = self
            .dots
            .iter()
            .filter(|d| deep(**d))
            .map(|d| ((d % w) as i32, (d / w) as i32))
            .collect();
        let far = |from: &[Px]| {
            let away = |p: Px| {
                from.iter()
                    .map(|f| (p.0 - f.0).pow(2) + (p.1 - f.1).pow(2))
                    .min()
            };
            inner
                .iter()
                .copied()
                .max_by_key(|p| away(*p))
                .unwrap_or(middle)
        };
        let second = far(&[middle]);
        [middle, second, far(&[middle, second])]
    }

    /// Точка подальше от края: середина самой длинной строки куска.
    pub(super) fn middle(&self, w: usize) -> Px {
        let mut dots = self.dots.clone();
        dots.sort_unstable();
        let (mut long, mut best, mut start) = (0, 0, 0);
        for i in 0..dots.len() {
            let ends = dots
                .get(i + 1)
                .is_none_or(|next| *next != dots[i] + 1 || next.is_multiple_of(w));
            if ends {
                if i + 1 - start > long {
                    long = i + 1 - start;
                    best = dots[start + long / 2];
                }
                start = i + 1;
            }
        }
        ((best % w) as i32, (best / w) as i32)
    }
}

/// Какие точки листа внутри формы. Хранится только рамка формы.
pub(super) struct Mask {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    /// Размер всего листа.
    sheet: (i32, i32),
    inside: Vec<bool>,
    /// Сколько точек формы левее и выше: сумма в любом прямоугольнике за четыре чтения.
    sums: Vec<u32>,
}

impl Mask {
    pub(super) fn new(rows: &Rows, sheet: &Bitmap) -> Self {
        let (sw, sh) = (sheet.w as i32, sheet.h as i32);
        let rows = || {
            rows.iter()
                .map(|&(y, a, b)| (y, a.max(0), b.min(sw - 1)))
                .filter(|&(y, a, b)| y >= 0 && y < sh && a <= b)
        };
        let (mut x0, mut y0, mut x1, mut y1) = (sw, sh, -1, -1);
        for (y, a, b) in rows() {
            (x0, y0, x1, y1) = (x0.min(a), y0.min(y), x1.max(b), y1.max(y));
        }
        let (w, h) = ((x1 - x0 + 1).max(0), (y1 - y0 + 1).max(0));
        let wide = w as usize;
        let mut inside = vec![false; wide * h as usize];
        for (y, a, b) in rows() {
            let row = (y - y0) as usize * wide;
            inside[row + (a - x0) as usize..=row + (b - x0) as usize].fill(true);
        }
        let mut sums = vec![0u32; (wide + 1) * (h as usize + 1)];
        for y in 0..h as usize {
            let mut line = 0;
            for x in 0..wide {
                line += u32::from(inside[y * wide + x]);
                sums[(y + 1) * (wide + 1) + x + 1] = sums[y * (wide + 1) + x + 1] + line;
            }
        }
        Self {
            x0,
            y0,
            w,
            h,
            sheet: (sw, sh),
            inside,
            sums,
        }
    }

    /// Внутри ли формы точка листа.
    pub(super) fn has(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x - self.x0, y - self.y0);
        x >= 0 && y >= 0 && x < self.w && y < self.h && self.inside[(y * self.w + x) as usize]
    }

    /// Лежит ли квадрат со стороной `2r+1` внутри формы; край листа не считается выходом.
    fn fits(&self, x: i32, y: i32, r: i32) -> bool {
        let (x0, y0) = ((x - r).max(0), (y - r).max(0));
        let (x1, y1) = ((x + r + 1).min(self.sheet.0), (y + r + 1).min(self.sheet.1));
        let area = (x1 - x0) * (y1 - y0);
        let (x0, y0, x1, y1) = (x0 - self.x0, y0 - self.y0, x1 - self.x0, y1 - self.y0);
        if x0 < 0 || y0 < 0 || x1 > self.w || y1 > self.h {
            return false;
        }
        let at = |x: i32, y: i32| self.sums[(y * (self.w + 1) + x) as usize];
        at(x1, y1) + at(x0, y0) - at(x0, y1) - at(x1, y0) == area as u32
    }

    /// Отметить кусок одного цвета вокруг `seed` просмотренным.
    pub(super) fn blot(&self, sheet: &Bitmap, looked: &mut [bool], seed: Px) {
        let w = sheet.w as i32;
        let from = sheet.at(seed.0 as usize, seed.1 as usize);
        let mut todo = vec![seed];
        looked[(seed.1 * w + seed.0) as usize] = false;
        while let Some((x, y)) = todo.pop() {
            if !self.has(x, y) {
                continue;
            }
            let i = (y * w + x) as usize;
            if looked[i] || sheet.px[i] != from {
                continue;
            }
            looked[i] = true;
            todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }

    /// Прямые мазки кистью `size`, которые закрывают ещё не закрашенное и не выходят за край.
    /// `last`: самая тонкая, ей можно встать и на край.
    pub(super) fn runs(&self, sheet: &Bitmap, color: Rgb, size: i32, last: bool) -> Vec<Vec<Px>> {
        // Круглая кисть вписана в квадрат: её углы покрывают соседние строки.
        let r = if last { 0 } else { size * 45 / 100 };
        let step = (size * 7 / 10).max(1);
        let reach = (step / 2 + 1).min(size / 2 + 1);
        let half = size / 2;
        let mut left = self.inside.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                let i = (y * self.w + x) as usize;
                left[i] =
                    left[i] && sheet.at((x + self.x0) as usize, (y + self.y0) as usize) != color;
            }
        }
        // Есть ли под кистью в этом столбце незакрашенное.
        let need = |left: &[bool], x: i32, y: i32| {
            ((y - reach).max(0)..=(y + reach).min(self.h - 1))
                .any(|v| left[(v * self.w + x) as usize])
        };
        let mut out = Vec::new();
        for y in (0..self.h).step_by(step as usize) {
            let ok = |x: i32| {
                let (sx, sy) = (x + self.x0, y + self.y0);
                self.has(sx, sy) && self.fits(sx, sy, r)
            };
            let mut x = 0;
            while x < self.w {
                if !ok(x) || !need(&left, x, y) {
                    x += 1;
                    continue;
                }
                let (start, mut end, mut idle) = (x, x, 0);
                // Короткий закрашенный промежуток дешевле пройти, чем начать новый мазок.
                while x < self.w && ok(x) && idle < size * 2 + 12 {
                    if need(&left, x, y) {
                        end = x;
                        idle = 0;
                    } else {
                        idle += 1;
                    }
                    x += 1;
                }
                for v in (y - half).max(0)..=(y + half).min(self.h - 1) {
                    let row = v * self.w;
                    left[(row + start) as usize..=(row + end) as usize].fill(false);
                }
                let (y, a, b) = (y + self.y0, start + self.x0, end + self.x0);
                out.push(if a == b {
                    vec![(a, y)]
                } else {
                    vec![(a, y), (b, y)]
                });
                x = end + 1;
            }
        }
        out
    }
}
