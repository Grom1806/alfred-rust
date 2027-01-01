//! Кадр окна: лист, следы пера и точки. Чистые данные, рисует их `sys`.

use std::rc::Rc;

use super::Rect;

/// Краска: красный, зелёный, синий и плотность.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ink(pub [u8; 4]);

impl Ink {
    /// Плотная краска по записи вида `0x10312A`.
    pub const fn hex(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self([r, g, b, 255])
    }

    /// Та же краска, но прозрачнее.
    #[must_use]
    pub fn faded(self, dense: f32) -> Self {
        let [r, g, b, a] = self.0;
        Self([
            r,
            g,
            b,
            (f32::from(a) * dense.clamp(0.0, 1.0)).round() as u8,
        ])
    }

    /// Краска между двумя.
    #[must_use]
    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mut made = [0; 4];
        for (made, (a, b)) in made.iter_mut().zip(self.0.into_iter().zip(other.0)) {
            *made = (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        }
        Self(made)
    }
}

/// Точка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    /// Середина.
    pub at: [f32; 2],
    /// Радиус.
    pub r: f32,
    /// Чем нарисована.
    pub ink: Ink,
}

/// К какому краю прижаты буквы.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    /// К левому.
    #[default]
    Left,
    /// Посередине.
    Middle,
    /// К правому.
    Right,
}

/// Каким почерком писать.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Высота букв.
    pub size: f32,
    /// Плотнее обычного.
    pub strong: bool,
    /// Сколько строк можно занять; лишнее кончается многоточием. Ноль: сколько нужно.
    pub lines: u8,
    /// К какому краю прижать.
    pub side: Side,
    /// Высота строки в долях высоты букв.
    pub lead: f32,
}

impl Style {
    /// Обычный почерк в одну строку.
    pub const fn new(size: f32) -> Self {
        Self {
            size,
            strong: false,
            lines: 1,
            side: Side::Left,
            lead: 1.35,
        }
    }

    /// Плотнее.
    #[must_use]
    pub const fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    /// Сколько строк можно занять.
    #[must_use]
    pub const fn lines(mut self, lines: u8) -> Self {
        self.lines = lines;
        self
    }

    /// К какому краю прижать.
    #[must_use]
    pub const fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
}

/// След пера.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// Залитый прямоугольник с круглыми углами.
    Fill {
        /// Место.
        place: Rect,
        /// Скругление углов.
        round: f32,
        /// Краска.
        ink: Ink,
        /// Дальше этого края не рисовать.
        clip: Option<Rect>,
    },
    /// Черта с круглыми концами.
    Line {
        /// Начало и конец.
        ends: [[f32; 2]; 2],
        /// Толщина.
        thick: f32,
        /// Краска.
        ink: Ink,
        /// Дальше этого края не рисовать.
        clip: Option<Rect>,
    },
    /// Надпись.
    Words {
        /// Что написано.
        text: Rc<str>,
        /// Каким почерком.
        style: Style,
        /// Где; высота нужна только для обрезки.
        place: Rect,
        /// Краска.
        ink: Ink,
        /// Дальше этого края не рисовать.
        clip: Option<Rect>,
    },
}

/// Знак надписи на своём месте; место считается от её левого верхнего угла.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    /// С какого байта начинается.
    pub from: usize,
    /// Левый край.
    pub x: f32,
    /// Ширина.
    pub wide: f32,
    /// На какой строке стоит, считая сверху от нуля.
    pub row: usize,
    /// Пишется справа налево.
    pub back: bool,
}

/// Кто знает настоящий размер надписи.
pub trait Letters {
    /// Ширина и высота надписи, если уложить её в эту ширину.
    fn measure(&mut self, text: &str, style: &Style, wide: f32) -> [f32; 2];

    /// Где стоит каждый её знак, по порядку текста; перевод строки тоже знак. По ним ходит курсор.
    /// Кто этого не знает, получает одну строку, сложенную из ширин.
    fn spell(&mut self, text: &str, style: &Style, _wide: f32) -> Rc<[Letter]> {
        let mut x = 0.0;
        let one = |(from, letter): (usize, char)| {
            let [wide, _] = self.measure(letter.encode_utf8(&mut [0; 4]), style, f32::MAX);
            let made = Letter {
                from,
                x,
                wide,
                row: 0,
                back: false,
            };
            x += wide;
            made
        };
        text.char_indices().map(one).collect()
    }

    /// Надпись в одну строку, раскрошенная на точки: какие узлы сетки с таким шагом попали внутрь
    /// букв. Место считается от её угла; кто не умеет, не крошит.
    fn grains(&mut self, _text: &str, _style: &Style, _step: f32) -> Vec<[f32; 2]> {
        Vec::new()
    }
}

/// Кадр целиком. Порядок: лист, следы под точками, точки, затем то же для карточки поверх окна и
/// последними подсказки.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// Краска листа.
    pub paper: Ink,
    /// Под точками.
    pub under: Vec<Mark>,
    /// Точки.
    pub dots: Vec<Dot>,
    /// Следы карточки, которая лежит поверх окна.
    pub card: Vec<Mark>,
    /// Точки на этой карточке.
    pub card_dots: Vec<Dot>,
    /// Поверх всего: подсказки.
    pub over: Vec<Mark>,
    /// Форма точек: 0 круг, 1 квадрат, 2 ромб.
    pub shape: u8,
}

impl Scene {
    /// Чистый лист.
    pub fn clear(&mut self, paper: Ink, shape: u8) {
        self.under.clear();
        self.dots.clear();
        self.card.clear();
        self.card_dots.clear();
        self.over.clear();
        self.paper = paper;
        self.shape = shape;
    }
}
