//! Лица: голова, глаза, рот и очки.

use super::{BLACK, DARK, Folk, MOUTH, OWN, SKIN, WHITE};
use crate::math::{Place, V3, add, scale};
use crate::sketch::pose::{Eyes, Mouth, Stance};
use crate::sketch::solid::{Body, Ink};

/// Голова: своя середина, поворот и размер.
#[derive(Clone, Copy)]
pub(in crate::sketch) struct Skull {
    pub(super) middle: V3,
    pub(in crate::sketch) turn: Place,
    pub(in crate::sketch) size: f32,
}

impl Skull {
    /// Место на голове.
    pub(in crate::sketch) fn at(&self, p: V3) -> V3 {
        add(self.middle, self.turn.way(scale(p, self.size)))
    }

    /// Шар на голове, повёрнутый вместе с ней.
    pub(in crate::sketch) fn ball(&self, ink: Ink, at: V3, radii: V3) -> Body {
        Body::ball(ink, self.at(at), scale(radii, self.size)).facing(&self.turn)
    }

    pub(in crate::sketch) fn rod(&self, ink: Ink, ends: [V3; 2], thick: [f32; 2]) -> Body {
        let ends = ends.map(|end| self.at(end));
        Body::rod(ink, ends, thick.map(|r| r * self.size))
    }

    /// Тонкая линия: рот, закрытый глаз.
    pub(in crate::sketch) fn line(&self, ink: Ink, path: [V3; 3], thick: f32) -> Body {
        let path = path.map(|point| self.at(point));
        Body::tube(ink, &path, [thick * self.size; 2]).plain(1.5)
    }

    pub(in crate::sketch) fn cone(&self, ink: Ink, at: V3, sizes: V3) -> Body {
        Body::cone(ink, self.at(at), scale(sizes, self.size)).facing(&self.turn)
    }
}

/// Лицо человека.
pub(super) fn face(
    folk: Folk,
    skull: &Skull,
    stance: &Stance,
    beard: bool,
    glasses: bool,
) -> Vec<Body> {
    let hair = OWN[2];
    let mut face = vec![
        skull.ball(SKIN, [0.0; 3], [15.6, 17.4, 15.6]),
        skull.ball(SKIN, [0.0, -8.0, 2.4], [11.0, 9.6, 11.6]),
        skull.ball(SKIN, [-15.6, -1.5, -1.0], [2.2, 4.0, 3.2]),
        skull.ball(SKIN, [15.6, -1.5, -1.0], [2.2, 4.0, 3.2]),
        skull.ball(SKIN, [0.0, -3.4, 16.0], [2.3, 2.6, 2.6]),
    ];
    if folk == Folk::Woman {
        face.push(skull.ball(hair, [0.0, 4.4, -3.2], [17.4, 16.4, 16.6]));
        face.push(skull.ball(hair, [0.0, -10.0, -9.0], [16.0, 18.0, 10.0]));
        for side in [-1.0, 1.0] {
            let lock = [[side * 14.4, 2.0, -1.0], [side * 13.0, -26.0, 1.6]];
            face.push(skull.rod(hair, lock, [4.8, 3.6]));
        }
    } else {
        face.push(skull.ball(hair, [0.0, 5.6, -3.4], [17.0, 15.4, 16.4]));
        let fringe = if folk == Folk::Child { -3.0 } else { 4.5 };
        face.push(skull.ball(hair, [fringe, 14.6, 6.4], [10.4, 5.0, 8.0]));
    }
    if beard {
        face.push(skull.ball(hair, [0.0, -11.4, 4.6], [11.8, 9.4, 11.0]));
        face.push(skull.rod(hair, [[-5.0, -7.2, 14.6], [5.0, -7.2, 14.6]], [1.7; 2]));
    }
    let up = [0.6, 14.6];
    face.extend(eyes(skull, stance, 6.4, up, DARK));
    for side in [-1.0, 1.0] {
        let (x, tilt) = (side * 6.4, side * stance.brow * 1.5);
        let brow = [[x - 3.2, 6.8 - tilt, 14.8], [x + 3.2, 6.8 + tilt, 14.8]];
        face.push(skull.rod(hair, brow, [0.9; 2]).fine(1.4));
    }
    let lips = if beard {
        Ink::Named([216, 160, 140])
    } else if folk == Folk::Woman {
        Ink::Named([180, 81, 63])
    } else {
        Ink::Named([143, 85, 69])
    };
    // Борода выступает дальше губ, и человек с нею остался бы без рта.
    face.push(mouth(
        skull,
        stance.mouth,
        lips,
        if beard { 1.8 } else { 0.0 },
    ));
    if glasses {
        face.extend(spectacles(skull, 6.4, [0.6, 4.8]));
    }
    face
}

/// Рот на `ahead` впереди своего обычного места.
fn mouth(skull: &Skull, mouth: Mouth, lips: Ink, ahead: f32) -> Body {
    let front = 12.6 + ahead;
    let curve = match mouth {
        Mouth::Open => {
            return skull
                .ball(MOUTH, [0.0, -10.0, front], [4.2, 2.8, 2.2])
                .plain(1.6);
        }
        Mouth::Round => {
            return skull
                .ball(MOUTH, [0.0, -10.6, front], [2.2, 3.0, 2.0])
                .plain(1.6);
        }
        Mouth::Smile => -1.7,
        Mouth::Down => 1.7,
        Mouth::Flat => 0.0,
    };
    // Весь рот на одной высоте над кожей: утонувшие в ней уголки были бы рваными.
    let corner = |x: f32| [x, -9.6 - curve * 0.3, front + 1.4];
    let path = [corner(-4.2), [0.0, -9.6 + curve, front + 1.8], corner(4.2)];
    skull.line(lips, path, 0.75)
}

/// Глаза на расстоянии `apart` от середины лица; `[up, front]` их высота и вынос вперёд.
pub(in crate::sketch) fn eyes(
    skull: &Skull,
    stance: &Stance,
    apart: f32,
    [up, front]: [f32; 2],
    lash: Ink,
) -> Vec<Body> {
    let [look_x, look_y] = stance.look.map(|v| v * 0.8);
    let eye = |side: f32| {
        let x = side * apart;
        let [wide, tall] = match stance.eyes {
            Eyes::Shut => {
                let low = up - 0.4;
                let path = [
                    [x - 3.0, low, front + 0.4],
                    [x, low - 1.4, front + 1.0],
                    [x + 3.0, low, front + 0.1],
                ];
                return vec![skull.line(lash, path, 0.8)];
            }
            Eyes::Wide => [3.1, 3.8],
            Eyes::Half => [2.4, 1.7],
            Eyes::Open => [2.4, 3.3],
        };
        let (x, y) = (x + look_x, up + look_y);
        // Глаз лежит по скуле: смотри он прямо вперёд, внутренний край ушёл бы в голову.
        let along = skull.turn.of(&Place::turn([0.0, side * 20.0, 0.0]));
        // И тонкий: у выпуклого глаза края смотрят вбок, и на них точек почти не видно.
        let centre = skull.at([x, y, front + 0.5]);
        let ball = Body::ball(BLACK, centre, scale([wide, tall, 0.9], skull.size));
        let glint = skull.at([x - 0.8, y + 1.3, front + 1.5]);
        let glint = Body::ball(WHITE, glint, scale([0.8, 0.9, 0.6], skull.size));
        vec![ball.facing(&along).plain(1.7), glint.plain(2.0)]
    };
    [eye(-1.0), eye(1.0)].concat()
}

/// Очки: `[up, r]` их высота и размер стёкол.
pub(in crate::sketch) fn spectacles(skull: &Skull, apart: f32, [up, r]: [f32; 2]) -> Vec<Body> {
    let mut frame = Vec::new();
    for side in [-1.0, 1.0] {
        let at = skull.at([side * apart, up, 16.4]);
        let glass = Body::ring(BLACK, at, r * skull.size, 0.8 * skull.size);
        frame.push(glass.facing(&skull.turn).fine(1.4));
        let temple = [
            [side * (apart + r), up + 0.7, 15.5],
            [side * 15.9, up + 0.3, 1.5],
        ];
        frame.push(skull.rod(BLACK, temple, [0.7; 2]));
    }
    let bridge = [[-1.8, up + 0.8, 16.8], [1.8, up + 0.8, 16.8]];
    frame.push(skull.rod(BLACK, bridge, [0.7; 2]));
    frame
}
