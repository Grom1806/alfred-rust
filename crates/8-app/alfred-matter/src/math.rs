//! Точки, повороты и места в пространстве: ровно столько, сколько нужно фигурам.

/// Точка или направление: x вправо, y вверх, z на зрителя.
pub type V3 = [f32; 3];

/// Сумма.
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Разность.
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Растянуть в `k` раз.
pub fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Скалярное произведение.
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Векторное произведение.
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Длина.
pub fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}

/// Направление единичной длины; у нулевого вектора направления нет, вернётся «вверх».
pub fn unit(a: V3) -> V3 {
    let long = len(a);
    if long < 1e-6 {
        [0.0, 1.0, 0.0]
    } else {
        scale(a, 1.0 / long)
    }
}

/// Между `a` и `b`.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Плавная ступень от 0 до 1 между `from` и `to`.
pub fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Место части: поворот, растяжение и перенос. Лежит построчно, как его читает видеокарта.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place(pub [[f32; 4]; 3]);

impl Place {
    /// Ничего не меняет.
    pub const HERE: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    /// Перенос.
    pub const fn at(v: V3) -> Self {
        Self([
            [1.0, 0.0, 0.0, v[0]],
            [0.0, 1.0, 0.0, v[1]],
            [0.0, 0.0, 1.0, v[2]],
        ])
    }

    /// Растяжение по осям; отрицательное число переворачивает.
    pub const fn grow(v: V3) -> Self {
        Self([
            [v[0], 0.0, 0.0, 0.0],
            [0.0, v[1], 0.0, 0.0],
            [0.0, 0.0, v[2], 0.0],
        ])
    }

    /// Поворот в градусах: сначала вокруг z, затем x, затем y.
    pub fn turn(degrees: V3) -> Self {
        let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|d| d.to_radians().sin_cos());
        Self([
            [cy * cz + sy * sx * sz, sy * sx * cz - cy * sz, sy * cx, 0.0],
            [cx * sz, cx * cz, -sx, 0.0],
            [cy * sx * sz - sy * cz, sy * sz + cy * sx * cz, cy * cx, 0.0],
        ])
    }

    /// Сначала `inner`, поверх него это место.
    #[must_use]
    pub fn of(&self, inner: &Self) -> Self {
        let (a, b) = (&self.0, &inner.0);
        Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                let moved = if c == 3 { a[r][3] } else { 0.0 };
                a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + moved
            })
        }))
    }

    /// Куда попадёт точка.
    pub fn point(&self, p: V3) -> V3 {
        self.0
            .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }

    /// Куда повернётся направление.
    pub fn way(&self, d: V3) -> V3 {
        self.0.map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2])
    }

    /// Обратное место; у сплющенного в ноль обратного нет, вернётся [`Self::HERE`].
    #[must_use]
    pub fn back(&self) -> Self {
        let [r0, r1, r2] = self.0.map(|r| [r[0], r[1], r[2]]);
        let (c0, c1, c2) = (cross(r1, r2), cross(r2, r0), cross(r0, r1));
        let whole = dot(r0, c0);
        if whole.abs() < 1e-12 {
            return Self::HERE;
        }
        let k = 1.0 / whole;
        let mut out: [[f32; 4]; 3] =
            std::array::from_fn(|i| [c0[i] * k, c1[i] * k, c2[i] * k, 0.0]);
        let moved = [self.0[0][3], self.0[1][3], self.0[2][3]];
        for row in &mut out {
            row[3] = -(row[0] * moved[0] + row[1] * moved[1] + row[2] * moved[2]);
        }
        Self(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_undoes_any_place() {
        let place = Place::at([3.0, -7.0, 11.0])
            .of(&Place::turn([31.0, -62.0, 17.0]))
            .of(&Place::grow([2.0, -0.5, 1.5]));
        let p = [4.0, 5.0, -6.0];
        let there_and_back = place.back().point(place.point(p));
        assert!(len(sub(there_and_back, p)) < 1e-4, "{there_and_back:?}");
    }
}
