//! Рисунок из пикселей: картинка становится невысокой вещью. Лицо у неё цвета картинки, край
//! скруглён и оттенён, а прозрачное не занимает точек.
//!
//! Откуда картинка, здесь не знают: значок программы, снимок и рисунок лепятся одинаково.

use std::f32::consts::FRAC_PI_2;
use std::fmt;
use std::sync::Arc;

use super::{Paint, Surface};
use crate::dice::Dice;
use crate::math::{V3, lerp};
use crate::scene::Finish;

/// Точка картинки: где она на ней, сверху вниз.
type Spot = [f32; 2];
/// Красный, зелёный, синий и непрозрачность; цвет на неё не умножен.
type Pixel = [u8; 4];

/// Больше картинок не бывает: это уже чужая ошибка, а не рисунок.
const LARGEST: usize = 1024;
/// Мельче точки показа рисунок всё равно не передадут.
const FINEST: usize = 128;
/// Уже этой доли длинной стороны рисунок превратился бы в нитку.
const NARROWEST: f32 = 0.08;
/// Прозрачнее этого вся картинка целиком: показывать нечего.
const FAINT: u8 = 48;
/// Меньше стольких точек внутри это сор, а не рисунок.
const FEWEST: usize = 24;
/// На столько клеток сетка расстояний шире картинки: край рисунка часто идёт по самому её краю.
const MARGIN: usize = 2;

/// Длинная сторона вещи и её толщина в собственных координатах.
const SIDE: f32 = 60.0;
const HALF: f32 = 2.8;
/// Ширина оттенённой кромки на лице.
const BAND: f32 = 1.3;

/// Картинка, из которой можно лепить.
pub struct Relief {
    image: Image,
    /// Во сколько раз клетка картинки больше единицы вещи.
    cell: f32,
    /// Сколько клеток до края рисунка, внутри меньше нуля.
    far: Vec<f32>,
    /// Клетки, которые лежат внутри.
    inside: Vec<Spot>,
    /// Места края.
    rim: Vec<Spot>,
}

struct Image {
    size: [usize; 2],
    pixels: Vec<Pixel>,
}

impl Relief {
    /// Картинка `size` из точек сверху вниз. `None`: точек не столько, она огромна, пуста или это
    /// не рисунок, а нитка.
    pub fn new(size: [usize; 2], pixels: &[Pixel]) -> Option<Self> {
        let fits = size.iter().all(|side| (1..=LARGEST).contains(side));
        if !fits || pixels.len() != size[0] * size[1] {
            return None;
        }
        let solid = pixels.iter().map(|pixel| pixel[3]).max()?;
        if solid < FAINT {
            return None;
        }
        // Полупрозрачная тень под рисунком ему не принадлежит, а стеклянный рисунок целиком нет.
        let edge = f32::from(solid) / 2.0;
        let pixels = pixels.to_vec();
        let image = Image { size, pixels }.cropped(edge)?.shrunk();
        let [wide, high] = image.size.map(|side| side as f32);
        if wide.min(high) < wide.max(high) * NARROWEST {
            return None;
        }
        let rim = image.rim(edge);
        let mut relief = Self {
            cell: SIDE / wide.max(high),
            far: image.far(&rim, edge),
            inside: Vec::new(),
            image,
            rim,
        };
        let cells = (0..high as usize).flat_map(|y| (0..wide as usize).map(move |x| [x, y]));
        let cells = cells.map(|cell| cell.map(|at| at as f32));
        relief.inside = cells.filter(|cell| relief.far(*cell) < 0.0).collect();
        (relief.inside.len() >= FEWEST).then_some(relief)
    }

    /// Где вещь стоит: от и до по каждой оси.
    pub(crate) fn fit(&self) -> [f32; 6] {
        let [wide, high] = self.image.size.map(|side| side as f32 * self.cell);
        [-wide / 2.0, wide / 2.0, 0.0, high, -HALF, HALF]
    }

    /// Какой клетке принадлежит место на вещи.
    fn cell(&self, p: V3) -> Spot {
        let [wide, high] = self.image.size.map(|side| side as f32);
        [
            p[0] / self.cell + wide / 2.0 - 0.5,
            high - p[1] / self.cell - 0.5,
        ]
    }

    /// Обратно: место на вещи над этой клеткой.
    fn place(&self, [x, y]: Spot, z: f32) -> V3 {
        let [wide, high] = self.image.size.map(|side| side as f32);
        [
            (x + 0.5 - wide / 2.0) * self.cell,
            (high - y - 0.5) * self.cell,
            z,
        ]
    }

    /// Сколько клеток до края рисунка, внутри меньше нуля.
    fn far(&self, at: Spot) -> f32 {
        let [wide, high] = self.image.size.map(|side| side + 2 * MARGIN);
        let ends = [wide - 1, high - 1];
        let on = [0, 1].map(|i| at[i] + MARGIN as f32);
        let near = [0, 1].map(|i| on[i].clamp(0.0, ends[i] as f32));
        let [x, y] = near.map(|v| v as usize);
        let [right, down] = [(x + 1).min(ends[0]), (y + 1).min(ends[1])];
        let [s, t] = [near[0] - x as f32, near[1] - y as f32];
        let row = |y: usize| lerp(self.far[y * wide + x], self.far[y * wide + right], s);
        // За сеткой точной меры не нужно: туда только доходят тени.
        let past = [on[0] - near[0], on[1] - near[1]];
        lerp(row(y), row(down), t) + (past[0] * past[0] + past[1] * past[1]).sqrt()
    }

    /// Наружу от рисунка.
    fn outward(&self, [x, y]: Spot) -> Spot {
        const STEP: f32 = 0.7;
        let slope = [
            self.far([x + STEP, y]) - self.far([x - STEP, y]),
            self.far([x, y + STEP]) - self.far([x, y - STEP]),
        ];
        let long = slope[0].hypot(slope[1]).max(1e-4);
        slope.map(|v| v / long)
    }
}

impl Image {
    /// Точка картинки; за краем пусто.
    fn pixel(&self, x: usize, y: usize) -> Pixel {
        let [wide, high] = self.size;
        let within = x < wide && y < high;
        let found = within.then(|| self.pixels.get(y * wide + x)).flatten();
        found.copied().unwrap_or_default()
    }

    /// Рисунок без пустых полей вокруг.
    fn cropped(self, edge: f32) -> Option<Self> {
        let [wide, high] = self.size;
        let seen = |x: usize, y: usize| f32::from(self.pixel(x, y)[3]) > edge;
        let column = |x: &usize| (0..high).any(|y| seen(*x, y));
        let row = |y: &usize| (0..wide).any(|x| seen(x, *y));
        let (left, right) = ((0..wide).find(column)?, (0..wide).rfind(column)?);
        let (top, bottom) = ((0..high).find(row)?, (0..high).rfind(row)?);
        let cells = (top..=bottom).flat_map(|y| (left..=right).map(move |x| (x, y)));
        Some(Self {
            size: [right - left + 1, bottom - top + 1],
            pixels: cells.map(|(x, y)| self.pixel(x, y)).collect(),
        })
    }

    /// Большая картинка, сжатая до [`FINEST`]: каждая клетка это среднее своих точек.
    fn shrunk(self) -> Self {
        let [wide, high] = self.size;
        let long = wide.max(high);
        if long <= FINEST {
            return self;
        }
        let size = self.size.map(|side| (side * FINEST / long).max(1));
        let span = |at: usize, small: usize, big: usize| at * big / small..(at + 1) * big / small;
        let cells = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y)));
        let pixels = cells.map(|(x, y)| {
            let columns = span(x, size[0], wide);
            let own = span(y, size[1], high).flat_map(|y| columns.clone().map(move |x| (x, y)));
            mixed(own.map(|(x, y)| (self.pixel(x, y), 1.0))).map(|v| v as u8)
        });
        Self {
            pixels: pixels.collect(),
            size,
        }
    }

    /// Где между соседними клетками проходит край.
    fn rim(&self, edge: f32) -> Vec<Spot> {
        let [wide, high] = self.size;
        // Клетка слева и сверху от картинки пуста, поэтому счёт сдвинут на единицу.
        let cover = |x: usize, y: usize| match (x.checked_sub(1), y.checked_sub(1)) {
            (Some(x), Some(y)) => f32::from(self.pixel(x, y)[3]),
            _ => 0.0,
        };
        let mut rim = Vec::new();
        for (x, y) in (0..=high).flat_map(|y| (0..=wide).map(move |x| (x, y))) {
            let own = cover(x, y);
            for (dx, dy) in [(1, 0), (0, 1)] {
                let next = cover(x + dx, y + dy);
                if (own > edge) != (next > edge) {
                    let part = (edge - own) / (next - own);
                    let along = |at: usize, step: usize| at as f32 - 1.0 + step as f32 * part;
                    rim.push([along(x, dx), along(y, dy)]);
                }
            }
        }
        rim
    }

    /// Расстояния до края по сетке с полями [`MARGIN`]: считаются один раз, и дальше сложный
    /// рисунок лепится не дольше простого.
    ///
    /// Клетки у края знают своё его место сразу, остальные узнают от соседей: сперва сверху вниз,
    /// потом обратно.
    fn far(&self, rim: &[Spot], edge: f32) -> Vec<f32> {
        let [wide, high] = self.size.map(|side| side + 2 * MARGIN);
        let square = |cell: usize, spot: Spot| {
            let [x, y] = [cell % wide, cell / wide].map(|v| v as f32 - MARGIN as f32);
            (spot[0] - x).powi(2) + (spot[1] - y).powi(2)
        };
        let mut near = vec![[f32::INFINITY; 2]; wide * high];
        let closer = |near: &mut [Spot], cell: usize, spot: Spot| {
            if square(cell, spot) < square(cell, near[cell]) {
                near[cell] = spot;
            }
        };
        for spot in rim {
            let [x, y] = spot.map(|v| v + MARGIN as f32);
            for (x, y) in [(x.floor(), y.floor()), (x.ceil(), y.ceil())] {
                closer(&mut near, y as usize * wide + x as usize, *spot);
            }
        }
        // У крайних клеток соседей нет только в чужом ряду: поля сетки к рисунку не относятся.
        let ahead = [1, wide - 1, wide, wide + 1];
        for cell in 0..near.len() {
            for from in ahead.iter().filter_map(|step| cell.checked_sub(*step)) {
                let spot = near[from];
                closer(&mut near, cell, spot);
            }
        }
        for cell in (0..near.len()).rev() {
            for step in ahead {
                if let Some(spot) = near.get(cell + step).copied() {
                    closer(&mut near, cell, spot);
                }
            }
        }
        let far = near.iter().enumerate().map(|(cell, spot)| {
            let (x, y) = (cell % wide, cell / wide);
            let own = match (x.checked_sub(MARGIN), y.checked_sub(MARGIN)) {
                (Some(x), Some(y)) => self.pixel(x, y)[3],
                _ => 0,
            };
            let far = square(cell, *spot).sqrt();
            if f32::from(own) > edge { -far } else { far }
        });
        far.collect()
    }

    /// Цвет между клетками: прозрачные соседи в нём не участвуют.
    fn ink(&self, at: Spot) -> [f32; 3] {
        let [x, y] = [0, 1].map(|i| at[i].clamp(0.0, (self.size[i] - 1) as f32));
        let (left, top) = (x as usize, y as usize);
        let (s, t) = (x - left as f32, y - top as f32);
        let near = [
            (self.pixel(left, top), (1.0 - s) * (1.0 - t)),
            (self.pixel(left + 1, top), s * (1.0 - t)),
            (self.pixel(left, top + 1), (1.0 - s) * t),
            (self.pixel(left + 1, top + 1), s * t),
        ];
        let [ink @ .., _] = mixed(near.into_iter());
        ink
    }
}

/// Среднее точек с весами. Чем точка прозрачнее, тем меньше в нём её цвета.
fn mixed(near: impl Iterator<Item = (Pixel, f32)>) -> [f32; 4] {
    let (mut sum, mut cover, mut whole) = ([0.0_f32; 3], 0.0_f32, 0.0_f32);
    for ([red, green, blue, solid], weight) in near {
        let own = f32::from(solid) * weight;
        for (sum, ink) in sum.iter_mut().zip([red, green, blue]) {
            *sum += f32::from(ink) * own;
        }
        cover += own;
        whole += weight;
    }
    let [red, green, blue] = sum.map(|ink| ink / cover.max(1e-3));
    [red, green, blue, cover / whole.max(1e-3)]
}

/// Насколько цвет светлый, от 0 до 1, той же мерой, что и у видеокарты.
fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    (0.3 * red + 0.59 * green + 0.11 * blue) / 255.0
}

/// Цвет кромки: светлому рисунку она нужна тёмная, тёмному светлая. Иначе на таком же окне под ним
/// он потерялся бы.
fn shaded(ink: [f32; 3]) -> [f32; 3] {
    const LIGHT: [f32; 3] = [222.0, 240.0, 232.0];
    if brightness(ink) < 0.24 {
        std::array::from_fn(|i| lerp(ink[i], LIGHT[i], 0.42))
    } else {
        ink.map(|ink| ink * 0.6)
    }
}

/// Краска, которая на свету будет ровно такого цвета.
fn lit(ink: [f32; 3]) -> Paint {
    /// Всё, что темнее 0.40, видеокарта на свету делает ярче, и во столько раз. У тел одного цвета
    /// этого не видно, а по картинке там прошла бы граница. Запас на округление: иначе цвет у самой
    /// черты стал бы ярким дважды.
    const DIM: f32 = 0.41;
    const RAISED: f32 = 1.2;
    let raised = if brightness(ink) <= DIM { RAISED } else { 1.0 };
    Paint {
        ink: ink.map(|ink| (ink / raised) as u8),
        finish: Finish::Plain,
    }
}

impl Surface for Arc<Relief> {
    fn distance(&self, p: V3) -> f32 {
        // Край скруглён на всю толщину: свет переходит по нему плавно, и вещь не кажется
        // вырезанной из фанеры.
        let across = self.far(self.cell(p)) * self.cell + HALF;
        let along = p[2].abs();
        if across > 0.0 {
            (across * across + along * along).sqrt() - HALF
        } else {
            along - HALF
        }
    }

    fn area(&self) -> f32 {
        // Край обойдён по клеткам, а наискосок они идут ступеньками.
        const STEPS: f32 = 0.8;
        let face = self.inside.len() as f32 * self.cell * self.cell;
        face + self.rim.len() as f32 * self.cell * STEPS * HALF * (FRAC_PI_2 + BEHIND)
    }

    /// Тыла нет: картинка смотрит на хозяина, и точки за ней пропали бы зря.
    fn touch(&self, dice: &mut Dice) -> V3 {
        let face = self.inside.len() as f32 * self.cell * self.cell;
        if dice.roll() * self.area() < face {
            let [x, y] = self.inside[dice.below(self.inside.len())];
            let at = [x + dice.roll() - 0.5, y + dice.roll() - 0.5];
            let deep = -self.far(at) * self.cell;
            if deep > 0.0 {
                let slope = (HALF - deep).max(0.0);
                return self.place(at, (HALF * HALF - slope * slope).max(0.0).sqrt());
            }
        }
        let Some(&spot) = self.rim.get(dice.below(self.rim.len())) else {
            return [0.0; 3];
        };
        let angle = lerp(-BEHIND, FRAC_PI_2, dice.roll());
        let deep = HALF * (1.0 - angle.cos()) / self.cell;
        let out = self.outward(spot);
        let at = [spot[0] - out[0] * deep, spot[1] - out[1] * deep];
        self.place(at, HALF * angle.sin())
    }

    fn cost(&self) -> f32 {
        5.4
    }

    fn paint(&self, p: V3) -> Option<Paint> {
        let at = self.cell(p);
        let deep = -self.far(at) * self.cell;
        if deep > BAND && p[2] > 0.0 {
            return Some(lit(self.image.ink(at)));
        }
        // Цвет кромки взят чуть глубже: на самом краю картинки он уже смешан с пустотой.
        let out = self.outward(at);
        let back = (BAND - deep).max(0.0) / self.cell;
        let ink = self
            .image
            .ink([at[0] - out[0] * back, at[1] - out[1] * back]);
        Some(lit(shaded(ink)))
    }
}

/// Насколько далеко за край заходят точки, в радианах: когда вещь качается, видно и это.
const BEHIND: f32 = 1.0;

/// Одна и та же ли это картинка: сличать точки незачем, одинаковые берутся с одной полки.
impl PartialEq for Relief {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl fmt::Debug for Relief {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Сами точки никому не прочесть.
        f.debug_struct("Relief")
            .field("size", &self.image.size)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Картинку рисовал кто-то чужой: негодная не роняет показ, а просто не годится.
    #[test]
    fn a_broken_picture_is_refused() {
        let filled = |size, count| Relief::new(size, &vec![[200, 40, 30, 255]; count]);
        let broken = [
            ([0, 0], 0),
            ([64, 0], 0),
            ([64, 64], 64 * 64 - 1),
            ([usize::MAX, 2], 4),
            ([1025, 1], 1025),
            // Нитка и сор.
            ([300, 2], 600),
            ([4, 4], 16),
        ];
        for (size, count) in broken {
            assert!(filled(size, count).is_none(), "{size:?}");
        }
        assert!(Relief::new([16, 16], &[[255, 255, 255, 0]; 256]).is_none());
        // Огромная, но целая сжимается, и стороны у неё прежние.
        let wide = filled([1024, 512], 1024 * 512).unwrap();
        assert_eq!(wide.image.size, [128, 64]);
        assert_eq!(wide.fit(), [-30.0, 30.0, 0.0, 30.0, -HALF, HALF]);
    }

    /// Точки лежат на самой вещи, прозрачное их не занимает, а цвет у каждой свой.
    #[test]
    fn dots_lie_on_the_picture_and_take_its_colours() {
        // Кольцо, слева красное, справа синее; лишние поля вокруг ничего не меняют.
        let pixel = |i: usize| {
            let [x, y] = [i % 80, i / 80].map(|v| v as f32 - 39.5);
            let solid = if (12.0..=30.0).contains(&x.hypot(y)) {
                255
            } else {
                0
            };
            let ink = if x < 0.0 {
                [220, 40, 30]
            } else {
                [30, 80, 220]
            };
            [ink[0], ink[1], ink[2], solid]
        };
        let pixels: Vec<Pixel> = (0..80 * 80).map(pixel).collect();
        let ring = Arc::new(Relief::new([80, 80], &pixels).unwrap());
        let mut dice = Dice::new(1);
        for _ in 0..3000 {
            let p = ring.touch(&mut dice);
            let far = p[0].hypot(p[1] - 30.0);
            assert!(ring.distance(p).abs() < 0.6, "{p:?} висит в воздухе");
            assert!((11.0..=31.0).contains(&far), "{p:?} стоит на прозрачном");
        }
        let ink = |x: f32| ring.paint([x, 30.0, HALF]).unwrap().ink;
        assert!(ink(-20.0)[0] > 150 && ink(20.0)[2] > 150);
        // Светлая и тёмная картинки не теряются на таком же окне: кромка у них другая.
        assert!(brightness(shaded([250.0; 3])) < 0.7 && brightness(shaded([12.0; 3])) > 0.4);
    }
}
