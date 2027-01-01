//! Сито: оставляет точки не ближе положенного шага друг к другу. От этого поверхность покрыта
//! ровно и без сетки, как песком.

use crate::math::{V3, dot, sub};

const NONE: u32 = u32::MAX;
const BUCKETS: usize = 1 << 17;

/// Точка-кандидат.
#[derive(Clone, Copy, Debug)]
pub(super) struct Grain {
    pub(super) at: V3,
    /// Во сколько раз мельче соседей она может лежать.
    pub(super) fine: f32,
    /// На каком стекле или на какой строке она лежит, если не на самой части.
    pub(super) apart: Option<u16>,
}

fn bucket([a, b, c]: [i32; 3]) -> usize {
    let mixed =
        a.wrapping_mul(73_856_093) ^ b.wrapping_mul(19_349_663) ^ c.wrapping_mul(83_492_791);
    mixed as usize & (BUCKETS - 1)
}

/// Номера оставшихся точек при шаге `gap`.
pub(super) fn sift(grains: &[Grain], gap: f32) -> Vec<u32> {
    // У тел с `fine` меньше единицы шаг крупнее общего, ячейка растёт под него. Вдвое, не больше:
    // дальше перебор соседей съест всё время.
    let widest = grains.iter().map(|g| 1.0 / g.fine).fold(1.0, f32::max);
    let cell = 1.0 / (gap * f32::min(widest, 2.0));
    let mut head = vec![NONE; BUCKETS];
    let mut next = vec![NONE; grains.len()];
    let mut kept = Vec::new();
    for (i, grain) in grains.iter().enumerate() {
        let home = grain.at.map(|v| (v * cell).floor() as i32);
        if crowded(grains, &head, &next, grain, home, gap) {
            continue;
        }
        let bucket = bucket(home);
        next[i] = head[bucket];
        head[bucket] = i as u32;
        kept.push(i as u32);
    }
    kept
}

/// Тесно ли точке `grain` среди уже оставленных. Точки строки и листа под ней друг другу не мешают:
/// иначе в обоих были бы дырочки.
fn crowded(
    grains: &[Grain],
    head: &[u32],
    next: &[u32],
    grain: &Grain,
    home: [i32; 3],
    gap: f32,
) -> bool {
    let mine = gap / grain.fine;
    for a in -1..=1 {
        for b in -1..=1 {
            for c in -1..=1 {
                let mut other = head[bucket([home[0] + a, home[1] + b, home[2] + c])];
                while other != NONE {
                    let near = &grains[other as usize];
                    let away = sub(near.at, grain.at);
                    // Мелкой и крупной точке хватает среднего шага.
                    if near.apart == grain.apart && dot(away, away) < mine * gap / near.fine {
                        return true;
                    }
                    other = next[other as usize];
                }
            }
        }
    }
    false
}
