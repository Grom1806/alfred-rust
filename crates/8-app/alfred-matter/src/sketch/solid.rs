//! Тело рисунка: одна строка мозга или одна строка запаса.
//!
//! Мозг пишет числа на глаз и иногда ошибается, поэтому строка никогда не ломает рисунок: чего нет,
//! то берётся обычным, лишнее отбрасывается, а непонятая строка пропускается целиком.

use crate::math::{Place, V3, add, len, scale, sub};
use crate::scene::{Finish, Shape, Solid, ink_named};
use crate::shape::{Lump, outline_from_svg, spline};

/// Слова в конце строки: наклон, поверхность, мелкость точек.
const MARKS: [&str; 6] = ["tilt", "plain", "glass", "cut", "soft", "fine"];
/// С этих слов начинается строка с телом.
const SHAPES: [&str; 8] = [
    "ball", "box", "rod", "tube", "cone", "ring", "lathe", "flat",
];
/// Дальше этого от середины картины ничего не рисуют.
const FARTHEST: f32 = 600.0;
/// Самое длинное описание контура.
const LONGEST_PATH: usize = 1200;

/// Цвет, пока вещь не стоит на картине.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ink {
    /// Назван сам.
    Named([u8; 3]),
    /// Один из цветов вещи, считая с нуля. Четвёртый всегда спорит с первым: им красят шарф и плащ.
    Own(u8),
}

/// Тело и цвет, который ему достанется.
#[derive(Clone, Debug)]
pub(super) struct Body {
    solid: Solid,
    ink: Ink,
}

/// Начинается ли строка с тела.
pub(super) fn is_shape(word: &str) -> bool {
    SHAPES.contains(&word)
}

/// Цвет картины: имя или `#rrggbb`.
pub(super) fn ink(word: &str) -> Option<[u8; 3]> {
    let hex = word.starts_with('#');
    // Шесть букв без решётки это слово, а не цвет.
    (hex || word.len() != 6 || !word.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| ink_named(word))
        .flatten()
}

/// Число, даже если к нему что-то приписано: «12см» это 12.
pub(super) fn number(word: &str) -> Option<f32> {
    let bare = word.strip_prefix(['-', '+']).unwrap_or(word);
    let first = bare.strip_prefix('.').unwrap_or(bare).chars().next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let digits = bare.find(|c: char| !c.is_ascii_digit() && c != '.');
    let end = digits.map_or(word.len(), |at| word.len() - bare.len() + at);
    word[..end].parse().ok()
}

/// Числа с начала строки до первого слова.
pub(crate) fn numbers(words: &[&str], most: f32) -> Vec<f32> {
    let found = words.iter().map_while(|word| number(word));
    found.map(|v| v.clamp(-most, most)).collect()
}

/// Три числа с места `from`; чего нет, то ноль.
pub(super) fn three(numbers: &[f32], from: usize) -> V3 {
    std::array::from_fn(|axis| numbers.get(from + axis).copied().unwrap_or(0.0))
}

impl Body {
    pub(super) fn new(ink: Ink, at: V3, shape: Shape) -> Self {
        Self {
            solid: Solid {
                shape,
                place: Place::at(at),
                size: 1.0,
                ink: [0; 3],
                fine: 1.0,
                finish: Finish::Dotted,
                cut: false,
            },
            ink,
        }
    }

    pub(super) fn ball(ink: Ink, at: V3, radii: V3) -> Self {
        Self::new(ink, at, Shape::Ball(radii))
    }

    pub(super) fn block(ink: Ink, at: V3, size: V3, round: f32) -> Self {
        Self::new(ink, at, Shape::Block { size, round })
    }

    pub(super) fn rod(ink: Ink, ends: [V3; 2], radii: [f32; 2]) -> Self {
        Self::new(ink, [0.0; 3], Shape::Rod { ends, radii })
    }

    pub(super) fn tube(ink: Ink, path: &[V3], radii: [f32; 2]) -> Self {
        let (path, radii) = (spline(path, 8, false), radii.to_vec());
        Self::new(ink, [0.0; 3], Shape::Tube { path, radii })
    }

    /// Конус или стакан: радиус внизу, радиус вверху, высота.
    pub(super) fn cone(ink: Ink, at: V3, [low, high, tall]: V3) -> Self {
        let profile = vec![[0.0, 0.0], [low, 0.0], [high, tall], [0.0, tall]];
        Self::lathe(ink, at, profile)
    }

    pub(super) fn lathe(ink: Ink, at: V3, profile: Vec<[f32; 2]>) -> Self {
        let wall = None;
        Self::new(ink, at, Shape::Lathe { profile, wall })
    }

    pub(super) fn ring(ink: Ink, at: V3, radius: f32, thick: f32) -> Self {
        let arc = 360.0;
        Self::new(ink, at, Shape::Ring { radius, thick, arc })
    }

    pub(super) fn flat(ink: Ink, at: V3, thick: f32, outline: Vec<Vec<[f32; 2]>>) -> Self {
        let round = (thick / 2.0).min(2.0);
        let shape = Shape::Flat {
            outline,
            thick,
            round,
        };
        Self::new(ink, at, shape)
    }

    /// Тело, которое уже стоит на картине.
    pub(super) fn drawn(solid: &Solid) -> Self {
        Self {
            ink: Ink::Named(solid.ink),
            solid: solid.clone(),
        }
    }

    pub(super) fn is_painted(&self, ink: Ink) -> bool {
        self.ink == ink
    }

    /// Повернуть вокруг своего места, в градусах.
    #[must_use]
    pub(super) fn tilt(self, degrees: V3) -> Self {
        self.facing(&Place::turn(degrees))
    }

    /// Повернуть вокруг своего места.
    #[must_use]
    pub(super) fn facing(mut self, turn: &Place) -> Self {
        self.solid.place = self.solid.place.of(turn);
        self
    }

    /// Ровный цвет без рисунка, точки мельче в `fine` раз: глаза, блики, рот.
    #[must_use]
    pub(super) fn plain(self, fine: f32) -> Self {
        self.finish(Finish::Plain).fine(fine)
    }

    #[must_use]
    pub(super) fn finish(mut self, finish: Finish) -> Self {
        self.solid.finish = finish;
        self
    }

    #[must_use]
    pub(super) fn fine(mut self, fine: f32) -> Self {
        self.solid.fine = fine;
        self
    }

    /// Прочитать строку. Места в ней общие для всей картины, а тело встаёт относительно `pivot`,
    /// места своей части. У вещи из запаса (`own`) вместо цвета может стоять `c1`…`c4`.
    pub(super) fn read(words: &[&str], pivot: V3, own: bool) -> Option<Self> {
        let (kind, rest) = words.split_first()?;
        let (colour, rest) = rest.split_first()?;
        let marks = rest.iter().position(|word| MARKS.contains(word));
        let (rest, marks) = rest.split_at(marks.unwrap_or(rest.len()));
        let slot = own.then(|| slot(colour)).flatten();
        let ink = slot.unwrap_or(Ink::Named(ink(colour).unwrap_or(LIGHT)));
        let given = Given(numbers(rest, FARTHEST));
        let body = given.shape(kind, rest, ink, pivot)?;
        Some(body.marked(marks))
    }

    fn marked(mut self, marks: &[&str]) -> Self {
        let mut at = 0;
        while let Some(mark) = marks.get(at) {
            at += 1;
            match *mark {
                "tilt" => {
                    let turn = numbers(&marks[at..marks.len().min(at + 3)], 720.0);
                    at += turn.len();
                    self = self.tilt(three(&turn, 0));
                }
                "fine" => {
                    let fine = marks.get(at).and_then(|word| number(word));
                    at += usize::from(fine.is_some());
                    self.solid.fine = fine.unwrap_or(1.4).clamp(0.6, 2.2);
                }
                "plain" => self.solid.finish = Finish::Plain,
                "glass" => self.solid.finish = Finish::Glass,
                "soft" => self.solid.finish = Finish::Soft,
                "cut" => self.solid.cut = true,
                _ => {}
            }
        }
        self
    }

    /// Такое же тело по другую сторону: левое колесо повторяет правое.
    #[must_use]
    pub(super) fn mirrored(&self) -> Self {
        let mut other = self.clone();
        for (r, row) in other.solid.place.0.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                if (r == 0) != (c == 0) {
                    *v = -*v;
                }
            }
        }
        match &mut other.solid.shape {
            Shape::Rod { ends, .. } => mirror(ends),
            Shape::Tube { path, .. } => mirror(path),
            Shape::Flat { outline, .. } => {
                for line in outline {
                    mirror(line);
                    line.reverse();
                }
            }
            // Остальные тела сами себе отражение, а картинка наизнанку уже другая картинка.
            Shape::Ball(_)
            | Shape::Block { .. }
            | Shape::Ring { .. }
            | Shape::Lathe { .. }
            | Shape::Relief(_) => {}
        }
        other
    }

    /// То же тело, сдвинутое на `by`.
    #[must_use]
    pub(super) fn moved(mut self, by: V3) -> Self {
        self.solid.place = Place::at(by).of(&self.solid.place);
        self
    }

    /// Поставить на картину: в `size` раз крупнее, повёрнутым вместе со всей вещью, в её цветах.
    pub(super) fn put(&self, size: f32, turn: &Place, colours: &[[u8; 3]; 4]) -> Solid {
        let mut solid = self.solid.clone();
        for row in &mut solid.place.0 {
            row[3] *= size;
        }
        solid.place = turn.of(&solid.place);
        solid.size *= size;
        solid.ink = match self.ink {
            Ink::Named(ink) => ink,
            Ink::Own(number) => colours[usize::from(number)],
        };
        solid
    }
}

const LIGHT: [u8; 3] = [222, 240, 232];

fn slot(word: &str) -> Option<Ink> {
    let number = word.strip_prefix('c')?.parse::<u8>().ok()?;
    (1..=4).contains(&number).then(|| Ink::Own(number - 1))
}

/// Числа одной строки.
struct Given(Vec<f32>);

impl Given {
    /// Размер с номером `at`: больше нуля и не больше `most`, иначе обычный.
    fn size(&self, at: usize, usual: f32, most: f32) -> f32 {
        let given = self.0.get(at).copied().filter(|v| *v > 0.0);
        given.map_or(usual, |v| v.min(most))
    }

    /// Места, записанные тройками с номера `from`, относительно `pivot`.
    fn points(&self, from: usize, pivot: V3) -> Vec<V3> {
        let (triples, _) = self.0.get(from..).unwrap_or_default().as_chunks();
        triples.iter().map(|at| sub(*at, pivot)).collect()
    }

    fn shape(&self, kind: &str, words: &[&str], ink: Ink, pivot: V3) -> Option<Body> {
        let at = sub(three(&self.0, 0), pivot);
        if self.0.len() < 3 {
            return None;
        }
        Some(match kind {
            "ball" => {
                let wide = self.size(3, 10.0, 300.0);
                let tall = self.size(4, wide, 300.0);
                Body::ball(ink, at, [wide, tall, self.size(5, wide.min(tall), 300.0)])
            }
            "box" => {
                let size: V3 = std::array::from_fn(|side| self.size(3 + side, 20.0, 600.0));
                let thin = size.into_iter().fold(f32::INFINITY, f32::min) / 2.0;
                let round = self.0.get(6).copied().unwrap_or(1.0);
                Body::block(ink, at, size, round.max(0.0).min(thin))
            }
            "rod" => {
                let [from, mut to] = *self.points(0, pivot).first_chunk()?;
                // У стержня без длины нет и направления.
                if len(sub(from, to)) < 0.5 {
                    to[1] += 1.0;
                }
                let thick = self.size(6, 4.0, 150.0);
                Body::rod(ink, [from, to], [thick, self.size(7, thick, 150.0)])
            }
            "tube" => {
                let mut path = self.points(2, pivot);
                path.truncate(64);
                for next in 1..path.len() {
                    if len(sub(path[next], path[next - 1])) < 0.3 {
                        path[next][1] += 0.6;
                    }
                }
                if path.len() < 2 {
                    return None;
                }
                let thick = self.size(0, 4.0, 150.0);
                Body::tube(ink, &path, [thick, self.size(1, thick, 150.0)])
            }
            "cone" => {
                let low = self.size(3, 10.0, 300.0);
                let high = self.0.get(4).map_or(low, |v| v.max(0.0));
                Body::cone(ink, at, [low, high, self.size(5, 20.0, 600.0)])
            }
            "ring" => {
                let (radius, thick) = (self.size(3, 20.0, 300.0), self.size(4, 3.0, 120.0));
                Body::ring(ink, at, radius, thick)
            }
            "lathe" => {
                let pairs = words.iter().filter_map(|word| word.split_once(','));
                let profile = pairs.take(24).map(|(r, h)| {
                    let [r, h] = [r, h].map(|word| number(word).unwrap_or(0.0));
                    [r.clamp(0.0, 400.0), h.clamp(-500.0, 500.0)]
                });
                let profile: Vec<[f32; 2]> = profile.collect();
                if profile.len() < 2 {
                    return None;
                }
                Body::lathe(ink, at, profile)
            }
            "flat" => {
                let path = words.get(4..)?.join(" ");
                if path.len() > LONGEST_PATH {
                    return None;
                }
                let thick = self.0.get(3).copied().unwrap_or(6.0).clamp(1.0, 140.0);
                Body::flat(ink, at, thick, outline_from_svg(&path)?)
            }
            _ => return None,
        })
    }
}

/// Тела, сплавленные на `blend`: чтобы смерить, где у них поверхность.
pub(super) fn lump(bodies: &[Body], blend: f32) -> Lump {
    let solids: Vec<Solid> = bodies.iter().map(|body| body.solid.clone()).collect();
    Lump::of(&solids, blend)
}

/// Пара глаз на голове: чёрные с бликом. Середина, расстояние между ними и радиус.
///
/// Глаз сам ложится на поверхность головы: числом глубины легко ошибиться, и тогда он тонет в ней
/// целиком, снаружи остаётся один блик.
pub(super) fn eyes(head: &Lump, at: V3, apart: f32, r: f32) -> [Body; 4] {
    const BLACK: Ink = Ink::Named([9, 28, 24]);
    const WHITE: Ink = Ink::Named([246, 251, 248]);
    /// Сильнее повёрнутый глаз смотрит уже не вперёд.
    const ASKEW: f32 = 35.0;
    let eye = |side: f32| {
        let [x, y, mut z] = add(at, [side * apart / 2.0, 0.0, 0.0]);
        let mut turn = Place::HERE;
        if let Some((skin, out)) = head.front([x, y]) {
            z = z.max(skin[2]);
            let askew = [-out[1].asin(), out[0].atan2(out[2]), 0.0];
            turn = Place::turn(askew.map(|a| a.to_degrees().clamp(-ASKEW, ASKEW)));
        }
        let glint = add([x, y, z], turn.way(scale([-0.28, 0.38, 0.5], r)));
        let ball = |ink, at, size| Body::ball(ink, at, scale(size, r)).facing(&turn);
        [
            ball(BLACK, [x, y, z], [0.82, 1.0, 0.55]).plain(1.7),
            ball(WHITE, glint, [0.27, 0.3, 0.2]).plain(2.0),
        ]
    };
    let [[a, b], [c, d]] = [eye(-1.0), eye(1.0)];
    [a, b, c, d]
}

/// Отразить точки слева направо.
fn mirror<const N: usize>(points: &mut [[f32; N]]) {
    for point in points {
        point[0] = -point[0];
    }
}
