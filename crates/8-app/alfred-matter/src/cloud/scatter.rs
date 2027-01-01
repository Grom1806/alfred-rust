//! Плоские облака: волна, обхват окна и чистый лист. Точки разбросаны без сетки.

use std::f32::consts::TAU;

use super::{Dot, Kind, PAPER, flag, gap_byte, normal_bytes};
use crate::dice::Dice;
use crate::form::Rect;
use crate::scene::{ALARM, Tone};

const LIGHT: [u8; 3] = [222, 240, 232];
const SHEET: [u8; 3] = [244, 250, 246];

/// Где на листе нарисованы буквы и кнопки: снимок содержимого листа без его фона.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    /// Ширина и высота в точках снимка.
    pub size: [usize; 2],
    /// Сколько точек снимка в единице листа.
    pub scale: f32,
    /// Цвет и непрозрачность, по четыре байта: красный, зелёный, синий, непрозрачность.
    pub pixels: Vec<[u8; 4]>,
}

impl Mask {
    fn at(&self, x: f32, y: f32) -> Option<[u8; 4]> {
        let (x, y) = ((x * self.scale) as usize, (y * self.scale) as usize);
        let inside = x < self.size[0] && y < self.size[1];
        inside
            .then(|| self.pixels.get(y * self.size[0] + x).copied())
            .flatten()
    }

    /// Есть ли в этом месте листа буква.
    pub fn inked(&self, x: f32, y: f32) -> bool {
        self.at(x, y).is_some_and(|p| p[3] > INKED)
    }

    /// Стоят ли все буквы `was` и здесь на тех же местах: тогда текст дописан, а не написан заново.
    pub fn continues(&self, was: &Self) -> bool {
        let same = self.size[0] == was.size[0] && self.size[1] >= was.size[1];
        let letters = was.pixels.iter().zip(&self.pixels);
        let letters = letters.filter(|(was, _)| was[3] > INKED);
        let (all, kept) = letters.fold((0_usize, 0_usize), |(all, kept), (_, now)| {
            (all + 1, kept + usize::from(now[3] > INKED))
        });
        // Точка в конце заголовка пропадает, когда за ней появляется текст.
        same && kept * 20 >= all * 19
    }
}

/// Непрозрачнее этого считается буквой, а не её сглаженным краем.
const INKED: u8 = 110;

/// Поле, по которому разбрасываются точки.
struct Field<'a> {
    size: [f32; 2],
    /// Верх и низ склеены в трубку.
    looped: bool,
    /// Куда можно ставить; доля площади, где можно.
    fits: &'a dyn Fn(f32, f32) -> bool,
    share: f32,
}

/// Какую долю поля занимают точки, когда новой уже почти некуда встать. С этим числом нужный шаг
/// угадывается с первого раза, а не подбирается.
const FULL: f32 = 0.47;

/// Разбросать около `wanted` точек с ровным шагом. `coarse` ставит первыми редкие крупные точки
/// рисунка: у них третье поле истинно.
fn scatter(
    field: &Field,
    wanted: usize,
    coarse: Option<f32>,
    dice: &mut Dice,
) -> (Vec<([f32; 2], bool)>, f32) {
    let [wide, high] = field.size;
    let wanted = wanted.max(1);
    let mut gap = (FULL * wide * high * field.share / wanted as f32)
        .sqrt()
        .max(0.2);
    let mut found = Vec::new();
    for _ in 0..5 {
        found.clear();
        let mut grid = Grid::new(field, gap);
        if let Some(coarse) = coarse.filter(|c| *c > gap * 1.12) {
            let few = (0.70 * wide * high / (coarse * coarse)) as usize;
            for (spot, _) in scatter(field, few, None, dice).0 {
                grid.put(spot);
                found.push((spot, true));
            }
        }
        let tries = (wanted as f32 * 4.6 / field.share.clamp(0.02, 1.0)) as usize;
        for _ in 0..tries {
            let spot = [dice.roll() * wide, dice.roll() * high];
            if (field.fits)(spot[0], spot[1]) && !grid.crowded(spot) {
                grid.put(spot);
                found.push((spot, false));
            }
        }
        let ratio = found.len() as f32 / wanted as f32;
        if (1.0..1.05).contains(&ratio) {
            break;
        }
        gap *= ratio.clamp(0.4, 2.5).sqrt() * if ratio < 1.0 { 0.99 } else { 1.006 };
    }
    dice.shuffle(&mut found);
    (found, gap)
}

struct Grid {
    size: [f32; 2],
    count: [usize; 2],
    cell: [f32; 2],
    looped: bool,
    gap: f32,
    cells: Vec<Vec<[f32; 2]>>,
}

impl Grid {
    fn new(field: &Field, gap: f32) -> Self {
        let columns = (field.size[0] / gap).ceil().max(1.0);
        let rows = if field.looped {
            // Склеенное поле делится нацело, иначе у шва ячейка окажется у́же шага.
            (field.size[1] / gap).floor().max(3.0)
        } else {
            (field.size[1] / gap).ceil().max(1.0)
        };
        Self {
            size: field.size,
            count: [columns as usize, rows as usize],
            cell: [
                gap,
                if field.looped {
                    field.size[1] / rows
                } else {
                    gap
                },
            ],
            looped: field.looped,
            gap,
            cells: vec![Vec::new(); columns as usize * rows as usize],
        }
    }

    fn home(&self, spot: [f32; 2]) -> [usize; 2] {
        std::array::from_fn(|k| ((spot[k] / self.cell[k]) as usize).min(self.count[k] - 1))
    }

    fn put(&mut self, spot: [f32; 2]) {
        let [x, y] = self.home(spot);
        self.cells[y * self.count[0] + x].push(spot);
    }

    fn crowded(&self, spot: [f32; 2]) -> bool {
        let [x, y] = self.home(spot);
        let rows = self.count[1];
        for row in 0..3 {
            let row = match (y + row).checked_sub(1) {
                Some(row) if row < rows => row,
                Some(row) if self.looped => row - rows,
                None if self.looped => rows - 1,
                _ => continue,
            };
            for column in x.saturating_sub(1)..=(x + 1).min(self.count[0] - 1) {
                for near in &self.cells[row * self.count[0] + column] {
                    let mut down = (near[1] - spot[1]).abs();
                    if self.looped {
                        down = down.min(self.size[1] - down);
                    }
                    if (near[0] - spot[0]).hypot(down) < self.gap {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Лента, свёрнутая в трубку: волна и обхват отличаются только родом точек и пропорцией.
fn ribbon(total: usize, seed: u64, kind: Kind, size: [f32; 2], coarse: f32) -> Vec<Dot> {
    let mut dice = Dice::new(seed);
    let field = Field {
        size,
        looped: true,
        fits: &|_, _| true,
        share: 1.0,
    };
    let (spots, gap) = scatter(&field, total, Some(coarse), &mut dice);
    let along = |x: f32| match kind {
        Kind::Rope => x / size[0],
        _ => x / size[0] * 2.0 - 1.0,
    };
    (0..total)
        .map(|i| {
            let ([x, y], big) = spots[i % spots.len()];
            let mut flags = if big || gap >= coarse * 0.88 {
                0
            } else {
                flag::PLAIN
            };
            if i >= spots.len() {
                flags = flag::MUTE;
            }
            Dot {
                pos: [along(x), y / size[1] * TAU, 1.0],
                normal: [0, 0, 127],
                open: 127,
                ink: LIGHT,
                gap: gap_byte(gap * 1.13),
                mark: gap_byte(coarse * 1.07),
                kind: kind as u8,
                flags,
                ..Dot::default()
            }
        })
        .collect()
}

/// Звуковая волна.
pub fn wave(total: usize) -> Vec<Dot> {
    ribbon(total, 3, Kind::Wave, [700.0, TAU * 30.0], 2.5)
}

/// Обхват настоящего окна. Точек столько же, поэтому вокруг большого окна они крупнее: мелкие
/// разошлись бы бледной ниткой.
pub fn rope(total: usize, window: Rect) -> Vec<Dot> {
    let (around, foam) = (2.0 * (window.w + window.h).max(1.0), window.foam());
    ribbon(total, 4, Kind::Rope, [around, TAU * foam], 0.21 * foam)
}

/// Точки листа в красках `tone`: буквы свой цвет уже принесли, меняется только бумага.
pub fn painted(mut dots: Vec<Dot>, tone: Tone) -> Vec<Dot> {
    /// Свет делает плоские точки во столько раз ярче, а сомкнутый лист он не трогает.
    const LIT: f32 = 1.21;
    if tone == Tone::Red {
        let ink = ALARM.map(|v| (f32::from(v) / LIT) as u8);
        for dot in dots.iter_mut().filter(|dot| dot.ink == SHEET) {
            dot.ink = ink;
        }
    }
    dots
}

/// Чистый лист `size` со скруглением `round`: сначала точки букв, потом поверхность.
pub fn page(total: usize, size: [f32; 2], round: f32, mask: &Mask) -> Vec<Dot> {
    let mut dice = Dice::new(5);
    let [wide, high] = size;
    let inked = mask.pixels.iter().filter(|p| p[3] > INKED).count() as f32;
    let inked = inked / (mask.scale * mask.scale).max(1e-6);
    // Буквам хватает четверти точек; больше оставило бы дыры в самом листе.
    let letters = ((inked / 0.62) as usize).min(total / 4);
    let mut dots = Vec::with_capacity(total);
    let sheet = |x: f32, y: f32, z: f32| [x - wide / 2.0, high / 2.0 - y, z];
    if letters > 10 {
        let field = Field {
            size,
            looped: false,
            fits: &|x, y| mask.inked(x, y),
            share: inked / (wide * high),
        };
        let (spots, gap) = scatter(&field, letters, None, &mut dice);
        dots.extend(spots.into_iter().take(letters).map(|([x, y], _)| {
            let [r, g, b, _] = mask.at(x, y).unwrap_or_default();
            Dot {
                pos: sheet(x, y, 0.6),
                normal: normal_bytes([0.0, 0.0, 1.0]),
                open: 127,
                ink: [r, g, b],
                gap: gap_byte((gap * 1.1).max(0.95)),
                mark: gap_byte((gap * 1.1).max(0.95)),
                part: PAPER,
                flags: flag::LETTER | flag::MELT,
                ..Dot::default()
            }
        }));
    }
    let inside = |x: f32, y: f32| {
        let a = (x - wide / 2.0).abs() - wide / 2.0 + round;
        let b = (y - high / 2.0).abs() - high / 2.0 + round;
        a <= 0.0 || b <= 0.0 || a.hypot(b) <= round
    };
    let field = Field {
        size,
        looped: false,
        fits: &inside,
        share: 1.0,
    };
    let left = total - dots.len();
    let (spots, gap) = scatter(&field, left, None, &mut dice);
    dots.extend((0..left).map(|i| {
        let ([x, y], _) = spots[i % spots.len()];
        Dot {
            pos: sheet(x, y, 0.0),
            normal: normal_bytes([0.0, 0.0, 1.0]),
            open: 127,
            ink: SHEET,
            gap: gap_byte(gap),
            mark: gap_byte(gap),
            part: PAPER,
            flags: flag::PLAIN | flag::MELT,
            ..Dot::default()
        }
    }));
    dots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_a_page_lie_exactly_on_its_ink() {
        // Снимок 40×20: чернила только в левой половине.
        let pixels = (0..800)
            .map(|i| {
                if i % 40 < 20 {
                    [9, 28, 24, 255]
                } else {
                    [0; 4]
                }
            })
            .collect();
        let mask = Mask {
            size: [40, 20],
            scale: 0.2,
            pixels,
        };
        let dots = page(4000, [200.0, 100.0], 12.0, &mask);
        assert_eq!(dots.len(), 4000);
        let letters = dots.iter().filter(|d| d.flags & flag::LETTER != 0);
        assert!(letters.clone().count() > 300);
        assert!(
            letters
                .clone()
                .all(|d| d.pos[0] < 0.0 && d.ink == [9, 28, 24])
        );
    }

    #[test]
    fn wave_covers_its_whole_length_without_a_seam() {
        let dots = wave(9000);
        assert_eq!(dots.len(), 9000);
        for start in 0..20 {
            let from = start as f32 / 10.0 - 1.0;
            let here = dots
                .iter()
                .filter(|d| (from..from + 0.1).contains(&d.pos[0]))
                .count();
            assert!((300..600).contains(&here), "{from}: {here}");
        }
    }
}
