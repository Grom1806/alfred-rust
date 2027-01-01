//! Облако: точки, из которых собрано всё. Каждая точка помнит место на своей части, куда смотрит
//! поверхность под ней, цвет и размер; где она окажется на экране, решает видеокарта.

mod letters;
mod light;
mod places;
mod scatter;
mod sculpt;
mod share;
mod sieve;

pub use letters::letters;
pub use places::match_places;
pub use scatter::{Mask, page, painted, rope, wave};
pub use sculpt::{Sculpture, enough, sculpt, sculpt_from, sculpt_part, stash};
pub use share::Halt;

use crate::math::V3;
use crate::scene::MAX_PARTS;

/// Часть, на которой всегда лежит чистый лист. Фигура с листом рядом занимает остальные.
pub const PAPER: u8 = (MAX_PARTS - 1) as u8;

/// Скругление чистого листа.
pub const ROUND: f32 = 22.0;

/// Точка в том виде, в каком её читает видеокарта: 28 байт, порядок полей повторён в шейдере.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dot {
    /// Место на части; у волны и обхвата вместо места параметры поверхности.
    pub pos: V3,
    /// Когда точка трогается в путь, от 0 до 1.
    pub order: f32,
    /// Куда смотрит поверхность, в долях 127.
    pub normal: [i8; 3],
    /// Сколько света доходит сюда между соседними частями, в долях 127.
    pub open: i8,
    /// Цвет поверхности.
    pub ink: [u8; 3],
    /// Шаг между точками, в шестнадцатых долях от [`WIDEST_GAP`].
    pub gap: u8,
    /// Номер части.
    pub part: u8,
    /// Род точки, см. [`Kind`].
    pub kind: u8,
    /// Шаг рисунка: насколько крупной может стать тёмная точка.
    pub mark: u8,
    /// Признаки, см. [`flag`].
    pub flags: u8,
}

/// Самый большой шаг, который помещается в байт.
pub const WIDEST_GAP: f32 = 16.0;

/// Как считать место точки.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Лежит на части фигуры или на листе.
    Solid = 0,
    /// Звуковая волна.
    Wave = 1,
    /// Обхват настоящего окна.
    Rope = 2,
}

/// Признаки точки. Это биты, а не перечисление: у буквы на листе их сразу два.
pub mod flag {
    /// Поверхность видна с обеих сторон.
    pub const TWO: u8 = 1;
    /// Чистая поверхность без тёмных точек.
    pub const PLAIN: u8 = 2;
    /// Только сама точка своего цвета: буквы.
    pub const LETTER: u8 = 4;
    /// Растворяется, когда лист сомкнулся.
    pub const MELT: u8 = 8;
    /// Лишняя: стоит вместе с другой и не видна.
    pub const MUTE: u8 = 16;
    /// Стекло: поверхности нет, видны только редкие точки, гуще к краю.
    pub const GLASS: u8 = 32;
    /// Мягкая кожа, рисунок едва заметен.
    pub const SOFT: u8 = 64;
}

/// Шаг в байт.
pub(crate) fn gap_byte(gap: f32) -> u8 {
    (gap * 255.0 / WIDEST_GAP).clamp(1.0, 255.0) as u8
}

/// Шаг в байт для точек, из которых сложена поверхность: не мельче настоящего. У мелкого шага
/// отброшенная доля байта убавляла точку на пятую часть, и между соседками видно было фон.
pub(crate) fn covering_byte(gap: f32) -> u8 {
    (gap * 255.0 / WIDEST_GAP).ceil().clamp(1.0, 255.0) as u8
}

/// Направление в байты.
pub(crate) fn normal_bytes(n: V3) -> [i8; 3] {
    n.map(|v| (v.clamp(-1.0, 1.0) * 127.0) as i8)
}
