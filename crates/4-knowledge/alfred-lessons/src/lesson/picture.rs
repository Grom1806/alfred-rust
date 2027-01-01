//! Картинка листа и шум: что считать следом, а что миганием курсора.

use super::{
    CARET, CARET_CEIL, MIN_FRAME, REACH, RIM, SHADE, SHADE_CEIL, SHADE_FLOOR, SHADE_MARGIN,
};

/// Пороги, ниже которых два снимка листа считаются одинаковыми.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Noise {
    pub(super) shade: u8,
    pub(super) caret: usize,
}

impl Default for Noise {
    fn default() -> Self {
        Self {
            shade: SHADE,
            caret: CARET,
        }
    }
}

impl Noise {
    /// По двум снимкам одного чистого листа: шум с запасом. Узкая полоска различий это курсор:
    /// он задаёт ширину, а не яркость.
    #[must_use]
    pub fn between(a: &Picture, b: &Picture) -> Self {
        if a.width != b.width || a.luma.len() != b.luma.len() {
            return Self::default();
        }
        let width = a.width.max(1);
        let (mut most, mut span) = (0, None::<(usize, usize)>);
        for (i, (p, q)) in a.luma.iter().zip(&b.luma).enumerate() {
            let diff = p.abs_diff(*q);
            if diff > 0 {
                let x = i % width;
                most = most.max(diff);
                span = Some(span.map_or((x, x), |(l, r)| (l.min(x), r.max(x))));
            }
        }
        match span {
            Some((l, r)) if r - l < CARET_CEIL => Self {
                shade: SHADE_FLOOR,
                caret: (r - l + 2).max(CARET),
            },
            _ => Self {
                shade: most
                    .saturating_add(SHADE_MARGIN)
                    .clamp(SHADE_FLOOR, SHADE_CEIL),
                caret: CARET,
            },
        }
    }
}

/// Картинка листа в яркостях, без уменьшения: одна цифра в ячейке тоже след. Живёт только в
/// памяти на время урока.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Пикселей в строке.
    pub width: usize,
    /// Яркости строками сверху вниз.
    pub luma: Vec<u8>,
}

impl Picture {
    /// Отличается ли лист. Мигающий курсор это узкая полоска, отличием она не считается.
    /// Разный размер значит, что вокруг листа открылась или закрылась панель.
    #[must_use]
    pub fn differs(&self, other: &Self) -> bool {
        self.differs_beyond(other, Noise::default())
    }

    /// То же с порогами, измеренными на чистом листе.
    #[must_use]
    pub fn differs_beyond(&self, other: &Self, noise: Noise) -> bool {
        if self.width != other.width || self.luma.len() != other.luma.len() {
            return true;
        }
        let mut span: Option<(usize, usize)> = None;
        for (a, b) in self
            .luma
            .chunks(self.width.max(1))
            .zip(other.luma.chunks(self.width.max(1)))
        {
            for (x, _) in a
                .iter()
                .zip(b)
                .enumerate()
                .filter(|(_, (a, b))| a.abs_diff(**b) > noise.shade)
            {
                span = Some(span.map_or((x, x), |(l, r)| (l.min(x), r.max(x))));
            }
        }
        span.is_some_and(|(l, r)| r - l >= noise.caret)
    }

    /// Лёг ли новый след вдоль пути `path` (точки в пикселях листа): рядом хотя бы с половиной его
    /// точек лист изменился. Рамка текста или выделения тянется от края к краю, а не по пути.
    #[must_use]
    pub fn follows(&self, before: &Self, path: &[(usize, usize)]) -> bool {
        let w = self.width.max(1);
        if self.width != before.width || self.luma.len() != before.luma.len() {
            return false;
        }
        let height = self.luma.len() / w;
        let changed = |x: usize, y: usize| {
            (y.saturating_sub(REACH)..(y + REACH + 1).min(height)).any(|y| {
                let row = y * w + x.saturating_sub(REACH)..y * w + (x + REACH + 1).min(w);
                let (now, was) = (self.luma.get(row.clone()), before.luma.get(row));
                now.zip(was)
                    .is_some_and(|(n, b)| n.iter().zip(b).any(|(n, b)| n.abs_diff(*b) > SHADE))
            })
        };
        let (mut near, mut all) = (0, 0);
        for pair in path.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let steps = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)) / REACH + 1;
            let at = |from: usize, to: usize, i: usize| (from * (steps - i) + to * i) / steps;
            for i in 0..=steps {
                all += 1;
                near += usize::from(changed(at(from.0, to.0, i), at(from.1, to.1, i)));
            }
        }
        all > 0 && near * 2 >= all
    }

    /// Прибавилась ли к `before` только рамка выделения: прерывистый прямоугольник, внутри
    /// которого ничего не изменилось. Контур фигуры сплошной, мазок идёт не по краю.
    #[must_use]
    pub fn only_selected(&self, before: &Self) -> bool {
        let w = self.width.max(1);
        if self.width != before.width || self.luma.len() != before.luma.len() {
            return false;
        }
        let marks: Vec<(usize, usize)> = self
            .luma
            .iter()
            .zip(&before.luma)
            .enumerate()
            .filter(|(_, (a, b))| a.abs_diff(**b) > SHADE)
            .map(|(i, _)| (i % w, i / w))
            .collect();
        let edge = |f: fn(&(usize, usize)) -> usize| {
            let from = marks.iter().map(f).min()?;
            Some((from, marks.iter().map(f).max()?))
        };
        let (Some((left, right)), Some((top, bottom))) = (edge(|m| m.0), edge(|m| m.1)) else {
            return false;
        };
        let (width, height) = (right - left + 1, bottom - top + 1);
        if width < MIN_FRAME || height < MIN_FRAME {
            return false;
        }
        // Какие места каждой из четырёх сторон закрашены.
        let mut sides = [
            vec![false; width],
            vec![false; width],
            vec![false; height],
            vec![false; height],
        ];
        for (x, y) in marks {
            let near = [y - top, bottom - y, x - left, right - x].map(|d| d < RIM);
            if near == [false; 4] {
                return false;
            }
            let at = [x - left, x - left, y - top, y - top];
            for ((side, near), at) in sides.iter_mut().zip(near).zip(at) {
                side[at] |= near;
            }
        }
        sides.iter().all(|side| {
            let filled = side.iter().filter(|m| **m).count();
            // Сплошная линия закрашена вся, у прерывистой заметная часть пуста.
            filled * 5 < side.len() * 4
        })
    }
}
