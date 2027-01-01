//! Что человек или зверь на картине делает: мозг называет это словами, а суставы встают сами.

use crate::math::V3;
use crate::scene::{Move, MoveKind};

/// Слова о человеке из строки `use` и то, на чём он сидит.
#[derive(Clone, Debug, Default)]
pub(super) struct Pose {
    words: Vec<Box<str>>,
    /// Высота сиденья над полом, в сантиметрах его роста: от неё зависит, достают ли ноги до пола.
    pub(super) seat: Option<f32>,
    /// Насколько выше сиденья стол перед ним.
    pub(super) desk: Option<f32>,
}

/// Что он делает.
const ACTS: [&str; 18] = [
    "stand", "walk", "run", "sit", "sleep", "lie", "read", "write", "type", "think", "wave",
    "point", "carry", "talk", "phone", "cheer", "drink", "hug",
];
/// Что он чувствует.
const FEELS: [&str; 5] = ["sad", "angry", "tired", "scared", "happy"];
/// Что на нём надето.
const WEARS: [&str; 10] = [
    "beard",
    "glasses",
    "hat",
    "scarf",
    "crown",
    "helmet",
    "headphones",
    "apron",
    "backpack",
    "cape",
];

impl Pose {
    /// Слова, которые здесь ничего не значат, отброшены.
    pub(super) fn new(words: &[&str]) -> Self {
        let words = words.iter().map(|word| word.to_lowercase());
        let known = |word: &String| {
            let known = |list: &[&str]| list.contains(&word.as_str());
            known(&ACTS) || known(&FEELS) || known(&WEARS)
        };
        Self {
            words: words.filter(known).map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Ничего не сказано: зверь стоит на своих четырёх.
    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub(super) fn has(&self, word: &str) -> bool {
        self.words.iter().any(|own| **own == *word)
    }

    pub(super) fn sits(&self) -> bool {
        self.has("sit") && !self.lies()
    }

    pub(super) fn lies(&self) -> bool {
        self.has("sleep") || self.has("lie")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prop {
    Book,
    Pen,
    Phone,
    Cup,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Eyes {
    #[default]
    Open,
    Shut,
    Half,
    Wide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mouth {
    #[default]
    Smile,
    Down,
    Flat,
    Open,
    Round,
}

/// Суставы. Правая сторона первая, числа для взрослого ростом 180, от таза, по наклону спины.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stance {
    pub(super) hands: [V3; 2],
    /// Куда смотрят локти, если не как обычно.
    pub(super) elbows: [Option<V3>; 2],
    /// Ступни: вбок, вперёд и вверх от пола.
    pub(super) feet: [V3; 2],
    pub(super) head: V3,
    pub(super) look: [f32; 2],
    pub(super) lean: f32,
    /// Насколько ниже таз: бежит, согнув колени.
    pub(super) low: f32,
    /// Шагающие ноги и руки: размах и период.
    pub(super) legs: Option<[f32; 2]>,
    pub(super) arms: Option<[f32; 2]>,
    /// Движение правого предплечья: пишет, машет, печатает.
    pub(super) arm: Option<Move>,
    pub(super) bob: Option<[f32; 2]>,
    pub(super) prop: Option<Prop>,
    pub(super) finger: bool,
    /// Несёт что-то в руках: другое встаёт на ладони, а не на голову.
    pub(super) holds: bool,
    pub(super) eyes: Eyes,
    pub(super) mouth: Mouth,
    /// Брови: меньше нуля домиком, больше нуля хмурятся.
    pub(super) brow: f32,
    /// Насколько поднята книга или бумага: они лежат на столе.
    pub(super) desk: f32,
}

const SITTING: [V3; 2] = [[-12.0, 3.0, 33.0], [12.0, 3.0, 33.0]];

fn step(kind: MoveKind, amount: f32, period: f32) -> Move {
    let (phase, when) = (0.0, None);
    Move {
        kind,
        amount,
        period,
        phase,
        when,
    }
}

impl Stance {
    /// Сложить позу из слов: сначала что делает всё тело, потом руки, потом лицо.
    pub(super) fn new(pose: &Pose) -> Self {
        let mut stance = Self {
            hands: [[-28.0, -4.0, 6.0], [28.0, -3.0, 3.0]],
            elbows: [None; 2],
            feet: [[-10.0, 3.0, 0.0], [9.0, -3.0, 0.0]],
            head: [0.0; 3],
            look: [0.0; 2],
            lean: 0.0,
            low: 0.0,
            legs: None,
            arms: None,
            arm: None,
            bob: None,
            prop: None,
            finger: false,
            holds: false,
            eyes: Eyes::Open,
            mouth: Mouth::Smile,
            brow: 0.0,
            desk: 0.0,
        };
        for act in ACTS.iter().filter(|act| pose.has(act)) {
            stance.act(act);
        }
        for feel in FEELS.iter().filter(|feel| pose.has(feel)) {
            stance.feel(feel);
        }
        stance
    }

    fn act(&mut self, act: &str) {
        let hug = |side: f32| Some([side, 0.1, 0.3]);
        match act {
            "walk" => {
                self.feet = [[-8.0, 25.0, 0.0], [8.0, -27.0, 7.0]];
                self.hands = [[-24.0, 2.0, -19.0], [24.0, 5.0, 20.0]];
                self.lean = 4.0;
                (self.legs, self.arms) = (Some([26.0, 1.15]), Some([22.0, 1.15]));
            }
            "run" => {
                self.feet = [[-8.0, 34.0, 20.0], [8.0, -46.0, 30.0]];
                self.hands = [[-19.0, 22.0, -20.0], [17.0, 36.0, 25.0]];
                (self.lean, self.low) = (15.0, 3.0);
                (self.legs, self.arms) = (Some([38.0, 0.7]), Some([34.0, 0.7]));
            }
            "sit" => self.hands = SITTING,
            "sleep" | "lie" => {
                self.hands = [[-24.0, 2.0, -2.0], [8.0, 20.0, 14.0]];
                self.eyes = Eyes::Shut;
            }
            "read" => {
                self.hands = [[-13.0, 33.0, 30.0], [13.0, 33.0, 30.0]];
                self.head = [17.0, 0.0, 0.0];
                self.prop = Some(Prop::Book);
            }
            "write" => {
                self.hands = [[-7.0, 26.0, 36.0], [17.0, 25.0, 31.0]];
                self.head = [19.0, -6.0, 0.0];
                self.prop = Some(Prop::Pen);
                self.arm = Some(step(MoveKind::Slide, 2.4, 0.55));
            }
            "type" => {
                self.hands = [[-9.0, 26.0, 37.0], [9.0, 26.0, 37.0]];
                self.head = [9.0, 0.0, 0.0];
                self.arm = Some(step(MoveKind::Nod, 3.0, 0.34));
            }
            "think" => {
                self.hands = [[-4.0, 54.0, 20.0], [-9.0, 29.0, 19.0]];
                self.elbows[0] = Some([-0.5, -1.0, 0.35]);
                (self.head, self.look) = ([5.0, -9.0, 6.0], [0.5, 0.7]);
            }
            "wave" => {
                self.hands[0] = [-37.0, 86.0, 6.0];
                self.elbows[0] = Some([-1.0, -0.6, 0.0]);
                self.arm = Some(step(MoveKind::Sway, 17.0, 0.8));
            }
            "point" => {
                self.hands[0] = [-68.0, 53.0, 20.0];
                self.elbows[0] = Some([-0.3, -1.0, 0.0]);
                (self.finger, self.head) = (true, [0.0, -24.0, 0.0]);
            }
            "carry" => {
                self.hands = [[-13.0, 27.0, 31.0], [13.0, 27.0, 31.0]];
                self.holds = true;
            }
            "talk" => {
                self.hands = [[-25.0, 31.0, 29.0], [27.0, 4.0, 12.0]];
                self.arm = Some(step(MoveKind::Nod, 9.0, 1.3));
                self.mouth = Mouth::Open;
            }
            "phone" => {
                self.hands[0] = [-17.0, 70.0, 6.0];
                self.elbows[0] = Some([-1.0, -0.8, 0.3]);
                (self.prop, self.head) = (Some(Prop::Phone), [0.0, 0.0, 5.0]);
                self.mouth = Mouth::Open;
            }
            "cheer" => {
                self.hands = [[-33.0, 93.0, 3.0], [33.0, 93.0, 3.0]];
                self.elbows = [Some([-1.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0])];
                (self.mouth, self.bob) = (Mouth::Open, Some([5.0, 0.55]));
            }
            "drink" => {
                self.hands[0] = [-6.0, 58.0, 23.0];
                self.elbows[0] = Some([-1.0, -0.7, 0.2]);
                (self.prop, self.head) = (Some(Prop::Cup), [-7.0, 0.0, 0.0]);
            }
            "hug" => {
                self.hands = [[-8.0, 36.0, 29.0], [6.0, 30.0, 31.0]];
                self.elbows = [hug(-1.0), hug(1.0)];
                (self.head, self.eyes) = ([7.0, 0.0, 5.0], Eyes::Shut);
            }
            _ => {}
        }
    }

    fn feel(&mut self, feel: &str) {
        match feel {
            "sad" => {
                (self.head, self.mouth) = ([17.0, 0.0, 4.0], Mouth::Down);
                self.brow = -1.0;
            }
            "angry" => {
                (self.head, self.mouth) = ([5.0, 0.0, 0.0], Mouth::Flat);
                self.brow = 1.0;
            }
            "tired" => {
                (self.head, self.mouth) = ([20.0, 6.0, 9.0], Mouth::Flat);
                (self.eyes, self.lean) = (Eyes::Half, self.lean + 9.0);
            }
            "scared" => {
                (self.eyes, self.mouth) = (Eyes::Wide, Mouth::Round);
                self.brow = -1.0;
            }
            "happy" => self.mouth = Mouth::Open,
            _ => {}
        }
    }

    /// Перед сидящим стол: ладони ложатся на него, и пишет он тоже на нём. `tall` это высота стола
    /// над сиденьем в сантиметрах взрослого.
    pub(super) fn at_desk(&mut self, tall: f32, works: bool) {
        let tall = (tall - 4.5).clamp(14.0, 44.0);
        if works || self.hands == SITTING {
            // Кисть с пером и кисти на клавишах уже подняты над коленями.
            let above = if works { 26.0 } else { 3.0 };
            self.desk = tall - above;
            for hand in &mut self.hands {
                *hand = [hand[0], hand[1] + self.desk, hand[2].min(36.0)];
            }
        } else if self.prop == Some(Prop::Book) {
            self.desk = (tall - 21.0).max(0.0);
            for hand in &mut self.hands {
                hand[1] += self.desk;
            }
        }
    }
}
