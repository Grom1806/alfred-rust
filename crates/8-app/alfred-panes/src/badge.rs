//! Значок окна на панели задач: тот же знак из точек, что в строке с названием, на листе того же цвета.
//! Без него Windows ставит всем окнам Альфреда одну безымянную картинку.

use crate::kit::{Dot, Ink};

/// Какую часть стороны занимает знак от середины до своего края.
const REACH: f32 = 0.35;

/// Нарисовать значок. Ответ: точки экрана строками сверху вниз, синий первым.
pub fn badge(side: u32, dots: &[Dot], paper: Ink) -> Vec<u8> {
    let half = side as f32 / 2.0;
    let far = |dot: &Dot| dot.at[0].abs().max(dot.at[1].abs()) + dot.r;
    let grow = side as f32 * REACH / dots.iter().map(far).fold(1.0, f32::max);
    let mut made = Vec::with_capacity(side as usize * side as usize * 4);
    for y in 0..side {
        for x in 0..side {
            let at = [x, y].map(|step| step as f32 + 0.5 - half);
            let over = |ink: Ink, dot: &Dot| {
                let away = (at[0] - dot.at[0] * grow).hypot(at[1] - dot.at[1] * grow);
                ink.mix(dot.ink, dot.r * grow - away + 0.5)
            };
            let [r, g, b, _] = dots.iter().fold(paper, over).0;
            made.extend([b, g, r, (sheet(at, half) * 255.0).round() as u8]);
        }
    }
    made
}

/// Насколько это место внутри листа с круглыми углами: от нуля до единицы.
fn sheet(at: [f32; 2], half: f32) -> f32 {
    let round = half * 0.5;
    let [x, y] = at.map(|side| (side.abs() - (half - round - 0.5)).max(0.0));
    (round - x.hypot(y) + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_stands_in_the_middle_of_a_round_sheet() {
        let (ink, paper) = (Ink::hex(0x10_31_2A), Ink::hex(0xF4_FA_F6));
        let dots = [[-8.0, 0.0], [8.0, 0.0]].map(|at| Dot { at, r: 1.5, ink });
        let made = badge(48, &dots, paper);
        let at = |x: usize, y: usize| made.get((y * 48 + x) * 4..).unwrap()[..4].to_vec();
        assert_eq!(at(24, 24), [0xF6, 0xFA, 0xF4, 255]);
        // Левая точка знака: восемь девятых с половиной от его края, а край на трети листа.
        assert_eq!(at(9, 24), [0x2A, 0x31, 0x10, 255]);
        assert_eq!(at(0, 0)[3], 0);
    }
}
