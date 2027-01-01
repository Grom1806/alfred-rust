//! Картина на экране: части приходят по одной, двигаются, открываются и уходят.

use crate::dice::Dice;
use crate::form::EYE;
use crate::math::{Place, V3, dot};
use crate::rig::{self, Age, Senses};
use crate::scene::{After, Figure, Key, MAX_PARTS, Part};
use crate::shape::{corners_of, touches};

/// Картина стоит к зрителю чуть боком и видна чуть сверху: так заметно, что она объёмная.
pub const FACING: [f32; 2] = [-16.0, 11.0];

/// Часть картины, дописанная до конца.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// Сама часть; её опора всегда раньше.
    pub part: Part,
    /// Часть какой вещи: такие приходят и уходят вместе.
    pub of: Option<usize>,
    /// Вместо какой части она пришла.
    pub instead: Option<usize>,
    /// Насколько сдвигается и поворачивается, когда вещь открыта целиком.
    pub(super) swing: Option<[f32; 6]>,
    /// Радиус колеса.
    pub(super) wheel: Option<f32>,
    /// Куда повёрнута вещь: вперёд она едет туда.
    pub(super) facing: Place,
}

/// Картина, как она стоит сейчас.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    parts: Vec<Drawn>,
    /// Точки на теле каждой части, в её осях: по ним видно, где у картины края.
    probes: Vec<Vec<V3>>,
}

/// Края картины на плоскости экрана, в её единицах: слева снизу и справа сверху от середины низа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// Левый нижний угол.
    pub low: [f32; 2],
    /// Правый верхний угол.
    pub high: [f32; 2],
}

impl Picture {
    /// Сколько частей пришло.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Пока ничего нет.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Пришла следующая часть.
    pub fn push(&mut self, drawn: Drawn) {
        /// Столько точек на тело хватает, чтобы увидеть его края.
        const PROBES: usize = 40;
        let mut dice = Dice::new(5);
        let solids = drawn.part.solids.iter().filter(|solid| !solid.cut);
        let probes = solids.flat_map(|solid| touches(solid, PROBES, &mut dice));
        self.probes.push(probes.collect());
        self.parts.push(drawn);
    }

    /// Часть по номеру.
    pub fn get(&self, number: usize) -> Option<&Drawn> {
        self.parts.get(number)
    }

    /// Стоит ли часть: она пришла, и её не убрали.
    pub fn stands(&self, number: usize) -> bool {
        self.probes
            .get(number)
            .is_some_and(|probes| !probes.is_empty())
    }

    /// Все части как одна фигура.
    pub fn figure(&self) -> Figure {
        Figure {
            name: "картина".into(),
            size: None,
            facing: FACING,
            floor: Some(0.0),
            shade: 1.0,
            after: After::Stay,
            words: None,
            parts: self.parts.iter().map(|drawn| drawn.part.clone()).collect(),
        }
    }

    /// Она же рядом с собеседником `host`: сначала идут его части, потом её.
    pub fn beside(&self, host: &Figure) -> Figure {
        let first = host.parts.len();
        let own = self.parts.iter().map(|drawn| Part {
            parent: drawn.part.parent.map(|under| under + first),
            ..drawn.part.clone()
        });
        Figure {
            parts: host.parts.iter().cloned().chain(own).collect(),
            ..host.clone()
        }
    }

    /// Углы коробки, в которую помещается сама часть, в её осях.
    pub fn corners(&self, number: usize) -> Option<(V3, V3)> {
        let probes = self.probes.get(number).filter(|probes| !probes.is_empty());
        probes.map(|probes| corners_of(probes))
    }

    /// Часть встала на секунде `now`: свои движения она начинает с этой секунды.
    pub fn born(&mut self, number: usize, now: f32) {
        if let Some(drawn) = self.parts.get_mut(number) {
            for key in &mut drawn.part.keys {
                key.t += now;
            }
        }
    }

    /// Вещь вместе со всем, из чего она состоит.
    pub fn family(&self, number: usize) -> impl Iterator<Item = usize> + use<'_> {
        let own = move |part: &usize| *part == number || self.parts[*part].of == Some(number);
        (0..self.parts.len()).filter(own)
    }

    /// Всё, что держится на части, вместе с ней самой.
    pub fn carried(&self, number: usize) -> Vec<usize> {
        let mut carried = vec![number];
        for (part, drawn) in self.parts.iter().enumerate() {
            let under = drawn.part.parent;
            if under.is_some_and(|under| carried.contains(&under)) {
                carried.push(part);
            }
        }
        carried
    }

    /// Убрать вещь. Место её остаётся: на нём может держаться другое.
    pub fn drop_part(&mut self, number: usize) {
        let gone: Vec<usize> = self.family(number).collect();
        for part in gone {
            self.parts[part].part.solids.clear();
            self.probes[part].clear();
        }
    }

    /// Сдвинуть или повернуть часть с секунды `now` за `takes` секунд. Та же часть сначала доезжает
    /// туда, куда её отправили раньше.
    pub fn go(&mut self, number: usize, way: [f32; 7], now: f32, takes: f32) {
        let Some(drawn) = self.parts.get_mut(number) else {
            return;
        };
        let keys = &mut drawn.part.keys;
        let still = keys.last().copied().unwrap_or_else(|| key(now, &[]));
        let from = Key {
            t: now.max(still.t + 0.02),
            ..still
        };
        keys.push(from);
        keys.push(key(from.t + takes, &way));
        let (keys, facing) = (keys.clone(), drawn.facing);
        roll(number, &keys, &facing, self.parts.iter_mut());
    }

    /// Открыть дверцу, крышку, дужку на долю `open`: в какую сторону, вещь знает сама.
    pub fn open(&mut self, number: usize, open: f32, now: f32, takes: f32) {
        let parts: Vec<usize> = self.family(number).collect();
        for part in parts {
            if let Some(way) = self.parts[part].swing {
                let [x, y, z, rx, ry, rz] = way.map(|v| v * open);
                self.go(part, [x, y, z, rx, ry, rz, 1.0], now, takes);
            }
        }
    }

    /// Края картины, когда всё уже случилось: она повёрнута на `yaw` градусов и увеличена в `grow`
    /// раз. `None`, пока на ней ничего нет.
    pub fn reach(&self, yaw: f32, grow: f32) -> Option<Reach> {
        const AT_LAST: f32 = 1e6;
        let figure = self.figure();
        let mut places = [Place::HERE; MAX_PARTS];
        let age = Age {
            seen: 0.0,
            whole: AT_LAST,
        };
        let [_, pitch] = figure.facing;
        let ground = Place::turn([pitch, 0.0, 0.0]).of(&Place::turn([0.0, yaw, 0.0]));
        rig::settle(&figure, &ground, None, age, Senses::default(), &mut places);
        let mut found: Option<Reach> = None;
        // Что сжалось в точку, того на картине больше нет.
        let is_gone = |drawn: &Drawn| drawn.part.keys.last().is_some_and(|key| key.size[0] < 0.1);
        let stands = self.parts.iter().map(|drawn| !is_gone(drawn));
        let seen = self.probes.iter().zip(&places).zip(stands);
        for ((probes, place), _) in seen.filter(|(_, stands)| *stands) {
            for probe in probes {
                let [x, y, z] = place.point(*probe);
                // Ближнее к зрителю крупнее.
                let near = EYE / (EYE - (z * grow).min(EYE / 2.0));
                let at = [x * near, y * near];
                let was = found.unwrap_or(Reach { low: at, high: at });
                found = Some(Reach {
                    low: [was.low[0].min(at[0]), was.low[1].min(at[1])],
                    high: [was.high[0].max(at[0]), was.high[1].max(at[1])],
                });
            }
        }
        found
    }
}

/// Вещь `thing` ездит по ключам `keys`, и колёса её катятся: сколько проехала, столько и
/// повернулись.
pub(super) fn roll<'a>(
    thing: usize,
    keys: &[Key],
    facing: &Place,
    all: impl Iterator<Item = &'a mut Drawn>,
) {
    let forward = facing.way([0.0, 0.0, 1.0]);
    for wheel in all.filter(|drawn| drawn.of == Some(thing)) {
        let Some(radius) = wheel.wheel else {
            continue;
        };
        let turned = keys.iter().map(|step| {
            let far = dot(step.at, forward);
            key(step.t, &[0.0, 0.0, 0.0, (far / radius).to_degrees()])
        });
        wheel.part.keys = turned.collect();
    }
}

/// Поза в секунду `t`: сдвиг, поворот и, если дано седьмое число, величина.
pub(super) fn key(t: f32, way: &[f32]) -> Key {
    Key {
        t,
        at: super::three(way, 0),
        rot: super::three(way, 3),
        size: [way.get(6).copied().unwrap_or(1.0); 3],
    }
}
