//! Числа из точек. Сменилась цифра, и точки перетекают на новые места; под пальцем расступаются.

use super::alphabet::CAPITALS;
use super::signs::{Board, FINE, LARGE, Sign};
use super::{Id, Ink, Rect, Ui, mix, rest, smooth};

/// Сколько перетекает одна точка.
const FLOW: f64 = 0.34;
/// Насколько позже первой трогается последняя точка знака.
const LAG: f64 = 0.26;

/// Надпись из точек между двумя своими видами.
#[derive(Clone, Debug, Default)]
pub struct Digits {
    text: String,
    size: f32,
    wide: f32,
    grains: Vec<Grain>,
    since: f64,
}

/// Точка знака: откуда идёт и куда.
#[derive(Clone, Copy, Debug)]
struct Grain {
    from: [f32; 3],
    to: [f32; 3],
    lag: f32,
}

/// Знак на своём месте: его точки `x, y, r`.
struct Placed {
    name: char,
    grains: Vec<[f32; 3]>,
}

fn board_of(size: f32) -> &'static Board {
    if size >= 84.0 { &LARGE } else { &FINE }
}

fn sign(board: &'static Board, name: char) -> Option<&'static Sign> {
    let mut signs = board.signs.iter().chain(CAPITALS);
    signs.find(|s| s.name == name)
}

/// Все знаки надписи слева направо и её ширина. `even`: цифры занимают поровну, и число не дрожит,
/// когда меняется.
fn lay(text: &str, size: f32, even: bool) -> (Vec<Placed>, f32) {
    let board = board_of(size);
    let step = board.step * size;
    let digit = ('0'..='9')
        .filter_map(|d| sign(board, d))
        .fold(0.0_f32, |most, s| most.max(s.wide));
    let mut x = 0.0;
    let mut placed = Vec::with_capacity(text.chars().count());
    for name in text.chars() {
        let Some(sign) = sign(board, name) else {
            x += size * 0.4;
            continue;
        };
        let wide = if even && name.is_ascii_digit() {
            digit
        } else {
            sign.wide
        };
        let left = x + ((wide - sign.wide) / 2.0 + sign.left) * size;
        let grains = sign
            .rows
            .iter()
            .enumerate()
            .flat_map(|(row, line)| {
                line.bytes()
                    .enumerate()
                    .filter(|(_, c)| *c == b'#')
                    .map(move |(col, _)| (row, col))
            })
            .map(|(row, col)| {
                [
                    left + col as f32 * step,
                    board.top * size + row as f32 * step,
                    step * 0.46,
                ]
            })
            .collect();
        placed.push(Placed { name, grains });
        x += (wide - 0.02) * size;
    }
    (placed, x.max(0.0))
}

impl Digits {
    /// Сменить надпись. Прежние точки сами находят себе новые места, знак за знаком.
    fn set(&mut self, text: &str, size: f32, now: f64, still: bool) {
        if self.text == text && (self.size - size).abs() < 0.01 {
            return;
        }
        let (old, _) = lay(&self.text, size, true);
        let (new, wide) = lay(text, size, true);
        let first = self.text.is_empty();
        self.grains.clear();
        // Время растёт слева («9:59» и «10:00»), поэтому знаки сравниваются с конца.
        for back in 0..old.len().max(new.len()) {
            let was = old.len().checked_sub(back + 1).and_then(|i| old.get(i));
            let is = new.len().checked_sub(back + 1).and_then(|i| new.get(i));
            let same = was.map(|w| w.name) == is.map(|i| i.name);
            pair(
                &mut self.grains,
                was.map_or(&[], |w| &w.grains),
                is.map_or(&[], |i| &i.grains),
                same,
            );
        }
        text.clone_into(&mut self.text);
        self.size = size;
        self.wide = wide;
        self.since = if still || first {
            f64::NEG_INFINITY
        } else {
            now
        };
    }

    /// Где эти точки стоят сейчас.
    fn at(&self, grain: &Grain, n: usize, now: f64) -> [f32; 3] {
        let k = smooth(((now - self.since - f64::from(grain.lag)) / FLOW) as f32);
        let air = (k * std::f32::consts::PI).sin();
        [
            mix(grain.from[0], grain.to[0], k) + air * (rest(n) - 0.5) * self.size * 0.22,
            mix(grain.from[1], grain.to[1], k) - air * self.size * 0.05,
            mix(grain.from[2], grain.to[2], k),
        ]
    }
}

/// Развести точки одного знака по местам другого.
fn pair(into: &mut Vec<Grain>, was: &[[f32; 3]], is: &[[f32; 3]], same: bool) {
    let count = was.len().max(is.len());
    let pick = |all: &[[f32; 3]], n: usize| all.get(n * all.len() / count.max(1)).copied();
    for n in 0..count {
        let (from, to) = (pick(was, n), pick(is, n));
        let gone = |[x, y, _]: [f32; 3]| [x, y, 0.0];
        let Some((from, to)) = from
            .zip(to)
            .or_else(|| from.map(|f| (f, gone(f))))
            .or_else(|| to.map(|t| (gone(t), t)))
        else {
            continue;
        };
        let lag = if same {
            0.0
        } else {
            (n as f32 / count as f32 * 0.6 + rest(n) * 0.4) * LAG as f32
        };
        into.push(Grain { from, to, lag });
    }
}

/// Точки надписи, которая уже не сменится: `x, y, r` от её левого верхнего угла, и её ширина. Знаки
/// стоят по своей ширине, как в слове. `None`: есть знак, которого на решётке нет, такую надпись
/// надо писать буквами. Самой надписи здесь не остаётся.
pub fn grains(text: &str, size: f32) -> Option<(Vec<[f32; 3]>, f32)> {
    let board = board_of(size);
    let known = |c: char| c == ' ' || sign(board, c).is_some();
    if !text.chars().all(known) {
        return None;
    }
    let (signs, wide) = lay(text, size, false);
    let grains = signs.into_iter().flat_map(|sign| sign.grains).collect();
    Some((grains, wide))
}

impl Ui<'_> {
    /// Ширина такой надписи.
    pub fn digits_wide(&self, text: &str, size: f32) -> f32 {
        lay(text, size * self.look.text, true).1
    }

    /// Надпись из точек, левый верхний угол в `at`; отвечает, сколько места заняла.
    pub fn digits(&mut self, id: Id, at: [f32; 2], text: &str, size: f32, ink: Ink) -> [f32; 2] {
        let size = size * self.look.text;
        let now = self.now();
        let still = !self.may_move();
        let mut digits = self.hands.digits.remove(&id).unwrap_or_default();
        digits.set(text, size, now, still);
        if now - digits.since < FLOW + LAG {
            self.stay_awake();
        }
        let place = Rect::new(at[0], at[1], digits.wide, size * 1.02);
        let finger = self.touch(id, place);
        let reach = size * 0.5;
        for (n, grain) in digits.grains.iter().enumerate() {
            let [x, y, r] = digits.at(grain, n, now);
            let place = self.parted([x + at[0], y + at[1]], reach, finger);
            self.dot(place, r, ink);
        }
        self.hands.digits.insert(id, digits);
        [place.w, place.h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_minute_moves_only_the_digits_that_changed() {
        let mut digits = Digits::default();
        digits.set("0:09", 52.0, 0.0, false);
        digits.set("0:10", 52.0, 1.0, false);
        let far = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.01;
        let moving = digits.grains.iter().filter(|g| far(g.from, g.to)).count();
        assert!(moving > 0 && moving < digits.grains.len());
        // Стоящие цифры не трогаются, а в конце все точки на своих местах.
        let mut grains = digits.grains.iter().enumerate();
        assert!(grains.all(|(n, g)| !far(digits.at(g, n, 3.0), g.to)));
    }

    #[test]
    fn numbers_of_the_same_length_are_equally_wide() {
        let wide = |t| lay(t, 52.0, true).1;
        assert!((wide("1:11") - wide("8:88")).abs() < 0.01);
        assert!(wide("10:00") > wide("9:59"));
    }
}
