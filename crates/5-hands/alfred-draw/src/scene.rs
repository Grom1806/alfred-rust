//! Векторная сцена: холст, фигуры, цвета. Кривые уже разложены в ломаные.

/// Предел размера SVG в байтах: больше мозг не просят и не принимают.
pub const MAX_SVG_BYTES: usize = 48 * 1024;
/// Предел числа фигур в сцене.
pub const MAX_SHAPES: usize = 1500;
/// Предел числа точек всех ломаных сцены после разложения кривых.
pub const MAX_POINTS: usize = 20_000;

/// Точка сцены.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pt {
    /// По горизонтали.
    pub x: f32,
    /// По вертикали, вниз.
    pub y: f32,
}

impl Pt {
    /// Точка.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Цвет RGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Квадрат расстояния до другого цвета с весами глаза (зелёный важнее синего).
    #[must_use]
    pub fn dist2(self, other: Self) -> u32 {
        let d = |a: u8, b: u8| u32::from(a.abs_diff(b));
        let (dr, dg, db) = (d(self.0, other.0), d(self.1, other.1), d(self.2, other.2));
        3 * dr * dr + 4 * dg * dg + 2 * db * db
    }
}

/// Одна ломаная фигуры.
#[derive(Debug, Clone, PartialEq)]
pub struct SubPath {
    /// Вершины по порядку.
    pub pts: Vec<Pt>,
    /// Замкнута ли (последняя вершина соединена с первой).
    pub closed: bool,
}

/// Фигура: одна или несколько ломаных с общей заливкой и обводкой.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Ломаные фигуры (отверстия — дополнительные замкнутые ломаные, правило чёт-нечет).
    pub subs: Vec<SubPath>,
    /// Заливка; `None` — без заливки.
    pub fill: Option<Rgb>,
    /// Обводка; `None` — без обводки.
    pub stroke: Option<Rgb>,
    /// Толщина обводки в единицах сцены.
    pub stroke_w: f32,
}

/// Сцена: холст `w` на `h` и фигуры снизу вверх. Начало координат — левый верхний угол.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Ширина холста.
    pub w: f32,
    /// Высота холста.
    pub h: f32,
    /// Фигуры в порядке рисования.
    pub shapes: Vec<Shape>,
}
