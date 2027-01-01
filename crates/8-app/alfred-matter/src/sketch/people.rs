//! Люди, звери и робот запаса. Поза складывается из суставов: мозг говорит «сидит и читает», а где
//! при этом локти, считает код. Рост взрослого 180; ноль у стоящего под ногами, у сидящего на
//! сиденье.

mod face;
mod wear;

use super::beast::{self, BEASTS, Beast};
use super::library::{Piece, Thing, Top, look};
use super::pose::Stance;
use super::solid::{Body, Ink};
use crate::math::{Place, V3, add, dot, len, scale, sub, unit};
use crate::scene::{Finish, Move, MoveKind};

pub(super) use super::pose::Pose;
use face::face;
pub(super) use face::{Skull, eyes, spectacles};

pub(super) const WHITE: Ink = Ink::Named([246, 251, 248]);
pub(super) const BLACK: Ink = Ink::Named([9, 28, 24]);
pub(super) const ACCENT: Ink = Ink::Named([222, 72, 34]);
const MINT: Ink = Ink::Named([190, 221, 208]);
const DARK: Ink = Ink::Named([17, 50, 43]);
const SKIN: Ink = Ink::Named([241, 226, 210]);
const ORANGE: Ink = Ink::Named([232, 165, 58]);
const GOLD: Ink = Ink::Named([240, 193, 74]);
const MOUTH: Ink = Ink::Named([124, 47, 38]);
/// Цвета самой фигуры и четвёртый, который спорит с первым.
pub(super) const OWN: [Ink; 4] = [Ink::Own(0), Ink::Own(1), Ink::Own(2), Ink::Own(3)];

/// Сложение: длины в сантиметрах, остальное в долях взрослого.
#[derive(Clone, Copy, Debug)]
pub(super) struct Build {
    /// Бедро и голень, каждая.
    pub(super) leg: f32,
    pub(super) shoulders: f32,
    pub(super) body: f32,
    pub(super) head: f32,
    pub(super) tall: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Folk {
    Man,
    Woman,
    Child,
}

const FOLKS: [(&str, Folk); 3] = [
    ("man", Folk::Man),
    ("woman", Folk::Woman),
    ("child", Folk::Child),
];

impl Folk {
    const fn build(self) -> Build {
        let [leg, shoulders, body, head, tall] = match self {
            Self::Man => [39.5, 20.5, 1.0, 1.0, 180.0],
            Self::Woman => [37.5, 17.5, 0.95, 0.97, 172.0],
            Self::Child => [23.0, 13.6, 0.66, 0.8, 117.0],
        };
        Build {
            leg,
            shoulders,
            body,
            head,
            tall,
        }
    }

    /// Одежда, брюки, волосы.
    const fn looks(self) -> &'static [&'static str] {
        match self {
            Self::Man => &[
                "mint deep #2b211c",
                "accent dark #4a3020",
                "#e0a93b #44566a #2b211c",
                "#7fa3c4 dark #8a5a33",
                "white deep #1f1a18",
            ],
            Self::Woman => &[
                "mid deep #3a2418",
                "accent dark #1f1a18",
                "#8fb0cf deep #7a4a2a",
                "#b3688a dark #4a3020",
                "mint deep #2b211c",
            ],
            Self::Child => &[
                "accent #44566a #6b4226",
                "#f0c14a deep #2b211c",
                "#7fa3c4 dark #a8743c",
                "mint #8a5a33 #4a3020",
            ],
        }
    }
}

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    FOLKS.iter().map(|(name, _)| *name)
}

/// Люди всегда люди. Звери есть и обычные, на четырёх лапах: они лежат среди вещей.
pub(super) fn is_known(name: &str) -> bool {
    names().any(|own| own == name)
}

/// Кто это.
#[derive(Clone, Copy)]
enum Who {
    Folk(Folk),
    Beast(&'static Beast),
}

/// Человек; или зверь, которому велено что-то делать, как в детской книжке.
pub(super) fn person(name: &str, pose: &Pose) -> Option<Thing> {
    let folk = FOLKS.iter().find(|(own, _)| *own == name);
    let who = match folk {
        Some((_, folk)) => Who::Folk(*folk),
        None if pose.is_empty() => return None,
        None => Who::Beast(BEASTS.iter().find(|beast| beast.name == name)?),
    };
    let (build, looks) = match who {
        Who::Folk(folk) => (folk.build(), folk.looks()),
        Who::Beast(beast) => (beast.build, beast.looks),
    };
    let looks = looks
        .iter()
        .map(|words| look(&words.split(' ').collect::<Vec<_>>()));
    let mut maker = Maker::new(who, build, pose);
    maker.torso();
    maker.clothes();
    maker.limbs();
    let top = maker.finish();
    let mut thing = Thing {
        looks: looks.collect(),
        turn: if pose.lies() { 62.0 } else { 0.0 },
        top: Some(top),
        tall: Some(build.tall),
        knee: pose.sits().then_some(build.leg - 7.0 * build.body),
        lies: pose.lies(),
        pieces: maker.pieces,
        ..Thing::default()
    };
    thing.set_apart();
    Some(thing)
}

/// Нога или рука: корень, сустав, конец.
#[derive(Clone, Copy)]
struct Limb {
    side: f32,
    root: V3,
    joint: V3,
    end: V3,
}

impl Limb {
    /// Дотянуться от `root` до `end`; сустав смотрит в сторону `pole`. Дальше своей длины конечность
    /// не тянется.
    fn reach(side: f32, root: V3, end: V3, long: [f32; 2], pole: V3) -> Self {
        let [upper, lower] = long;
        let way = unit(sub(end, root));
        let most = upper + lower - 0.6;
        let far = len(sub(end, root)).clamp((upper - lower).abs() + 0.6, most);
        let end = if far < most {
            end
        } else {
            add(root, scale(way, far))
        };
        let cos = (upper * upper + far * far - lower * lower) / (2.0 * upper * far);
        let cos = cos.clamp(-1.0, 1.0);
        let out = unit(sub(pole, scale(way, dot(pole, way))));
        let bent = scale(out, upper * (1.0 - cos * cos).sqrt());
        let joint = add(root, add(scale(way, upper * cos), bent));
        Self {
            side,
            root,
            joint,
            end,
        }
    }
}

struct Maker<'a> {
    who: Who,
    build: Build,
    pose: &'a Pose,
    stance: Stance,
    pieces: Vec<Piece>,
    /// Наклон спины и высота таза.
    turn: Place,
    lean: f32,
    hip: f32,
}

impl<'a> Maker<'a> {
    fn new(who: Who, build: Build, pose: &'a Pose) -> Self {
        let mut stance = Stance::new(pose);
        if let Some(desk) = pose.desk.filter(|_| pose.has("sit")) {
            stance.at_desk(desk / build.body, pose.has("type") || pose.has("write"));
        }
        let k = build.body;
        let (lean, hip) = if pose.lies() {
            (-90.0, 9.0 * k)
        } else if pose.has("sit") {
            (stance.lean, 8.5 * k)
        } else {
            let bent = if stance.legs.is_some() { 1.5 } else { 0.3 };
            (stance.lean, 5.0 + build.leg * 2.0 - stance.low - bent)
        };
        Self {
            who,
            build,
            pose,
            stance,
            pieces: vec![Piece::default()],
            turn: Place::turn([lean, 0.0, 0.0]),
            lean,
            hip,
        }
    }

    fn add(&mut self, body: Body) {
        // На коже рисунок из точек едва заметен.
        let body = if body.is_painted(SKIN) {
            body.finish(Finish::Soft)
        } else {
            body
        };
        if let Some(piece) = self.pieces.last_mut() {
            piece.bodies.push(body);
        }
    }

    /// Начать новую часть.
    fn part(&mut self, call: &str, at: V3, blend: f32) {
        self.pieces.push(Piece {
            call: call.into(),
            at,
            blend,
            ..Piece::default()
        });
    }

    fn moves(&mut self, kind: MoveKind, amount: f32, period: f32, phase: f32) {
        let when = None;
        if let Some(piece) = self.pieces.last_mut() {
            piece.moves.push(Move {
                kind,
                amount,
                period,
                phase,
                when,
            });
        }
    }

    /// Место на туловище: от таза, по наклону спины.
    fn at(&self, p: V3) -> V3 {
        let [x, y, z] = self.turn.way(scale(p, self.build.body));
        [x, y + self.hip, z]
    }

    /// Тело на туловище, повёрнутое вместе со спиной.
    fn ball(&self, ink: Ink, at: V3, radii: V3) -> Body {
        Body::ball(ink, self.at(at), scale(radii, self.build.body)).facing(&self.turn)
    }

    fn block(&self, ink: Ink, at: V3, size: V3, round: f32, tilt: V3) -> Body {
        let k = self.build.body;
        let tilt = [tilt[0] + self.lean, tilt[1], tilt[2]];
        Body::block(ink, self.at(at), scale(size, k), round * k).tilt(tilt)
    }

    fn is_metal(&self) -> bool {
        matches!(self.who, Who::Beast(beast) if beast.metal)
    }

    /// Кожа или шерсть; ладони; обувь или лапы.
    fn covers(&self) -> [Ink; 3] {
        match self.who {
            Who::Folk(_) => [SKIN, SKIN, DARK],
            Who::Beast(beast) => {
                let fur = if beast.metal { OWN[1] } else { OWN[0] };
                [fur, beast.paw, beast.paw]
            }
        }
    }

    /// Брюки: у людей и робота свои, платье и шерсть одного цвета с верхом.
    fn trousers(&self) -> Ink {
        let same = match self.who {
            Who::Folk(folk) => folk == Folk::Woman,
            Who::Beast(beast) => !beast.metal,
        };
        if same { OWN[0] } else { OWN[1] }
    }

    fn torso(&mut self) {
        let k = self.build.body;
        let wide = self.build.shoulders / k;
        let [top, ..] = OWN;
        self.pieces[0].blend = 6.0 * k;
        let chest = 17.6 * (0.35 + 0.65 * wide / 20.5);
        self.add(self.ball(top, [0.0, 33.0, -0.5], [chest, 21.0, 12.2]));
        self.add(self.ball(top, [0.0, 14.0, 0.0], [15.4, 18.0, 11.6]));
        let shoulders = [5.0 - wide, wide - 5.0].map(|x| self.at([x, 47.0, 0.0]));
        self.add(Body::rod(top, shoulders, [6.6 * k; 2]));
        let is = |folk| matches!(self.who, Who::Folk(own) if own == folk);
        let (man, woman) = (is(Folk::Man), is(Folk::Woman));
        if !woman {
            let hips = self.ball(self.trousers(), [0.0, -1.0, 0.0], [16.0, 11.5, 12.0]);
            self.add(hips);
        }
        let neck = [[0.0, 50.0, 0.0], [0.0, 59.0, 1.5]].map(|end| self.at(end));
        self.add(Body::rod(self.covers()[0], neck, [5.4 * k, 5.0 * k]));
        if self.pose.lies() {
            return;
        }
        if man {
            let collar = vec![vec![[-5.0 * k, 9.0 * k], [0.0, 0.0], [5.0 * k, 9.0 * k]]];
            let at = self.at([0.0, 42.0, 11.6]);
            self.add(Body::flat(WHITE, at, 3.0 * k, collar).tilt([self.lean - 7.0, 0.0, 0.0]));
        }
        if self.is_metal() {
            let deep = Ink::Named([58, 104, 91]);
            self.add(self.block(deep, [0.0, 34.0, 11.4], [17.0, 13.0, 3.0], 1.4, [0.0; 3]));
            let lamp = self.ball(OWN[2], [4.6, 34.0, 14.2], [1.9, 1.9, 1.0]);
            self.add(lamp.plain(1.0));
            let bar = [[-5.0, 34.0, 14.2], [0.0, 34.0, 14.2]].map(|end| self.at(end));
            self.add(Body::rod(beast::GLOW, bar, [1.1 * k; 2]).plain(1.0));
        } else if matches!(self.who, Who::Beast(_)) {
            self.add(self.ball(OWN[1], [0.0, 20.0, 4.6], [11.6, 21.0, 9.4]));
        }
    }

    fn leg(&self, side: f32, foot: V3) -> Limb {
        let (k, leg) = (self.build.body, self.build.leg);
        let x = side * 8.0 * k;
        let root = [x, self.hip - 1.0, 0.0];
        let (foot, pole) = if self.pose.lies() {
            ([x, 8.0 * k, leg * 2.0 - 1.0], [0.0, 1.0, 0.0])
        } else if self.pose.has("sit") {
            let floor = 5.0 * k - self.pose.seat.unwrap_or(46.0 * k);
            let hangs = floor.max(8.5 * k - leg + 1.0);
            ([x * 1.05, hangs, leg], [0.0, 1.0, 0.35])
        } else {
            let at = [foot[0] * k, (5.0 + foot[2]) * k, foot[1] * k];
            (at, [0.0, 0.1, 1.0])
        };
        Limb::reach(side, root, foot, [leg; 2], pole)
    }

    fn put_leg(&mut self, leg: Limb, foot: V3) {
        let k = self.build.body;
        let wide = matches!(self.who, Who::Folk(Folk::Woman));
        let [hip, knee, ankle] = if wide {
            [9.0, 8.4, 7.4]
        } else {
            [8.4, 6.8, 5.6]
        };
        let ink = self.trousers();
        self.add(Body::rod(ink, [leg.root, leg.joint], [hip * k, knee * k]));
        self.add(Body::rod(ink, [leg.joint, leg.end], [knee * k, ankle * k]));
        self.shoe(leg, foot);
    }

    /// Длинное платье закрывает ноги, видны только носки.
    fn is_in_dress(&self) -> bool {
        let woman = matches!(self.who, Who::Folk(Folk::Woman));
        woman && !self.pose.has("sit") && !self.pose.lies()
    }

    fn limbs(&mut self) {
        let k = self.build.body;
        let stance = self.stance;
        let feet = stance.feet;
        let legs = [self.leg(-1.0, feet[0]), self.leg(1.0, feet[1])];
        if self.is_in_dress() {
            let line = [
                [0.0, 0.0],
                [24.0, 0.0],
                [22.4, 14.0],
                [17.0, 44.0],
                [13.4, 74.0],
                [0.0, 84.0],
            ];
            let at = [0.0, 8.0 * k, if stance.legs.is_some() { -2.0 } else { 0.0 }];
            let profile = line.map(|p| p.map(|v| v * k)).to_vec();
            self.add(Body::lathe(OWN[0], at, profile));
        }
        if stance.legs.is_none() {
            for (leg, foot) in legs.into_iter().zip(feet) {
                self.put_leg(leg, foot);
            }
        }
        let arms = [(-1.0, 0), (1.0, 1)].map(|(side, number)| {
            let root = self.at([side * self.build.shoulders / k, 46.0, 0.0]);
            let pole = stance.elbows[number].unwrap_or([side, -0.25, -0.7]);
            let hand = self.at(stance.hands[number]);
            Limb::reach(side, root, hand, [27.0 * k, 24.0 * k], self.turn.way(pole))
        });
        let [right, left] = arms;
        if stance.arms.is_none() {
            self.upper_arm(left);
            self.forearm(left, false);
            self.upper_arm(right);
            if stance.arm.is_none() {
                self.forearm(right, stance.finger);
            }
        }
        if self.pose.lies() {
            self.blanket();
        }
        self.reading();
        if stance.arm.is_none() {
            self.prop(right);
        }
        self.moves(MoveKind::Breathe, 0.006, 3.4, 0.0);
        if let Some([up, period]) = stance.bob {
            self.moves(MoveKind::Bob, up, period, 0.0);
        }
        self.tail();
        self.head();
        if let Some([far, period]) = stance.arms {
            for (arm, call, phase) in [(right, "armR", 0.0), (left, "armL", 0.5)] {
                self.part(call, arm.root, 3.0 * k);
                self.upper_arm(arm);
                self.forearm(arm, false);
                self.moves(MoveKind::Nod, far * 0.6, period, phase);
            }
        } else if let Some(step) = stance.arm {
            self.part("arm", right.joint, 2.0 * k);
            self.forearm(right, stance.finger);
            self.prop(right);
            self.moves(step.kind, step.amount, step.period, step.phase);
        }
        if let Some([far, period]) = stance.legs {
            let dress = self.is_in_dress();
            let far = far * if dress { 0.35 } else { 0.5 };
            let sides = [("legR", 0.5), ("legL", 0.0)];
            for ((leg, foot), (call, phase)) in legs.into_iter().zip(feet).zip(sides) {
                self.part(call, leg.root, 3.0 * k);
                if dress {
                    self.shoe(leg, foot);
                } else {
                    self.put_leg(leg, foot);
                }
                self.moves(MoveKind::Nod, far, period, phase);
            }
        }
    }

    fn upper_arm(&mut self, arm: Limb) {
        let thick = [6.2, 5.4].map(|r| r * self.build.body);
        self.add(Body::rod(OWN[0], [arm.root, arm.joint], thick));
    }

    /// Предплечье с кистью; `points` вытягивает палец.
    fn forearm(&mut self, arm: Limb, points: bool) {
        let k = self.build.body;
        let [_, paw, _] = self.covers();
        self.add(Body::rod(OWN[0], [arm.joint, arm.end], [5.4 * k, 4.3 * k]));
        let (way, palm) = self.palm(arm);
        self.add(Body::ball(paw, palm, scale([4.6, 5.0, 4.4], k)));
        if points {
            let finger = [3.0, 10.0].map(|far| add(palm, scale(way, far * k)));
            self.add(Body::rod(paw, finger, [1.7 * k, 1.4 * k]));
        }
    }

    /// Куда смотрит кисть и где её середина.
    fn palm(&self, arm: Limb) -> (V3, V3) {
        let way = unit(sub(arm.end, arm.joint));
        (way, add(arm.end, scale(way, 3.4 * self.build.body)))
    }

    /// Хвост виляет сам.
    fn tail(&mut self) {
        let Who::Beast(beast) = self.who else {
            return;
        };
        if self.pose.lies() {
            return;
        }
        let (k, root) = (self.build.body, self.at([0.0, 3.0, -9.0]));
        let bodies = beast.tail(root, k);
        if bodies.is_empty() {
            return;
        }
        self.part("tail", root, 4.0 * k);
        for body in bodies {
            self.add(body);
        }
        self.moves(MoveKind::Turn, 9.0, 2.3, 0.0);
    }

    fn skull(&self) -> Skull {
        let size = self.build.head;
        let neck = self.at([0.0, 55.0, 1.0]);
        Skull {
            middle: add(neck, self.turn.way([0.0, 19.5 * size, size])),
            turn: self.turn.of(&Place::turn(self.stance.head)),
            size,
        }
    }

    /// Голова кивает и оглядывается сама.
    fn head(&mut self) {
        let skull = self.skull();
        self.part("head", self.at([0.0, 55.0, 1.0]), 2.0 * skull.size);
        let glasses = self.pose.has("glasses");
        match self.who {
            Who::Folk(folk) => {
                let beard = self.pose.has("beard");
                for body in face(folk, &skull, &self.stance, beard, glasses) {
                    self.add(body);
                }
            }
            Who::Beast(beast) => {
                for body in beast.face(&skull, &self.stance, glasses) {
                    self.add(body);
                }
            }
        }
        for body in self.on_head(&skull) {
            self.add(body);
        }
        self.moves(MoveKind::Nod, 1.6, 4.1, 0.0);
        if !self.pose.lies() {
            self.moves(MoveKind::Turn, 3.0, 6.3, 0.0);
        }
    }

    /// Куда на него ставят другое: на ладони, если он несёт, иначе на голову.
    fn finish(&self) -> Top {
        if self.stance.holds {
            return Top {
                at: self.at([0.0, 31.5, 34.0]),
                piece: None,
            };
        }
        Top {
            at: self.skull().at([0.0, 21.0, -2.0]),
            piece: Some("head".into()),
        }
    }
}
