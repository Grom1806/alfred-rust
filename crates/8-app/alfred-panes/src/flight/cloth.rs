//! Лист, на который садятся точки: клетки, их краски и очередь.

use super::road::{Road, noise};
use super::{Picture, plain};
use crate::kit::{Ink, rest};

/// Больше точек в полёте не бывает.
const MOST: f32 = 16_000.0;
/// Мельче этого шаг сетки не нужен, в единицах Windows: точек станет больше, а виднее не станет.
const FINEST: f32 = 4.4;

/// Лист, на который садятся точки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloth {
    /// Левый верхний угол от угла слоя.
    pub corner: [f32; 2],
    /// Размер в точках экрана.
    pub room: [f32; 2],
    /// Размер клетки: они почти квадратные и ложатся на лист без остатка.
    pub cell: [f32; 2],
    /// Клеток поперёк и вниз.
    pub count: [u32; 2],
}

impl Cloth {
    /// Разбить лист на клетки.
    pub(super) fn new(corner: [f32; 2], size: [u32; 2], scale: f32) -> Self {
        let room = size.map(|side| side.max(1) as f32);
        let step = (room[0] * room[1] / MOST).sqrt().max(FINEST * scale);
        let count = room.map(|side| (side / step).floor().max(1.0));
        Self {
            corner,
            room,
            cell: [room[0] / count[0], room[1] / count[1]],
            count: count.map(|n| n as u32),
        }
    }

    /// Сколько всего клеток.
    pub(super) fn len(&self) -> usize {
        self.count[0] as usize * self.count[1] as usize
    }

    /// Середина клетки: они идут строками, слева направо.
    pub(super) fn place(&self, n: usize) -> [f32; 2] {
        let wide = self.count[0] as usize;
        [
            self.corner[0] + ((n % wide) as f32 + 0.5) * self.cell[0],
            self.corner[1] + ((n / wide) as f32 + 0.5) * self.cell[1],
        ]
    }

    pub(super) fn step(&self) -> f32 {
        self.cell[0].max(self.cell[1])
    }

    /// Круг такого радиуса закрывает свою клетку до углов вместе со сглаженным краем.
    pub(super) fn whole(&self) -> f32 {
        self.cell[0].hypot(self.cell[1]) / 2.0 + 0.75
    }
}

/// Краска каждой клетки. Буква занимает в ней малую часть, и простая середина вышла бы бледной,
/// поэтому то, что отличается от листа, весит больше.
pub(super) fn colors(picture: Picture<'_>, cloth: &Cloth, paper: Ink) -> Vec<[f32; 3]> {
    let [wide, high] = picture.size.map(|side| side.max(1) as usize);
    let [across, down] = cloth.count.map(|n| n as usize);
    let paper = plain(paper);
    let mut sums = vec![[0.0_f32; 4]; cloth.len()];
    for (y, row) in picture.pixels.chunks_exact(wide * 4).enumerate().take(high) {
        let line = y * down / high * across;
        for (x, dot) in row.as_chunks::<4>().0.iter().enumerate() {
            let Some(sum) = sums.get_mut(line + x * across / wide) else {
                continue;
            };
            let own = [dot[2], dot[1], dot[0]].map(f32::from);
            let apart = (0..3).map(|k| (own[k] - paper[k]).abs()).sum::<f32>();
            let weight = 1.0 + apart * apart * 0.02;
            for k in 0..3 {
                sum[k] += own[k] * weight;
            }
            sum[3] += weight;
        }
    }
    sums.into_iter()
        .map(|[r, g, b, all]| {
            if all > 0.0 {
                [r, g, b].map(|v| v / all)
            } else {
                paper
            }
        })
        .collect()
}

/// Очередь каждой точки, от 0 до 1. Лист растёт от края, ближнего к знаку, но не ровной чертой:
/// где-то точки садятся раньше, и промежутки потом затягиваются.
pub(super) fn ranks(cloth: &Cloth, road: &Road, scale: f32) -> Vec<f32> {
    let door = [0, 1].map(|n| {
        let edge = cloth.corner[n];
        road.sign.at[n].clamp(edge, edge + cloth.room[n])
    });
    let whole = cloth.room[0].hypot(cloth.room[1]);
    let mut order: Vec<(f32, u32)> = (0..cloth.len())
        .map(|n| {
            let at = cloth.place(n);
            let near = (at[0] - door[0]).hypot(at[1] - door[1]) / whole;
            let [x, y] = at.map(|v| v * 0.011 / scale);
            let rough = (noise(x + 3.0, y) - 0.5) * 0.42 + (rest(n * 7 + 1) - 0.5) * 0.05;
            (near + rough, n as u32)
        })
        .collect();
    order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let last = order.len().saturating_sub(1).max(1) as f32;
    let mut ranks = vec![0.0; order.len()];
    for (rank, (_, n)) in order.into_iter().enumerate() {
        if let Some(own) = ranks.get_mut(n as usize) {
            *own = rank as f32 / last;
        }
    }
    ranks
}
