//! Крупная надпись из точек: светлые буквы с тёмной кромкой, поэтому они читаются на любом столе.

use super::{Dot, Mask, flag, gap_byte, normal_bytes};
use crate::dice::Dice;
use crate::form::BIG;

/// Непрозрачнее этого точка картинки принадлежит букве.
const INKED: u8 = 128;

/// Буквы с картинки `mask` из `count` точек, в том порядке, в каком их читают. Середина низа
/// картинки стоит в начале координат.
pub fn letters(mask: &Mask, count: usize, seed: u64) -> Vec<Dot> {
    /// Какая доля точек идёт на лицо букв, остальные держат кромку.
    const FACE: f32 = 0.62;
    /// Кромка торчит из-за буквы на столько единиц Windows.
    const EDGE: f32 = 2.4;
    /// Насколько рваный у надписи край, пока она пишется.
    const RAGGED: f32 = 14.0;

    let [wide, high] = mask.size;
    let inked = |x: i32, y: i32| {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return false;
        };
        x < wide && y < high && mask.pixels[y * wide + x][3] >= INKED
    };
    let (mut face, mut rim) = (Vec::new(), Vec::new());
    for (x, y) in (0..high as i32).flat_map(|y| (0..wide as i32).map(move |x| (x, y))) {
        if !inked(x, y) {
            continue;
        }
        face.push([x as f32, y as f32]);
        let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        if sides.iter().any(|(dx, dy)| !inked(x + dx, y + dy)) {
            let around = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy)));
            let empty = around.filter(|(dx, dy)| !inked(x + dx, y + dy));
            let out = empty.fold([0.0_f32; 2], |[a, b], (dx, dy)| {
                [a + dx as f32, b + dy as f32]
            });
            let long = out[0].hypot(out[1]).max(1.0);
            rim.push(([x as f32, y as f32], out.map(|v| v / long)));
        }
    }
    if face.is_empty() || rim.is_empty() || count == 0 {
        return Vec::new();
    }

    let scale = mask.scale.max(0.01);
    let on_face = (count as f32 * FACE) as usize;
    let area = face.len() as f32 / (scale * scale);
    let gap = (0.66 * area / on_face.max(1) as f32).sqrt() * 1.25;
    let mut dice = Dice::new(seed ^ 0xB16);
    let mut dots: Vec<(f32, Dot)> = (0..count)
        .map(|i| {
            let lights = i < on_face;
            let (at, z) = if lights {
                let [x, y] = face[dice.below(face.len())];
                ([(x + dice.roll()) / scale, (y + dice.roll()) / scale], 2.4)
            } else {
                let ([x, y], out) = rim[dice.below(rim.len())];
                let far = dice.roll() * EDGE;
                let at = [(x + 0.5) / scale, (y + 0.5) / scale];
                ([at[0] + out[0] * far, at[1] + out[1] * far], -1.5)
            };
            let size = gap_byte(if lights { gap.max(0.8) } else { gap.max(1.0) });
            let [wide, high] = mask.size.map(|side| side as f32 / scale);
            let dot = Dot {
                pos: [at[0] - wide / 2.0, high - at[1], z],
                normal: normal_bytes([0.0, 0.0, 1.0]),
                open: 127,
                ink: if lights {
                    [244, 250, 246]
                } else {
                    [16, 49, 42]
                },
                gap: size,
                mark: size,
                part: BIG,
                flags: flag::PLAIN,
                ..Dot::default()
            };
            (at[0] + dice.roll() * RAGGED, dot)
        })
        .collect();
    dots.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let written = dots.into_iter().enumerate();
    written
        .map(|(rank, (_, dot))| Dot {
            order: rank as f32 / count as f32,
            ..dot
        })
        .collect()
}
