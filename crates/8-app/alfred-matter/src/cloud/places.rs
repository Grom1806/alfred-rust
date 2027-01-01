//! Кто куда: стоящие точки находят ближайшие новые места на той же части.

use super::Dot;
use crate::math::{dot, sub};

/// Для каждой точки `stood` номер ближайшего места среди `made`. Место достаётся одной точке, а у
/// кого рядом свободного нет, тот остаётся без него.
pub fn match_places(stood: &[Dot], made: &[Dot]) -> Vec<Option<u32>> {
    /// Клеток в карте; две в одной лишь чуть замедляют поиск.
    const CELLS: usize = 1 << 17;
    /// Дальше стольких клеток место уже не ближнее.
    const NEAR: f32 = 1.5;
    const NOBODY: u32 = u32::MAX;

    let widest = |dots: &[Dot]| dots.iter().map(|dot| dot.gap).max().unwrap_or(1);
    let gap = f32::from(widest(stood).max(widest(made))) * super::WIDEST_GAP / 255.0;
    let cell = (gap * 1.3).max(0.05);
    let cell_of = |at: &Dot| at.pos.map(|v| (v / cell).floor() as i32);
    let index = |part: u8, [x, y, z]: [i32; 3]| {
        let mixed = i32::from(part).wrapping_mul(2_654_435)
            ^ x.wrapping_mul(73_856_093)
            ^ y.wrapping_mul(19_349_663)
            ^ z.wrapping_mul(83_492_791);
        mixed as u32 as usize % CELLS
    };
    // Места одной клетки связаны в цепочку: первое лежит в карте, следующие друг за другом.
    let mut first = vec![NOBODY; CELLS];
    let mut next = vec![NOBODY; made.len()];
    for (number, place) in (0..).zip(made) {
        let cell = &mut first[index(place.part, cell_of(place))];
        next[number as usize] = std::mem::replace(cell, number);
    }

    let mut taken = vec![false; made.len()];
    let find = |own: &Dot| {
        let [x, y, z] = cell_of(own);
        let mut best = None;
        let mut nearest = (cell * NEAR).powi(2);
        for around in 0..27 {
            let shift = [around % 3, around / 3 % 3, around / 9].map(|v| v - 1);
            let at = [x + shift[0], y + shift[1], z + shift[2]];
            let mut number = first[index(own.part, at)];
            while number != NOBODY {
                let place = &made[number as usize];
                let away = sub(place.pos, own.pos);
                let far = dot(away, away);
                if !taken[number as usize] && place.part == own.part && far < nearest {
                    nearest = far;
                    best = Some(number);
                }
                number = next[number as usize];
            }
        }
        if let Some(best) = best {
            taken[best as usize] = true;
        }
        best
    };
    stood.iter().map(find).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_takes_the_nearest_free_place_on_his_own_part() {
        let at = |part: u8, x: f32| Dot {
            pos: [x, 0.0, 0.0],
            part,
            gap: 32,
            ..Dot::default()
        };
        let stood = [at(1, 0.0), at(1, 0.4), at(2, 0.1), at(1, 90.0)];
        let made = [at(1, 0.1), at(2, 0.3), at(1, 1.0)];
        let found = match_places(&stood, &made);
        assert_eq!(found, [Some(0), Some(2), Some(1), None]);
    }
}
