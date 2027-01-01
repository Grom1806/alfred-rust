//! Силуэт человека из точек: у каждого данного в нём своя часть.
//!
//! Лицо это имя, волосы фамилия, шея телефон, вырез кофты почта, сердце день рождения. Адрес лежит на
//! плечах полосами, от улицы до страны.

use super::FIELDS;
use crate::kit::{Rect, Ui, ease, mix, rest, smooth, spread};

const WIDE: usize = 33;
const HIGH: usize = 38;

/// Цифра это номер поля в [`super::ORDER`].
const MAP: [&[u8; WIDE]; HIGH] = [
    b"...............111...............",
    b".............1111111.............",
    b"............111111111............",
    b"...........11111111111...........",
    b"...........11111111111...........",
    b"..........1111111111111..........",
    b"..........1110000001111..........",
    b"..........1000000000011..........",
    b".........000000000000000.........",
    b".........000000000000000.........",
    b".........000000000000000.........",
    b".........000000000000000.........",
    b"..........0000000000000..........",
    b"...........00000000000...........",
    b"...........00000000000...........",
    b"............000000000............",
    b".............0000000.............",
    b".............7000007.............",
    b".............7777777.............",
    b".............7777777.............",
    b".............7777777.............",
    b"............777777777............",
    b"...........27777777772...........",
    b".......2222888888888882222.......",
    b".....22222228888888882222222.....",
    b"..22222222233888888833222222222..",
    b".2222223333333888883339939922222.",
    b"223333333333333888333999999933322",
    b"233333333333444484444999999933332",
    b"333333344444444444444499999333333",
    b"333444444444444444444449994444333",
    b"344444444444555555555444944444443",
    b"444444455555555555555555554444444",
    b"444555555555555555555555555555444",
    b"455555555555566666665555555555554",
    b"555555566666666666666666665555555",
    b"555666666666666666666666666666555",
    b"566666666666666666666666666666665",
];

/// Что сейчас с одной частью; всё от 0 до 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Glow {
    /// Записано.
    pub(super) lit: f32,
    /// Пишется прямо сейчас.
    pub(super) live: f32,
    /// Под рукой: здесь или у поля.
    pub(super) near: f32,
}

/// Где стоит силуэт.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Figure {
    /// Середина левой верхней точки сетки.
    at: [f32; 2],
    step: f32,
}

impl Figure {
    /// Самый большой, какой встанет в это место; ногами на нижний край.
    pub(super) fn fit(place: Rect) -> Self {
        let step = (place.w / WIDE as f32).min(place.h / HIGH as f32);
        let x = place.center()[0] - (WIDE - 1) as f32 / 2.0 * step;
        let y = place.bottom() - (HIGH as f32 - 0.5) * step;
        Self { at: [x, y], step }
    }

    /// Место, которое он занимает.
    pub(super) fn place(&self) -> Rect {
        let half = self.step / 2.0;
        Rect::new(
            self.at[0] - half,
            self.at[1] - half,
            WIDE as f32 * self.step,
            HIGH as f32 * self.step,
        )
    }

    /// Номер поля, чья часть здесь.
    pub(super) fn part_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        let column = ((x - self.at[0]) / self.step).round();
        let row = ((y - self.at[1]) / self.step).round();
        if column < 0.0 || row < 0.0 {
            return None;
        }
        part_of(column as usize, row as usize)
    }

    /// Нарисовать; `age`: сколько секунд назад его увидели впервые.
    pub(super) fn draw(&self, ui: &mut Ui<'_>, glow: &[Glow; FIELDS], age: f32) {
        const ARRIVE: f32 = 0.35;
        let age = if ui.may_move() { age } else { f32::MAX };
        if age < ARRIVE * 2.0 {
            ui.stay_awake();
        }
        let hearts = hearts();
        let look = ui.look;
        for row in 0..HIGH {
            for column in 0..WIDE {
                let Some(part) = part_of(column, row) else {
                    continue;
                };
                let (Some(glow), Some(heart)) = (glow.get(part), hearts.get(part)) else {
                    continue;
                };
                let n = row * WIDE + column;
                // Части темнеют от своей середины к краям, а красным загораются вразброс.
                let far = (column as f32 - heart.at[0]).hypot(row as f32 - heart.at[1]) / heart.far;
                let lit = spread(0.0, 1.0, glow.lit * 1.6 - far * 0.6);
                let live = spread(0.0, 0.12, glow.live * 1.12 - rest(n));
                let ink = look.pale.mix(look.ink, lit).mix(look.live, live);
                let late = (1.0 - row as f32 / HIGH as f32) * ARRIVE;
                let come = ease((age - late) / ARRIVE);
                let r = self.step * mix(0.385, 0.47, smooth(glow.near)) * come;
                ui.dot(self.spot(column as f32, row as f32), r, ink);
            }
        }
    }

    /// Бледная сетка, на которой он стоит: видна вокруг него и тает к краям этого места.
    pub(super) fn draw_grid(&self, ui: &mut Ui<'_>, place: Rect, age: f32) {
        let come = if ui.may_move() { ease(age / 0.5) } else { 1.0 };
        // В мелком силуэте такая сетка слилась бы в серое пятно.
        let every = if self.step < 8.0 { 2 } else { 1 };
        let step = self.step * every as f32;
        let ink = ui.look.line;
        let middle = self.place().center();
        let from = |edge: f32, at: f32| -((at - edge) / step).floor() as i32;
        let to = |edge: f32, at: f32| ((edge - at) / step).floor() as i32;
        for row in from(place.y, self.at[1])..=to(place.bottom(), self.at[1]) {
            for column in from(place.x, self.at[0])..=to(place.right(), self.at[0]) {
                let (across, down) = (column * every, row * every);
                let taken = usize::try_from(across).ok().zip(usize::try_from(down).ok());
                if taken.is_some_and(|(column, row)| part_of(column, row).is_some()) {
                    continue;
                }
                let spot = self.spot(across as f32, down as f32);
                let far = ((spot[0] - middle[0]) / place.w).hypot((spot[1] - middle[1]) / place.h);
                let r = 0.95 * come * (1.0 - spread(0.3, 0.62, far));
                ui.dot(spot, r, ink);
            }
        }
    }

    fn spot(&self, column: f32, row: f32) -> [f32; 2] {
        [
            self.at[0] + column * self.step,
            self.at[1] + row * self.step,
        ]
    }
}

fn part_of(column: usize, row: usize) -> Option<usize> {
    let sign = *MAP.get(row)?.get(column)?;
    sign.checked_sub(b'0')
        .map(usize::from)
        .filter(|n| *n < FIELDS)
}

/// Середина части и расстояние от неё до самой дальней точки.
#[derive(Clone, Copy, Default)]
struct Heart {
    at: [f32; 2],
    far: f32,
}

fn hearts() -> [Heart; FIELDS] {
    let cells = || {
        (0..HIGH * WIDE).filter_map(|n| {
            let (column, row) = (n % WIDE, n / WIDE);
            part_of(column, row).map(|part| (part, [column as f32, row as f32]))
        })
    };
    let mut made = [Heart::default(); FIELDS];
    let mut count = [0.0; FIELDS];
    for (part, at) in cells() {
        if let (Some(heart), Some(count)) = (made.get_mut(part), count.get_mut(part)) {
            *count += 1.0;
            heart.at[0] += (at[0] - heart.at[0]) / *count;
            heart.at[1] += (at[1] - heart.at[1]) / *count;
        }
    }
    for (part, at) in cells() {
        if let Some(heart) = made.get_mut(part) {
            let far = (at[0] - heart.at[0]).hypot(at[1] - heart.at[1]);
            heart.far = heart.far.max(far).max(1.0);
        }
    }
    made
}

/// Маленький силуэт для строки с названием. `share`: какая доля данных уже записана.
pub(super) fn sign(ui: &mut Ui<'_>, [x, y]: [f32; 2], share: f32) {
    const SIGN: [&[u8; 9]; 9] = [
        b"...###...",
        b"..#####..",
        b"..#####..",
        b"..#####..",
        b"...###...",
        b".#######.",
        b"#########",
        b"######o##",
        b"#########",
    ];
    const STEP: f32 = 2.45;
    let ink = ui.look.pale.mix(ui.look.ink, share);
    let live = ui.look.live;
    for (row, line) in SIGN.iter().enumerate() {
        for (column, sign) in line.iter().enumerate() {
            let at = [
                x + (column as f32 - 4.0) * STEP,
                y + (row as f32 - 4.0) * STEP,
            ];
            match sign {
                b'#' => ui.dot(at, 1.05, ink),
                b'o' => ui.dot(at, 1.35, live),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_has_its_part_and_a_hand_finds_it() {
        let figure = Figure::fit(Rect::new(10.0, 20.0, 330.0, 500.0));
        let mut seen = [0; FIELDS];
        for row in 0..HIGH {
            for column in 0..WIDE {
                let under = figure.part_at(figure.spot(column as f32, row as f32));
                assert_eq!(under, part_of(column, row));
                if let Some(count) = under.and_then(|part| seen.get_mut(part)) {
                    *count += 1;
                }
            }
        }
        // В самую маленькую часть всё ещё можно попасть.
        assert!(seen.iter().all(|count| *count > 20), "{seen:?}");
        assert_eq!(figure.part_at([10.5, 20.0]), None);
        assert_eq!(figure.part_at([-500.0, 900.0]), None);
        assert!((figure.place().bottom() - 520.0).abs() < 0.01);
    }
}
