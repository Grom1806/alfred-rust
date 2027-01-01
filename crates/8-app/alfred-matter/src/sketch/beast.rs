//! Звери и робот, как в детской книжке: стоят, сидят и читают, как люди. Свои у них уши, морда и
//! хвост.

use super::people::{Build, OWN, Skull, eyes, spectacles};
use super::pose::{Eyes, Mouth, Stance};
use super::solid::{Body, Ink};
use crate::math::{Place, V3, add, scale};

/// Светящиеся глаза и рот робота.
pub(super) const GLOW: Ink = Ink::Named([159, 232, 216]);
const NOSE: Ink = Ink::Named([43, 29, 24]);
const PINK: Ink = Ink::Named([232, 183, 164]);
const MOUTH: Ink = Ink::Named([124, 47, 38]);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ear {
    /// Торчком: ширина и высота.
    Cone(f32, f32),
    /// Висячее.
    Flop,
    /// Круглое: радиус.
    Round(f32),
    Long,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tail {
    Bush,
    Thin,
    Ball,
    None,
}

pub(super) struct Beast {
    pub(super) name: &'static str,
    pub(super) build: Build,
    /// Наборы цветов: шерсть, морда и брюхо, третий для ушей и гривы.
    pub(super) looks: &'static [&'static str],
    pub(super) paw: Ink,
    pub(super) metal: bool,
    ear: Ear,
    tail: Tail,
    /// Пышные щёки.
    cheeks: bool,
    mane: bool,
}

const fn build([leg, shoulders, body, head, tall]: [f32; 5]) -> Build {
    Build {
        leg,
        shoulders,
        body,
        head,
        tall,
    }
}

const PLAIN: Beast = Beast {
    name: "",
    build: build([0.0; 5]),
    looks: &[],
    paw: OWN[0],
    metal: false,
    ear: Ear::None,
    tail: Tail::None,
    cheeks: false,
    mane: false,
};

pub(super) static BEASTS: [Beast; 8] = [
    Beast {
        name: "fox",
        build: build([27.0, 16.5, 0.84, 1.04, 150.0]),
        looks: &["#e0742c white #3a2a22"],
        paw: OWN[2],
        ear: Ear::Cone(7.0, 17.0),
        tail: Tail::Bush,
        cheeks: true,
        ..PLAIN
    },
    Beast {
        name: "cat",
        build: build([26.0, 16.0, 0.82, 1.02, 146.0]),
        looks: &[
            "#e8964a white #3a2a22",
            "#8f989c white #2a2f33",
            "#3c3f45 white #1c1e22",
        ],
        paw: OWN[1],
        ear: Ear::Cone(6.4, 12.0),
        tail: Tail::Thin,
        ..PLAIN
    },
    Beast {
        name: "dog",
        build: build([28.0, 17.0, 0.87, 1.04, 154.0]),
        looks: &["#b98350 white #5a3a22", "#e6cfa6 white #a8743c"],
        ear: Ear::Flop,
        tail: Tail::Thin,
        ..PLAIN
    },
    Beast {
        name: "bear",
        build: build([28.0, 20.0, 0.98, 1.12, 168.0]),
        looks: &["#8a5f3c #e0c09a #2b1d14", "#e9ece8 white #2b3a3a"],
        ear: Ear::Round(6.0),
        tail: Tail::Ball,
        ..PLAIN
    },
    Beast {
        name: "rabbit",
        build: build([24.0, 14.5, 0.76, 1.0, 168.0]),
        looks: &["#d6cfc6 white #e8b7a4", "#b98d63 white #e8b7a4"],
        ear: Ear::Long,
        tail: Tail::Ball,
        ..PLAIN
    },
    Beast {
        name: "mouse",
        build: build([22.0, 14.0, 0.72, 0.98, 128.0]),
        looks: &["#b3aca6 #e8b7a4 #2b211c"],
        paw: PINK,
        ear: Ear::Round(10.0),
        tail: Tail::Thin,
        ..PLAIN
    },
    Beast {
        name: "lion",
        build: build([29.0, 19.0, 0.94, 1.06, 164.0]),
        looks: &["#e8a94a #f6dcae #a05a24"],
        ear: Ear::Round(4.6),
        tail: Tail::Thin,
        mane: true,
        ..PLAIN
    },
    Beast {
        name: "robot",
        build: build([27.0, 18.0, 0.88, 1.02, 152.0]),
        looks: &["light mid accent", "#dfe6ea #6f8794 accent"],
        paw: OWN[1],
        metal: true,
        ..PLAIN
    },
];

impl Beast {
    pub(super) fn tail(&self, root: V3, k: f32) -> Vec<Body> {
        let near = |by: V3| add(root, scale(by, k));
        match self.tail {
            Tail::Bush => {
                let path = [
                    [0.0; 3],
                    [14.0, -3.0, -14.0],
                    [28.0, 12.0, -18.0],
                    [33.0, 34.0, -14.0],
                ];
                let tip = scale([8.6, 12.0, 8.6], k);
                vec![
                    Body::tube(OWN[0], &path.map(near), [4.4 * k, 10.0 * k]),
                    Body::ball(OWN[1], near([32.0, 46.0, -12.0]), tip).tilt([0.0, 0.0, 8.0]),
                ]
            }
            Tail::Thin => {
                let path = [
                    [0.0; 3],
                    [10.0, -4.0, -14.0],
                    [24.0, 4.0, -18.0],
                    [27.0, 22.0, -15.0],
                    [20.0, 32.0, -13.0],
                ];
                vec![Body::tube(OWN[0], &path.map(near), [2.6 * k, 2.0 * k])]
            }
            Tail::Ball => {
                let fluff = scale([7.0, 7.0, 6.0], k);
                vec![Body::ball(OWN[1], near([0.0, 3.0, -3.0]), fluff)]
            }
            Tail::None => Vec::new(),
        }
    }

    pub(super) fn face(&self, skull: &Skull, stance: &Stance, glasses: bool) -> Vec<Body> {
        if self.metal {
            return machine(skull, stance);
        }
        let mut face = Vec::new();
        if self.mane {
            for lock in 0..10_u8 {
                let (sin, cos) = (f32::from(lock) * 36.0).to_radians().sin_cos();
                let at = skull.at([sin * 16.0, cos * 15.0 + 1.0, -4.0]);
                face.push(Body::ball(OWN[2], at, [8.0 * skull.size; 3]));
            }
        }
        face.push(skull.ball(OWN[0], [0.0; 3], [16.6, 15.4, 15.2]));
        if self.cheeks {
            for side in [-1.0, 1.0] {
                face.push(skull.ball(OWN[1], [side * 8.4, -6.4, 6.4], [8.0, 6.6, 8.0]));
            }
        }
        face.push(skull.ball(OWN[1], [0.0, -6.0, 13.4], [7.4, 5.8, 8.4]));
        face.push(
            skull
                .ball(NOSE, [0.0, -2.9, 20.8], [2.9, 2.2, 2.2])
                .plain(1.4),
        );
        face.extend([self.ears(skull, -1.0), self.ears(skull, 1.0)].concat());
        face.extend(eyes(skull, stance, 6.6, [3.0, 14.1], NOSE));
        if stance.brow != 0.0 {
            for side in [-1.0, 1.0] {
                let (x, tilt) = (side * 6.6, side * stance.brow * 1.5);
                let brow = [[x - 3.2, 8.6 - tilt, 13.2], [x + 3.2, 8.6 + tilt, 13.2]];
                face.push(skull.rod(NOSE, brow, [0.9; 2]).fine(1.4));
            }
        }
        if glasses {
            face.extend(spectacles(skull, 6.6, [3.0, 5.0]));
        }
        face.push(muzzle(skull, stance.mouth));
        face
    }

    fn ears(&self, skull: &Skull, side: f32) -> Vec<Body> {
        let g = skull.size;
        let lean = |degrees: f32| skull.turn.of(&Place::turn([0.0, 0.0, degrees]));
        match self.ear {
            Ear::Cone(wide, tall) => {
                let ear = |ink, at: V3, sizes: V3| {
                    Body::cone(ink, skull.at(at), scale(sizes, g)).facing(&lean(side * -17.0))
                };
                let inner = [wide * 0.56, 0.4, tall * 0.72];
                vec![
                    ear(OWN[0], [side * 9.8, 9.0, -1.0], [wide, 0.7, tall]),
                    ear(OWN[1], [side * 9.9, 10.0, 2.2], inner),
                ]
            }
            Ear::Flop => {
                let at = skull.at([side * 16.4, -1.0, -0.5]);
                let ear = Body::ball(OWN[2], at, scale([3.6, 10.4, 7.0], g));
                vec![ear.facing(&lean(side * 11.0))]
            }
            Ear::Round(r) => {
                let at = [side * 12.4, 11.4 + r * 0.2, -2.0];
                let inner = [at[0], at[1], -0.4];
                vec![
                    skull.ball(OWN[0], at, [r, r, r * 0.45]),
                    skull.ball(OWN[1], inner, [r * 0.62, r * 0.62, r * 0.34]),
                ]
            }
            Ear::Long => {
                let outer = [[side * 6.0, 12.0, -2.0], [side * 9.4, 40.0, -5.0]];
                let inner = [[side * 6.4, 16.0, 1.2], [side * 9.2, 37.0, -1.6]];
                vec![
                    skull.rod(OWN[0], outer, [4.6, 4.0]),
                    skull.rod(OWN[2], inner, [2.3, 2.0]),
                ]
            }
            Ear::None => Vec::new(),
        }
    }
}

/// Рот под носом.
fn muzzle(skull: &Skull, mouth: Mouth) -> Body {
    let curve = match mouth {
        Mouth::Open => {
            return skull
                .ball(MOUTH, [0.0, -10.4, 18.4], [3.6, 2.6, 2.4])
                .plain(1.6);
        }
        Mouth::Round => {
            return skull
                .ball(MOUTH, [0.0, -10.0, 19.0], [2.0, 2.6, 2.0])
                .plain(1.6);
        }
        Mouth::Smile => -1.1,
        Mouth::Down => 1.1,
        Mouth::Flat => 0.0,
    };
    let corner = |x: f32| [x, -8.6 - curve * 0.4, 20.4];
    let path = [corner(-3.6), [0.0, -8.6 + curve, 21.6], corner(3.6)];
    skull.line(NOSE, path, 0.8)
}

/// Голова робота: экран со светящимися глазами и антенна.
fn machine(skull: &Skull, stance: &Stance) -> Vec<Body> {
    const SCREEN: Ink = Ink::Named([58, 104, 91]);
    let g = skull.size;
    let block = |ink, at: V3, size: V3, round: f32| {
        Body::block(ink, skull.at(at), scale(size, g), round * g).facing(&skull.turn)
    };
    let mut head = vec![
        block(OWN[0], [0.0; 3], [32.0, 27.0, 26.0], 7.0),
        block(SCREEN, [0.0, 0.6, 12.6], [25.0, 16.0, 2.6], 4.0).plain(1.0),
    ];
    let smiles = stance.mouth == Mouth::Open;
    for side in [-1.0, 1.0] {
        let x = side * 6.0;
        let bolt = [[side * 15.0, 0.0, 0.0], [side * 19.4, 0.0, 0.0]];
        head.push(skull.rod(OWN[1], bolt, [4.4, 3.6]));
        if stance.eyes == Eyes::Shut || (smiles && stance.eyes == Eyes::Open) {
            let middle = if smiles { 4.4 } else { 0.8 };
            let path = [
                [x - 2.8, 1.6, 15.2],
                [x, middle, 15.5],
                [x + 2.8, 1.6, 15.2],
            ];
            head.push(skull.line(GLOW, path, 1.0));
        } else {
            let tall = if stance.eyes == Eyes::Half { 1.6 } else { 3.2 };
            // Глаз лежит над экраном, а не в нём: вровень с ним край вышел бы рваным.
            let at = [x + stance.look[0], 2.0 + stance.look[1], 15.2];
            head.push(skull.ball(GLOW, at, [2.4, tall, 1.2]).plain(1.6));
        }
    }
    let curve = match stance.mouth {
        Mouth::Down => 1.4,
        Mouth::Flat => 0.0,
        _ => -1.4,
    };
    let corner = |x: f32| [x, -4.4 - curve * 0.3, 15.2];
    let path = [corner(-3.4), [0.0, -4.4 + curve, 15.4], corner(3.4)];
    head.push(skull.line(GLOW, path, 0.7));
    head.push(skull.rod(OWN[1], [[0.0, 13.0, 0.0], [0.0, 20.0, 0.0]], [1.0; 2]));
    let lamp = skull.at([0.0, 22.0, 0.0]);
    head.push(Body::ball(OWN[2], lamp, [2.8 * g; 3]));
    head
}
