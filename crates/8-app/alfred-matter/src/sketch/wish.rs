//! Строка `use`: какую вещь поставить, куда, какого размера и цвета.

use super::library::Things;
use super::solid::{ink, number, numbers, three};
use crate::math::V3;

/// Разобранная строка.
#[derive(Clone, Default)]
pub(super) struct Wish<'a> {
    pub(super) name: Box<str>,
    pub(super) words: Vec<&'a str>,
    pub(super) call: Option<&'a str>,
    pub(super) on: Option<&'a str>,
    pub(super) at: V3,
    pub(super) size: Option<f32>,
    pub(super) turn: Option<f32>,
    pub(super) colours: Vec<[u8; 3]>,
    pub(super) tilt: Option<V3>,
}

impl<'a> Wish<'a> {
    /// `use ВЕЩЬ [слова] [as ИМЯ] [on ОПОРА] [X Y Z] [РАЗМЕР] [ПОВОРОТ] [цвета] [tilt RX RY RZ]`
    pub(super) fn read(words: &[&'a str], things: &Things) -> Option<Self> {
        let (name, rest) = words.split_first()?;
        let mut wish = Self {
            name: things.known(name)?,
            ..Self::default()
        };
        let mut given = Vec::new();
        let mut at = 0;
        while let Some(word) = rest.get(at) {
            at += 1;
            let next = rest.get(at).copied();
            match *word {
                "as" if next.is_some() => (wish.call, at) = (next, at + 1),
                "on" if next.is_some() => (wish.on, at) = (next, at + 1),
                "tilt" => {
                    let turn = numbers(&rest[at..rest.len().min(at + 3)], 360.0);
                    at += turn.len();
                    wish.tilt = Some(three(&turn, 0));
                }
                word => match (ink(word), number(word)) {
                    (Some(colour), _) => wish.colours.push(colour),
                    (None, Some(v)) => given.push(v.clamp(-900.0, 900.0)),
                    (None, None) => wish.words.push(word),
                },
            }
        }
        // Одно или два числа это размер и поворот, три и больше начинаются с места.
        let from = if given.len() < 3 { 0 } else { 3 };
        if from == 3 {
            wish.at = three(&given, 0);
        }
        wish.size = given.get(from).copied().filter(|size| *size > 0.0);
        wish.turn = given.get(from + 1).copied();
        Some(wish)
    }
}
