//! Кто на чём стоит. Мозг говорит «чашка на столе», а где у стола верх, считает код: высоту на глаз
//! он называет неточно, и чашка повисла бы в воздухе.

use super::library::{Piece, Thing, Things, Top};
use super::people;
use super::solid::Body;
use super::{Draft, Sketch, Stood};
use crate::dice::Dice;
use crate::math::{Place, V3, add, scale, sub};
use crate::scene::MoveKind;
use crate::shape::{corners_of, touches};

/// Верх вещи и часть, на которой он держится.
#[derive(Clone, Copy)]
pub(super) struct Perch {
    pub(super) at: V3,
    pub(super) part: usize,
}

impl Stood {
    /// Верх вещи относительно её места.
    fn top(&self) -> Option<(V3, &Top)> {
        let top = self.thing.top.as_ref()?;
        Some((self.place.way(scale(top.at, self.size)), top))
    }

    /// Стул, скамейка, кресло: верх на высоте колен, и на нём помещается человек.
    pub(super) fn is_seat(&self) -> bool {
        let knee = |top: &Top| (36.0..=62.0).contains(&top.at[1]);
        let wide = self.thing.fit.is_some_and(|fit| fit[1] - fit[0] >= 40.0);
        wide && self.thing.top.as_ref().is_some_and(knee)
    }

    /// Насколько ближе к краю сесть тому, у кого голени свисают в `knee` от него самого: короткие
    /// ноги зверя и ребёнка прошли бы сквозь глубокое кресло, и ботинки торчали бы из него отдельно.
    pub(super) fn brink(&self, knee: f32) -> V3 {
        let edge = self.thing.fit.map_or(0.0, |fit| fit[5]) * self.size;
        self.place.way([0.0, 0.0, (edge - knee).max(0.0)])
    }
}

impl Draft {
    fn at(&self) -> V3 {
        [self.pivot[0], self.pivot[1] + self.lift, self.pivot[2]]
    }

    /// Коробка части на картине: по точкам на её телах.
    fn edges(&self) -> Option<(V3, V3)> {
        let mut dice = Dice::new(5);
        let solids = self.drawn.part.solids.iter().filter(|solid| !solid.cut);
        let points: Vec<V3> = solids
            .flat_map(|solid| touches(solid, 60, &mut dice))
            .map(|p| add(self.at(), self.frame.way(p)))
            .collect();
        (!points.is_empty()).then(|| corners_of(&points))
    }
}

impl Sketch {
    /// Куда на часть ставят другое: у вещи это её верх, у нарисованного мозгом его верхний край.
    pub(super) fn perch(&self, number: usize) -> Perch {
        let draft = &self.drafts[number];
        if let Some((by, top)) = draft.stood.as_ref().and_then(Stood::top) {
            let piece = top.piece.as_deref();
            let piece = piece.and_then(|piece| self.find(&format!("{}.{piece}", draft.call)));
            return Perch {
                at: add(draft.at(), by),
                part: piece.unwrap_or(number),
            };
        }
        let at = draft.edges().map_or(draft.at(), |(low, high)| {
            [
                f32::midpoint(low[0], high[0]),
                high[1],
                f32::midpoint(low[2], high[2]),
            ]
        });
        Perch { at, part: number }
    }

    /// Нарисованное мозгом на готовой вещи ложится ровно на её верх.
    pub(super) fn rest(&mut self) {
        let Some(number) = self.current else {
            return;
        };
        let draft = &self.drafts[number];
        let Some(under) = draft.drawn.part.parent.filter(|_| draft.stood.is_none()) else {
            return;
        };
        let Some(stood) = &self.drafts[under].stood else {
            return;
        };
        let Some(top) = stood.top().filter(|(_, top)| top.piece.is_none()) else {
            return;
        };
        let Some((low, high)) = draft.edges() else {
            return;
        };
        let rise = add(self.drafts[under].at(), top.0)[1] - low[1];
        // Далеко от верха это не ошибка глаза, а замысел: картина на стене, полка под столом.
        let far = rise.abs() > 0.35 * top.0[1];
        // Шире самой вещи: это не то, что стоит на ней, а то, что её накрывает.
        let covers = stood.thing.fit.is_some_and(|fit| {
            let wide = (fit[1] - fit[0]).max(fit[5] - fit[4]) * stood.size;
            high[0] - low[0] > 1.15 * wide
        });
        if far || covers {
            return;
        }
        let draft = &mut self.drafts[number];
        draft.lift += rise;
        let place = &mut draft.drawn.part.place;
        *place = Place::at([0.0, rise, 0.0]).of(place);
    }

    /// Насколько выше сиденья стол, за которым сидят: он стоит прямо перед человеком. Ответ в
    /// сантиметрах его роста.
    pub(super) fn desk_before(&self, seat: V3, turn: f32, size: f32) -> Option<f32> {
        let knees = add(
            seat,
            Place::turn([0.0, turn, 0.0]).way([0.0, 0.0, 30.0 * size]),
        );
        self.drafts.iter().find_map(|draft| {
            let stood = draft
                .stood
                .as_ref()
                .filter(|stood| stood.thing.tall.is_none())?;
            let (top, _) = stood.top().filter(|(_, top)| top.piece.is_none())?;
            let fit = stood.thing.fit?;
            let up = draft.at()[1] + top[1] - seat[1];
            let from = sub(knees, draft.at());
            let near = stood.place.back().way([from[0], 0.0, from[2]]);
            let within = |v: f32, low: f32, high: f32, spare: f32| {
                v > low * stood.size * spare && v < high * stood.size * spare
            };
            let before =
                within(near[0], fit[0], fit[1], 1.05) && within(near[2], fit[4], fit[5], 1.1);
            (before && up > 14.0 * size && up < 50.0 * size).then_some(up / size)
        })
    }

    /// Хорошая вещь остаётся в запасе: в следующий раз хватит одной строки `use`.
    pub(super) fn keep(&self, name: Option<&str>, things: &mut Things) -> bool {
        let named = name.and_then(|name| self.find(name)).or(self.current);
        let Some(draft) = named.and_then(|number| self.drafts.get(number)) else {
            return false;
        };
        if draft.stood.is_some() || draft.drawn.of.is_some() || draft.frame != Place::HERE {
            return false;
        }
        let Some((low, high)) = draft.edges() else {
            return false;
        };
        let foot = [
            f32::midpoint(low[0], high[0]),
            low[1],
            f32::midpoint(low[2], high[2]),
        ];
        let [low, high] = [low, high].map(|corner| sub(corner, foot));
        let home = sub(draft.at(), foot);
        let part = &draft.drawn.part;
        let bodies = part.solids.iter().map(Body::drawn);
        // Прыжки и сдвиги относились к той картине, а дышать и качаться вещь может на любой.
        let own = |kind: MoveKind| {
            matches!(
                kind,
                MoveKind::Sway
                    | MoveKind::Nod
                    | MoveKind::Turn
                    | MoveKind::Pulse
                    | MoveKind::Breathe
            )
        };
        let moves = part.moves.iter().filter(|step| own(step.kind));
        let thing = Thing {
            looks: vec![vec![[222, 240, 232]]],
            top: Some(Top {
                at: [0.0, high[1], 0.0],
                piece: None,
            }),
            fit: Some([low[0], high[0], 0.0, high[1], low[2], high[2]]),
            pieces: vec![Piece {
                blend: part.blend,
                moves: moves.copied().collect(),
                bodies: bodies.map(|body| body.moved(home)).collect(),
                ..Piece::default()
            }],
            ..Thing::default()
        };
        !people::is_known(&draft.call) && things.learn(&draft.call, thing)
    }
}
