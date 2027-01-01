//! Значки действий. Рисунок задан точками, поэтому один перетекает в другой.

use std::f32::consts::{PI, TAU};

use super::{Id, Ink, Rect, Ui, mix, smooth};

/// Поле, на котором нарисованы значки.
const FIELD: f32 = 42.0;
/// Сколько один значок перетекает в другой.
const FLOW: f64 = 0.3;

/// Что нарисовано на значке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Играть.
    Play,
    /// Пауза.
    Pause,
    /// Предыдущая.
    Back,
    /// Следующая.
    Next,
    /// Избранное.
    Star,
    /// Добавить.
    Add,
    /// Убавить.
    Less,
    /// Закрыть.
    Close,
    /// Свернуть.
    Low,
    /// Развернуть.
    Wide,
    /// Готово.
    Check,
    /// Удалить.
    Bin,
}

type Grain = [f32; 3];

/// Треугольник из `n` рядов, смотрит в сторону `way`.
fn wedge(n: usize, way: f32, x: f32, y: f32, step: f32) -> Vec<Grain> {
    let mut made = Vec::with_capacity(n * (n + 1) / 2);
    for i in 0..n {
        for j in 0..n - i {
            let middle = (n - 1 - i) as f32 / 2.0;
            made.push([
                x + way * i as f32 * step * 0.866,
                y + (j as f32 - middle) * step,
                step * 0.45,
            ]);
        }
    }
    made
}

fn column(n: usize, x: f32, y: f32, step: f32) -> impl Iterator<Item = Grain> {
    let middle = (n - 1) as f32 / 2.0;
    (0..n).map(move |j| [x, y + (j as f32 - middle) * step, step * 0.45])
}

/// Рисунок рядами: `#` это точка.
fn pattern(rows: &[&str]) -> Vec<Grain> {
    let wide = rows.iter().map(|r| r.len()).max().unwrap_or(1);
    let step = FIELD / wide.max(rows.len()) as f32;
    let left = (FIELD - wide as f32 * step) / 2.0;
    let top = (FIELD - rows.len() as f32 * step) / 2.0;
    let mut made = Vec::new();
    for (row, line) in rows.iter().enumerate() {
        for (col, _) in line.bytes().enumerate().filter(|(_, c)| *c == b'#') {
            made.push([
                left + (col as f32 + 0.5) * step,
                top + (row as f32 + 0.5) * step,
                step * 0.43,
            ]);
        }
    }
    made
}

fn star() -> Vec<Grain> {
    let mut made = vec![[21.0, 22.0, 3.0]];
    for i in 0..5 {
        let a = i as f32 * TAU / 5.0;
        let b = a + TAU / 10.0;
        let ray = |a: f32, far: f32, r: f32| [21.0 + a.sin() * far, 22.0 - a.cos() * far, r];
        made.extend([
            ray(a, 7.2, 2.8),
            ray(a, 13.4, 2.4),
            ray(a, 18.8, 1.7),
            ray(b, 9.4, 2.1),
        ]);
    }
    made
}

impl Icon {
    /// Точки значка слева направо: соседние остаются соседними, когда он перетекает.
    fn grains(self) -> Vec<Grain> {
        let mut made = match self {
            Self::Play => wedge(7, 1.0, 12.0, 21.0, 5.3),
            Self::Pause => [11.0, 16.4, 25.6, 31.0]
                .into_iter()
                .flat_map(|x| column(7, x, 21.0, 5.3))
                .collect(),
            Self::Back => column(6, 7.0, 21.0, 5.4)
                .chain(wedge(6, -1.0, 36.0, 21.0, 5.4))
                .collect(),
            Self::Next => wedge(6, 1.0, 6.0, 21.0, 5.4)
                .into_iter()
                .chain(column(6, 35.0, 21.0, 5.4))
                .collect(),
            Self::Star => star(),
            Self::Add => pattern(&[
                "...#...", "...#...", "...#...", "#######", "...#...", "...#...", "...#...",
            ]),
            Self::Less => pattern(&[
                ".......", ".......", ".......", "#######", ".......", ".......", ".......",
            ]),
            Self::Close => pattern(&[
                ".......", ".#...#.", "..#.#..", "...#...", "..#.#..", ".#...#.", ".......",
            ]),
            Self::Low => pattern(&[
                ".......", ".......", ".......", ".......", ".#####.", ".......", ".......",
            ]),
            Self::Wide => pattern(&[
                ".......", ".#.#.#.", ".......", ".#...#.", ".......", ".#.#.#.", ".......",
            ]),
            Self::Check => pattern(&[
                ".........",
                "........#",
                ".......#.",
                "......#..",
                "#....#...",
                ".#..#....",
                "..##.....",
                ".........",
            ]),
            Self::Bin => pattern(&[
                "...###...",
                "#########",
                ".........",
                ".#.....#.",
                ".#.....#.",
                ".#.....#.",
                ".#.....#.",
                "..#####..",
            ]),
        };
        made.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        made
    }
}

/// Значок между двумя своими видами.
#[derive(Clone, Debug)]
pub(super) struct Flow {
    is: Icon,
    from: Vec<Grain>,
    to: Vec<Grain>,
    since: f64,
}

impl Ui<'_> {
    /// Значок посередине места, `size` в высоту.
    pub fn icon(&mut self, id: Id, middle: [f32; 2], icon: Icon, size: f32, ink: Ink) {
        let now = self.now();
        let still = !self.may_move();
        let mut flow = self.hands.flows.remove(&id).unwrap_or_else(|| Flow {
            is: icon,
            from: Vec::new(),
            to: icon.grains(),
            since: f64::NEG_INFINITY,
        });
        if flow.is != icon {
            flow.from = std::mem::replace(&mut flow.to, icon.grains());
            flow.is = icon;
            flow.since = if still { f64::NEG_INFINITY } else { now };
        }
        let k = smooth(((now - flow.since) / FLOW) as f32);
        if k < 1.0 {
            self.stay_awake();
        }
        let scale = size / FIELD;
        let (x, y) = (middle[0] - size / 2.0, middle[1] - size / 2.0);
        let count = if k < 1.0 {
            flow.from.len().max(flow.to.len())
        } else {
            flow.to.len()
        };
        for n in 0..count {
            let pick = |all: &[Grain]| all.get(n * all.len() / count).copied();
            let Some(to) = pick(&flow.to) else { continue };
            let from = pick(&flow.from).filter(|_| k < 1.0).unwrap_or(to);
            let part = |i: usize| scale * mix(from[i], to[i], k);
            self.dot([x + part(0), y + part(1)], part(2), ink);
        }
        self.hands.flows.insert(id, flow);
    }

    /// Кнопка со значком и подсказкой. Отвечает, нажали ли её.
    pub fn icon_button(
        &mut self,
        id: Id,
        place: Rect,
        icon: Icon,
        size: f32,
        ink: Ink,
        name: &str,
    ) -> bool {
        let touch = self.button(id, place);
        self.fill(place, 10.0, self.look.mint.faded(touch.warm));
        let size = size * if touch.is_held() { 0.92 } else { 1.0 };
        self.icon(id, place.center(), icon, size, ink);
        self.tip(id, touch, place, name);
        touch.clicked
    }

    /// «На 15 секунд»: кольцо из точек с наконечником в сторону хода.
    pub fn hop_button(&mut self, id: Id, place: Rect, secs: i32, name: &str) -> bool {
        const BEADS: usize = 13;
        const RING: f32 = 16.5;
        let touch = self.button(id, place);
        self.fill(place, 10.0, self.look.mint.faded(touch.warm));
        let [x, y] = place.center();
        let way = if secs < 0 { -1.0 } else { 1.0 };
        let (ink, live) = (self.look.ink, self.look.live);
        // Нажали, и кольцо доворачивается в ту же сторону.
        let turn = self.spring(Id("hop turn", id.1), f32::from(touch.is_held()), 20.0) * 0.5;
        for i in 0..BEADS {
            let a = way * (0.62 + turn + i as f32 / (BEADS - 1) as f32 * (TAU - 1.38));
            self.dot([x + a.sin() * RING, y - a.cos() * RING], 1.6, ink);
        }
        let tip = way * turn;
        for [gx, gy, _] in wedge(3, way, -way * 3.4, -RING, 3.5) {
            let (sin, cos) = tip.sin_cos();
            self.dot(
                [x + gx * cos - gy * sin, y + gx * sin + gy * cos],
                1.55,
                live,
            );
        }
        let style = super::Style::new(13.0).strong().side(super::Side::Middle);
        self.line_in(&secs.unsigned_abs().to_string(), style, place, ink);
        self.tip(id, touch, place, name);
        touch.clicked
    }
}

/// Волна по точкам: насколько точка `n` крупнее обычного, пока волна проходит.
pub(super) fn ripple(u: f32) -> f32 {
    if (0.0..1.0).contains(&u) {
        1.0 + 0.62 * (u * PI).sin()
    } else {
        1.0
    }
}
