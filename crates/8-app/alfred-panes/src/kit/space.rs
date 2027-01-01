//! Места и движения.

/// Прямоугольник окна, в единицах Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Левый край.
    pub x: f32,
    /// Верхний край.
    pub y: f32,
    /// Ширина.
    pub w: f32,
    /// Высота.
    pub h: f32,
}

impl Rect {
    /// Прямоугольник по углу и размеру.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Квадрат со стороной `side` вокруг точки.
    #[must_use]
    pub fn around([x, y]: [f32; 2], side: f32) -> Self {
        Self::new(x - side / 2.0, y - side / 2.0, side, side)
    }

    /// Правый край.
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Нижний край.
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Середина.
    pub fn center(self) -> [f32; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }

    /// Лежит ли точка внутри.
    pub fn has(self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// Отступить внутрь со всех сторон; меньше нуля не бывает.
    #[must_use]
    pub fn shrink(self, by: f32) -> Self {
        self.inset(by, by)
    }

    /// Отступить внутрь по сторонам и по высоте отдельно.
    #[must_use]
    pub fn inset(self, x: f32, y: f32) -> Self {
        Self::new(
            self.x + x,
            self.y + y,
            (self.w - 2.0 * x).max(0.0),
            (self.h - 2.0 * y).max(0.0),
        )
    }

    /// Тот же прямоугольник в другом месте.
    #[must_use]
    pub fn moved(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// Отрезать сверху полосу: она и то, что осталось.
    pub fn cut_top(self, high: f32) -> (Self, Self) {
        let high = high.clamp(0.0, self.h);
        (
            Self::new(self.x, self.y, self.w, high),
            Self::new(self.x, self.y + high, self.w, self.h - high),
        )
    }

    /// Отрезать слева полосу: она и то, что осталось.
    pub fn cut_left(self, wide: f32) -> (Self, Self) {
        let wide = wide.clamp(0.0, self.w);
        (
            Self::new(self.x, self.y, wide, self.h),
            Self::new(self.x + wide, self.y, self.w - wide, self.h),
        )
    }

    /// Общая часть двух прямоугольников.
    #[must_use]
    pub fn meet(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Self::new(
            x,
            y,
            (self.right().min(other.right()) - x).max(0.0),
            (self.bottom().min(other.bottom()) - y).max(0.0),
        )
    }
}

/// Между `a` и `b`, `t` от 0 до 1.
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Плавный разгон и плавная остановка.
pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Быстрое начало и мягкая остановка.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Плавный переход от 0 к 1, пока `x` идёт от `a` к `b`.
pub fn spread(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Одно и то же дробное число на каждое целое, от 0 до 1: точки разлетаются по-разному, но на каждом
/// кадре одинаково.
pub fn rest(n: usize) -> f32 {
    let mut a = (n as u32).wrapping_mul(0x9E37_79B9) ^ 0x5BD1_E995;
    a = (a ^ (a >> 15)).wrapping_mul(0x85EB_CA6B);
    a = (a ^ (a >> 13)).wrapping_mul(0xC2B2_AE35);
    ((a ^ (a >> 16)) >> 8) as f32 / 16_777_216.0
}
