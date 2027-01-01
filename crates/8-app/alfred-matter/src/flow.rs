//! Перетекание: как одно собранное становится другим.
//!
//! Правило одно для всех пар. Точки не гаснут и не появляются: каждая уходит со своего места,
//! сходится в поток, летит дугой и раскрывается на новом месте. Первыми уходят те, кто ближе к
//! новой фигуре, а новая фигура растёт с того края, куда приходит поток. Поэтому любую фигуру можно
//! вставить между любыми двумя, и переход для неё не надо рисовать.

use crate::cloud::{Dot, PAPER, flag};
use crate::dice::Dice;
use crate::form::{Form, Setting, seen_at};
use crate::math::lerp;

/// Клеток в карте порядка по ширине и по высоте листа.
pub const MAP: [usize; 2] = [64, 40];

/// Характер перетекания.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// За сколько секунд тронутся все точки.
    pub spread: f32,
    /// Сколько летит одна точка.
    pub flight: f32,
    /// Сила вихря в полёте.
    pub swirl: f32,
    /// Насколько выгнут поток.
    pub arc: f32,
    /// Насколько он сжат у прежней и у новой фигуры.
    pub squeeze: [f32; 2],
    /// Толщина потока.
    pub thick: f32,
    /// За сколько секунд вырастают капли, из которых смыкается лист.
    pub drop: f32,
    /// Картина та же и остаётся на месте: новые точки растут прямо в ней, никто не летит.
    pub stays: bool,
}

impl Default for Manner {
    fn default() -> Self {
        Self {
            spread: 0.8,
            flight: 0.8,
            swirl: 16.0,
            arc: 0.22,
            squeeze: [0.24, 0.24],
            thick: 26.0,
            drop: 0.42,
            stays: false,
        }
    }
}

impl Manner {
    /// Обхватить окно или выпустить его: быстро и прижимаясь к нему.
    pub const HUG: Self = Self {
        spread: 0.7,
        flight: 0.75,
        swirl: 12.0,
        arc: 0.05,
        squeeze: [0.4, 0.55],
        thick: 26.0,
        drop: 0.42,
        stays: false,
    };

    /// Сколько секунд занимает всё вместе с последними каплями.
    pub fn whole(&self) -> f32 {
        self.spread + self.flight * 1.2 + 0.12
    }
}

/// Карта порядка: в какой момент поток приходит в каждую клетку листа, от 0 до 255.
pub type Order = Vec<u8>;

/// Рассчитанное перетекание. Считается в стороне от кадров: на 88 000 точек это несколько
/// миллисекунд, и делать их между двумя кадрами незачем.
pub struct Pour {
    /// Новые точки, каждая на месте той, из которой она станет.
    pub dots: Vec<Dot>,
    /// Изгибы потока у прежней и у новой фигуры: x, y, z, толщина.
    pub bend: [[f32; 4]; 2],
    /// Середины фигур: x, y, z, сжатие.
    pub hub: [[f32; 4]; 2],
    /// Когда какая часть прежнего листа уходит.
    pub leaving: Option<Order>,
    /// Когда какая часть нового листа приходит.
    pub coming: Option<Order>,
    /// Характер.
    pub manner: Manner,
}

/// Одна сторона перетекания.
pub struct Side<'a> {
    /// Точки по местам.
    pub dots: &'a [Dot],
    /// Что из них собрано.
    pub form: &'a Form,
    /// Как оно стоит.
    pub setting: &'a Setting,
}

impl Side<'_> {
    /// Насколько позже остальных приходит эта точка.
    fn late(&self, dot: &Dot) -> f32 {
        /// Лист рядом с фигурой выходит, когда она уже собралась.
        const PAPER_LAST: f32 = 2.5;
        match self.form {
            Form::Figure { .. } if dot.part == PAPER => PAPER_LAST,
            Form::Figure { figure, .. } => {
                let part = figure.parts.get(usize::from(dot.part));
                part.map_or(0.0, |part| part.late)
            }
            _ => 0.0,
        }
    }
}

/// Рассчитать перетекание `from` в `to`. Точек с обеих сторон поровну; лишние остаются на месте.
pub fn pour(from: &Side, to: &Side, manner: Manner, seed: u64) -> Pour {
    let (start, end) = (from.form.middle(), to.form.middle());
    let gap = [end[0] - start[0], end[1] - start[1]];
    let far = gap[0].hypot(gap[1]);
    // Фигуры на одном месте: потоку нужна хоть какая-то сторона, он уходит вправо и чуть вверх.
    let on_spot = far < 40.0;
    let way = if on_spot {
        [0.97, -0.24]
    } else {
        gap.map(|v| v / far)
    };
    let (_, reach_from) = from.form.extent();
    let (high, reach_to) = to.form.extent();

    let leave = |p: [f32; 2]| {
        -((p[0] - start[0]) * way[0] + (p[1] - start[1]) * way[1]) / reach_from.max(1.0)
    };
    let rises = to.form.rises();
    let arrive = |p: [f32; 2]| {
        let entry = [end[0] - way[0] * reach_to, end[1] - way[1] * reach_to];
        let along = (p[0] - entry[0]) * way[0] + (p[1] - entry[1]) * way[1];
        let up = (end[1] + high / 2.0 - p[1]) / high.max(1.0);
        let ragged = (noise(p[0] * 0.011 + 3.0, p[1] * 0.011) - 0.5) * 0.34;
        lerp(along / (2.0 * reach_to.max(1.0)), up, rises) + ragged
    };

    let mut dice = Dice::new(seed);
    let mut order = |side: &Side, key: &dyn Fn(&Dot) -> f32, loose: f32| {
        let mut keys: Vec<f32> = side
            .dots
            .iter()
            .map(|dot| {
                // У листа край ухода ровный: рваный край смотрелся бы как помеха.
                let sheet = dot.flags & flag::MELT != 0;
                key(dot) + (dice.roll() - 0.5) * if sheet { 0.015 } else { loose }
            })
            .collect();
        // Лишние точки ждут все в одном месте, но идут вперемешку с видимыми, а не одним комком.
        let shown = |at: &usize| side.dots[*at].flags & flag::MUTE == 0;
        let visible: Vec<usize> = (0..keys.len()).filter(shown).collect();
        if !visible.is_empty() {
            for at in (0..keys.len()).filter(|at| !shown(at)) {
                keys[at] = keys[visible[dice.below(visible.len())]];
            }
        }
        Ranked::new(&keys)
    };
    let leaving = order(from, &|dot| leave(seen_at(dot, from.setting)), 0.5);
    let coming = order(
        to,
        &|dot| arrive(seen_at(dot, to.setting)) + to.late(dot),
        0.12,
    );

    let count = from.dots.len().min(to.dots.len());
    let mut dots = from.dots.to_vec();
    for (rank, (&slot, &dot)) in leaving.order.iter().zip(&coming.order).enumerate() {
        dots[slot as usize] = Dot {
            order: rank as f32 / count.max(1) as f32,
            ..to.dots[dot as usize]
        };
    }

    let map = |side: &Side, ranked: &Ranked, key: &dyn Fn([f32; 2]) -> f32| {
        let window = side.form.sheet()?;
        let cells = (0..MAP[0] * MAP[1]).map(|i| {
            let x = window.x + ((i % MAP[0]) as f32 + 0.5) / MAP[0] as f32 * window.w;
            let y = window.y + ((i / MAP[0]) as f32 + 0.5) / MAP[1] as f32 * window.h;
            (ranked.share_before(key([x, y])) * 255.0) as u8
        });
        Some(cells.collect())
    };
    let paper = Dot {
        part: PAPER,
        ..Dot::default()
    };

    // Поток выгибается вверх: так полёт не цепляет то, что стоит между фигурами.
    let side = [-way[1], way[0]];
    let up = if side[1] < 0.0 { 1.0 } else { -1.0 };
    let long = if on_spot { reach_from * 1.2 } else { far };
    let bow = up * manner.arc * long;
    let bend = |middle: [f32; 2], reach: f32, toward: f32, bow: f32| {
        let along = toward * (reach * 0.75).min(long * 0.4);
        [
            middle[0] + way[0] * along + side[0] * bow,
            middle[1] + way[1] * along + side[1] * bow,
            60.0,
            manner.thick,
        ]
    };
    Pour {
        dots,
        bend: [
            bend(start, reach_from, 1.0, bow),
            bend(end, reach_to, -1.0, bow * 0.7),
        ],
        hub: [
            [start[0], start[1], 0.0, manner.squeeze[0]],
            [end[0], end[1], 0.0, manner.squeeze[1]],
        ],
        leaving: map(from, &leaving, &leave),
        coming: map(to, &coming, &|at| arrive(at) + to.late(&paper)),
        manner,
    }
}

/// Точки, которые не держат саму фигуру: её лист и лишние. Только они и летят, пока фигура стоит.
pub fn loose(dots: &[Dot]) -> Vec<u32> {
    let slots = (0..).zip(dots);
    let free = slots.filter(|(_, dot)| dot.part == PAPER || dot.flags & flag::MUTE != 0);
    free.map(|(slot, _)| slot).collect()
}

/// Такая очередь подошла давно: точка сразу на месте.
const AT_ONCE: f32 = -1000.0;

impl Pour {
    /// Поток от `from` к `to`, в котором изгибы и середины уже известны, а точек ещё нет.
    pub(crate) fn between(from: [f32; 2], to: [f32; 2], manner: Manner) -> Self {
        let gap = [to[0] - from[0], to[1] - from[1]];
        let far = gap[0].hypot(gap[1]).max(1.0);
        // Вбок от пути, но всегда вверх: снизу стоит то, что уже собрано.
        let side = [gap[1] / far, -gap[0] / far];
        let up = if side[1] > 0.0 { -1.0 } else { 1.0 };
        let bow = side.map(|v| v * up * manner.arc * far);
        let bend = |at: [f32; 2], along: f32, bowed: f32| {
            let [x, y] = [0, 1].map(|i| at[i] + gap[i] * along + bow[i] * bowed);
            // Поток идёт чуть ближе к зрителю, чем то, что уже стоит.
            let near = if manner.arc > 0.0 { 30.0 } else { 0.0 };
            [x, y, near, manner.thick]
        };
        Self {
            dots: Vec::new(),
            bend: [bend(from, 0.22, 1.0), bend(to, -0.18, 0.7)],
            hub: [
                [from[0], from[1], 0.0, manner.squeeze[0]],
                [to[0], to[1], 0.0, manner.squeeze[1]],
            ],
            leaving: None,
            coming: None,
            manner,
        }
    }

    /// Перелились только точки `loose`; остальные из `all` стоят на местах и перемены не замечают.
    pub(crate) fn among(mut self, all: &[Dot], loose: &[u32]) -> Self {
        let order = AT_ONCE;
        let mut dots: Vec<Dot> = all.iter().map(|dot| Dot { order, ..*dot }).collect();
        for (slot, dot) in loose.iter().zip(self.dots) {
            dots[*slot as usize] = dot;
        }
        self.dots = dots;
        self
    }
}

/// Рядом с фигурой, которая стоит, появляется лист, сменяется или уходит. Летят только точки
/// `slots`, а в `to` лежат их новые места, по одному на каждую.
pub fn pour_sheet(from: &Side, to: &Side, slots: &[u32], manner: Manner, seed: u64) -> Pour {
    let own: Vec<Dot> = slots.iter().map(|slot| from.dots[*slot as usize]).collect();
    // Сам лист или то место, где его точки ждут внутри фигуры.
    let place = |form: &Form, dots: &[Dot], setting: &Setting| {
        if let Some(window) = form.sheet() {
            return Form::Page { window };
        }
        let few = dots.iter().step_by(dots.len() / 400 + 1);
        let (count, sum) = few.fold((0.0, [0.0; 2]), |(count, [x, y]), dot| {
            let at = seen_at(dot, setting);
            (count + 1.0, [x + at[0], y + at[1]])
        });
        Form::Away {
            at: sum.map(|v| v / f32::max(count, 1.0)),
        }
    };
    let (was, is) = (
        place(from.form, &own, from.setting),
        place(to.form, to.dots, to.setting),
    );
    let side = |dots, form, setting| Side {
        dots,
        form,
        setting,
    };
    let (from_own, to_own) = (
        side(&own, &was, from.setting),
        side(to.dots, &is, to.setting),
    );
    pour(&from_own, &to_own, manner, seed).among(from.dots, slots)
}

/// Столько секунд назад «пришли» прежние буквы дописанного листа: они уже стоят целиком.
pub const LONG_AGO: f32 = 1.0;

/// Дописать лист размером `size`. Прежние буквы стоят, а новые слова набираются из точек самого
/// листа в том порядке, в каком их читают. Остальные точки уже растворились в листе, и переставить
/// их можно незаметно. `is_new` отвечает, новая ли буква в этом месте листа. Из всех точек листу
/// принадлежат `own`, а фигура, если она рядом, стоит.
pub fn write(
    all: &[Dot],
    own: &[u32],
    to: &[Dot],
    size: [f32; 2],
    is_new: impl Fn(f32, f32) -> bool,
) -> Pour {
    /// Высота строки: ею меряется путь взгляда.
    const LINE: f32 = 21.0;

    let from: Vec<Dot> = own.iter().map(|slot| all[*slot as usize]).collect();
    let [wide, high] = size;
    let at = |dot: &Dot| [dot.pos[0] + wide / 2.0, high / 2.0 - dot.pos[1]];
    let is_letter = |dot: &Dot| dot.flags & flag::LETTER != 0;
    let (mut new, rest): (Vec<&Dot>, Vec<&Dot>) = to.iter().partition(|dot| {
        let [x, y] = at(dot);
        is_letter(dot) && is_new(x, y)
    });

    // Новые буквы поднимаются от нижнего края листа, каждая почти прямо под своим местом.
    let depth = |slot: &u32| {
        let dot = &from[*slot as usize];
        if is_letter(dot) { f32::MAX } else { dot.pos[1] }
    };
    let mut slots: Vec<u32> = (0..from.len() as u32).collect();
    slots.sort_unstable_by(|a, b| depth(a).total_cmp(&depth(b)));
    new.truncate(slots.len());
    let (rising, still) = slots.split_at_mut(new.len());
    let across = |slot: &u32| from[*slot as usize].pos[0];
    rising.sort_unstable_by(|a, b| across(a).total_cmp(&across(b)));
    new.sort_unstable_by(|a, b| a.pos[0].total_cmp(&b.pos[0]));

    let read = |dot: &Dot| {
        let [x, y] = at(dot);
        y / LINE + x / wide.max(1.0)
    };
    let (first, last) = new
        .iter()
        .map(|dot| read(dot))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, top), key| {
            (low.min(key), top.max(key))
        });
    let lines = (last - first).max(0.1);
    let manner = Manner {
        spread: (0.2 + 0.1 * lines).min(0.9),
        flight: 0.42,
        swirl: 5.0,
        arc: 0.0,
        squeeze: [1.0, 1.0],
        thick: 12.0,
        drop: 0.18,
        stays: false,
    };

    let cell = |dot: &Dot| {
        let [x, y] = at(dot);
        let [across, down] = MAP;
        let column = (x / wide.max(1.0) * across as f32) as usize;
        let row = (y / high.max(1.0) * down as f32) as usize;
        row.min(down - 1) * across + column.min(across - 1)
    };
    let mut map = vec![0; MAP[0] * MAP[1]];
    let mut dots = from.clone();
    for (slot, dot) in rising.iter().zip(&new) {
        let order = (read(dot) - first) / lines;
        dots[*slot as usize] = Dot { order, ..**dot };
        let when = (LONG_AGO + order * manner.spread) / (LONG_AGO + manner.spread);
        let place = &mut map[cell(dot)];
        *place = (when * 255.0).max(f32::from(*place)) as u8;
    }
    for (slot, dot) in still.iter().zip(rest) {
        dots[*slot as usize] = Dot {
            order: AT_ONCE,
            ..*dot
        };
        // Прежняя буква не гаснет ради новой соседки.
        if is_letter(dot) {
            map[cell(dot)] = 0;
        }
    }
    Pour {
        dots,
        // Сжатия нет: каждая точка приподнимается со своего места и садится на своё.
        bend: [
            [0.0, -26.0, 46.0, manner.thick],
            [0.0, -14.0, 30.0, manner.thick],
        ],
        hub: [[0.0, 0.0, 0.0, 1.0]; 2],
        leaving: None,
        coming: Some(map),
        manner,
    }
    .among(all, own)
}

/// Точки, расставленные по порядку.
struct Ranked {
    order: Vec<u32>,
    sorted: Vec<f32>,
}

impl Ranked {
    fn new(keys: &[f32]) -> Self {
        let mut order: Vec<u32> = (0..keys.len() as u32).collect();
        order.sort_unstable_by(|&a, &b| keys[a as usize].total_cmp(&keys[b as usize]));
        Self {
            sorted: order.iter().map(|&i| keys[i as usize]).collect(),
            order,
        }
    }

    fn share_before(&self, key: f32) -> f32 {
        let before = self.sorted.partition_point(|&k| k < key);
        before as f32 / self.sorted.len().max(1) as f32
    }
}

/// Пятна без повторов: край растущей фигуры от них живой, а не по линейке.
fn noise(x: f32, y: f32) -> f32 {
    let corner = |a: i32, b: i32| {
        let mut t = a.wrapping_mul(374_761_393) ^ b.wrapping_mul(668_265_263);
        t = (t ^ (t as u32 >> 13) as i32).wrapping_mul(1_274_126_177);
        ((t ^ (t as u32 >> 16) as i32) as u32) as f32 / u32::MAX as f32
    };
    let (a, b) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - a), ease(y - b));
    let (a, b) = (a as i32, b as i32);
    lerp(
        lerp(corner(a, b), corner(a + 1, b), u),
        lerp(corner(a, b + 1), corner(a + 1, b + 1), u),
        v,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::{Mask, page, wave};
    use crate::form::{Rect, waiting};
    use crate::rig::{Age, Senses};

    #[test]
    fn nobody_is_lost_and_the_nearest_leave_first() {
        let total = 3000;
        let wave_form = Form::Wave {
            room: Rect {
                x: 100.0,
                y: 500.0,
                w: 600.0,
                h: 100.0,
            },
        };
        let window = Rect {
            x: 900.0,
            y: 100.0,
            w: 400.0,
            h: 300.0,
        };
        let page_form = Form::Page { window };
        let (mut a, mut b) = (Setting::default(), Setting::default());
        wave_form.settle(Age::default(), Senses::default(), &mut a);
        page_form.settle(Age::default(), Senses::default(), &mut b);
        let (from, to) = (
            wave(total),
            page(total, [400.0, 300.0], 20.0, &Mask::default()),
        );
        let sides = (
            Side {
                dots: &from,
                form: &wave_form,
                setting: &a,
            },
            Side {
                dots: &to,
                form: &page_form,
                setting: &b,
            },
        );
        let done = pour(&sides.0, &sides.1, Manner::default(), 1);

        // Те же точки листа, ни одной потерянной и ни одной двойной.
        let place = |d: &Dot| (d.pos[0].to_bits(), d.pos[1].to_bits());
        let mut before: Vec<_> = to.iter().map(place).collect();
        let mut after: Vec<_> = done.dots.iter().map(place).collect();
        before.sort_unstable();
        after.sort_unstable();
        assert_eq!(before, after);

        // Лист справа, поэтому правый край волны трогается раньше левого.
        let mean = |left: bool| {
            let pairs = from.iter().zip(&done.dots);
            let orders: Vec<f32> = pairs
                .filter(|(was, _)| (was.pos[0] < 0.0) == left)
                .map(|(_, now)| now.order)
                .collect();
            orders.iter().sum::<f32>() / orders.len() as f32
        };
        assert!(mean(false) + 0.2 < mean(true));

        // Карта порядка есть только у листа и покрывает весь промежуток.
        assert!(done.leaving.is_none());
        let map = done.coming.unwrap_or_default();
        assert_eq!(map.len(), MAP[0] * MAP[1]);
        assert!(map.iter().any(|v| *v < 20) && map.iter().any(|v| *v > 235));
    }

    #[test]
    fn standing_still_is_not_a_division_by_zero() {
        let form = Form::Away { at: [50.0, 50.0] };
        let dots = waiting(100);
        let setting = Setting::default();
        let side = || Side {
            dots: &dots,
            form: &form,
            setting: &setting,
        };
        let done = pour(&side(), &side(), Manner::default(), 2);
        assert!(
            done.bend
                .iter()
                .chain(&done.hub)
                .flatten()
                .all(|v| v.is_finite())
        );
    }
}
