//! Запас готовых вещей: мозг ставит вещь одним словом, а не рисует её каждый раз заново. Так
//! картина стоит втрое меньше слов, а стул на ней всегда похож на стул.
//!
//! Вещи описаны теми же строками, что и рисунок мозга: размеры в сантиметрах, низ на нуле, лицом к
//! зрителю, `c1`…`c3` это цвета самой вещи. Поэтому новая вещь это десяток строк в `things.txt`, а
//! код менять не надо.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use super::people::{self, Pose};
use super::solid::{self, Body, Ink, eyes, numbers, three};
use crate::math::{Place, V3, scale};
use crate::scene::{Move, Shape, Solid};
use crate::shape::Relief;

/// Больше своих вещей не держится: забывается самая старая.
const MOST_OWN: usize = 60;
/// Под этим именем стоит картинка, которую повесил Альфред.
const HUNG: &str = "icon";

/// Вещь, как её можно поставить: любого размера, цвета и поворота.
#[derive(Clone, Debug, Default)]
pub(super) struct Thing {
    /// Наборы цветов на выбор, в каждом до трёх.
    pub(super) looks: Vec<Vec<[u8; 3]>>,
    /// Какой стороной она узнаётся лучше всего, в градусах.
    pub(super) turn: f32,
    /// Куда на неё ставят другое.
    pub(super) top: Option<Top>,
    /// Где она стоит: от и до по каждой оси.
    pub(super) fit: Option<[f32; 6]>,
    /// Рост стоя: у людей и зверей размер считается от него, даже если они сидят.
    pub(super) tall: Option<f32>,
    /// Сидит: встаёт на сиденье и поворачивается вместе с ним, а голени свисают вот на столько
    /// впереди него.
    pub(super) knee: Option<f32>,
    /// Лежит.
    pub(super) lies: bool,
    /// Части; первая несёт остальные.
    pub(super) pieces: Vec<Piece>,
}

/// Верх вещи: сиденье, столешница, ладони.
#[derive(Clone, Debug)]
pub(super) struct Top {
    pub(super) at: V3,
    /// Часть, вместе с которой он движется.
    pub(super) piece: Option<Box<str>>,
}

/// Часть вещи.
#[derive(Clone, Debug, Default)]
pub(super) struct Piece {
    pub(super) call: Box<str>,
    /// На какой части держится; иначе на первой.
    pub(super) on: Option<Box<str>>,
    pub(super) at: V3,
    pub(super) blend: f32,
    pub(super) moves: Vec<Move>,
    /// Насколько сдвигается и поворачивается, когда вещь открыта целиком.
    pub(super) swing: Option<[f32; 6]>,
    /// Радиус колеса: оно катится само, когда вещь едет.
    pub(super) roll: Option<f32>,
    pub(super) bodies: Vec<Body>,
}

impl Thing {
    /// Самая длинная сторона, а у людей рост стоя.
    pub(super) fn long(&self) -> f32 {
        let side = |fit: [f32; 6]| (fit[1] - fit[0]).max(fit[3] - fit[2]).max(fit[5] - fit[4]);
        self.tall.or(self.fit.map(side)).unwrap_or(100.0)
    }

    pub(super) fn bodies(&self) -> usize {
        self.pieces.iter().map(|piece| piece.bodies.len()).sum()
    }

    /// Прочитать строки вещи.
    fn read<'a>(looks: Vec<Vec<[u8; 3]>>, lines: impl Iterator<Item = &'a str>) -> Self {
        let mut thing = Self {
            looks,
            pieces: vec![Piece::default()],
            ..Self::default()
        };
        for line in lines {
            thing.line(&line.split_ascii_whitespace().collect::<Vec<_>>());
        }
        thing.set_apart();
        thing
    }

    /// Строка, вторая половина которой повторяет первую по другую сторону, кончается словом `both`.
    fn line(&mut self, words: &[&str]) {
        let (words, both) = match words {
            [words @ .., "both"] => (words, true),
            words => (words, false),
        };
        let Some((kind, rest)) = words.split_first() else {
            return;
        };
        let given = numbers(rest, 9999.0);
        if *kind == "part" {
            let (on, place) = match rest {
                [_, "on", on, place @ ..] => (Some(Box::from(*on)), place),
                _ => (None, rest.get(1..).unwrap_or_default()),
            };
            self.pieces.push(Piece {
                call: rest.first().copied().unwrap_or_default().into(),
                on,
                at: three(&numbers(place, 9999.0), 0),
                ..Piece::default()
            });
            return;
        }
        let first = given.first().copied();
        match *kind {
            "or" => self.looks.push(look(rest)),
            "turn" => self.turn = first.unwrap_or(0.0),
            "fit" => self.fit = given.first_chunk().copied(),
            "top" => {
                let at = match given[..] {
                    [x, y, z, ..] => [x, y, z],
                    _ => [0.0, first.unwrap_or(0.0), 0.0],
                };
                let piece = rest.get(3).map(|piece| Box::from(*piece));
                self.top = Some(Top { at, piece });
            }
            _ => self.detail(kind, words, &given, both),
        }
    }

    /// То, что относится к последней начатой части.
    fn detail(&mut self, kind: &str, words: &[&str], given: &[f32], both: bool) {
        let Some(piece) = self.pieces.last_mut() else {
            return;
        };
        let first = given.first().copied();
        match kind {
            "melt" => piece.blend = first.unwrap_or(0.0),
            "roll" => piece.roll = first,
            "swing" => {
                piece.swing = Some(std::array::from_fn(|i| {
                    given.get(i).copied().unwrap_or(0.0)
                }));
            }
            "move" => piece.moves.extend(super::read_move(&words[1..], 0.0)),
            "eyes" => {
                if let [x, y, z, apart, r] = given[..] {
                    let head = solid::lump(&piece.bodies, piece.blend);
                    piece.bodies.extend(eyes(&head, [x, y, z], apart, r));
                }
            }
            _ => {
                if let Some(body) = Body::read(words, [0.0; 3], true) {
                    let other = both.then(|| body.mirrored());
                    piece.bodies.push(body);
                    piece.bodies.extend(other);
                }
            }
        }
    }

    /// Тела записаны в осях вещи, а двигаться им в осях своей части.
    pub(super) fn set_apart(&mut self) {
        for piece in &mut self.pieces {
            let home = scale(piece.at, -1.0);
            let bodies = std::mem::take(&mut piece.bodies);
            piece.bodies = bodies.into_iter().map(|body| body.moved(home)).collect();
        }
    }
}

/// Цвета вещи из слов строки.
pub(super) fn look(words: &[&str]) -> Vec<[u8; 3]> {
    words.iter().filter_map(|word| solid::ink(word)).collect()
}

/// Вещи из `things.txt`: имя, цвета и строки, пока не разобранные.
struct Store {
    things: HashMap<&'static str, (Vec<&'static str>, Vec<&'static str>)>,
    /// Другие имена: `couch` это `sofa`.
    also: HashMap<&'static str, &'static str>,
}

static STORE: LazyLock<Store> = LazyLock::new(|| {
    let mut store = Store {
        things: HashMap::new(),
        also: HashMap::new(),
    };
    let mut current = None;
    for line in include_str!("things.txt").lines().map(str::trim) {
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("thing") => {
                current = words.next();
                if let Some(name) = current {
                    store.things.insert(name, (words.collect(), Vec::new()));
                }
            }
            Some("also") => store.also.extend(words.filter_map(|w| w.split_once('='))),
            Some(_) => {
                let thing = current.and_then(|name| store.things.get_mut(name));
                if let Some((_, lines)) = thing {
                    lines.push(line);
                }
            }
            None => {}
        }
    }
    store
});

/// Имена всего, что есть в запасе.
pub fn names() -> impl Iterator<Item = &'static str> {
    let people = people::names();
    people.chain(STORE.things.keys().copied())
}

/// Запас вместе с тем, что мозг нарисовал сам и просил сохранить.
#[derive(Default)]
pub struct Things {
    /// Уже разобранные вещи.
    read: HashMap<&'static str, Arc<Thing>>,
    /// Нарисованные мозгом, старые первыми.
    own: Vec<(Box<str>, Arc<Thing>)>,
    /// Последняя повешенная картинка.
    hung: Option<Arc<Thing>>,
}

impl Things {
    /// Как эта вещь зовётся в запасе. Мозг пишет и `couch`, и `trees`, и `air-balloon`.
    pub(super) fn known(&self, word: &str) -> Option<Box<str>> {
        let word = word.to_lowercase().replace(['_', '-'], "");
        let one = |name: &str| -> Option<Box<str>> {
            if let Some((own, _)) = self.own.iter().find(|(own, _)| **own == *name) {
                return Some(own.clone());
            }
            let hung = self.hung.is_some() && name == HUNG;
            let stored = hung || STORE.things.contains_key(name) || people::is_known(name);
            let name = if stored { name } else { STORE.also.get(name)? };
            Some(name.into())
        };
        one(&word).or_else(|| one(word.strip_suffix('s')?))
    }

    /// Вещь по имени из [`Self::known`]; `pose` говорит, что делает человек или зверь.
    pub(super) fn get(&mut self, name: &str, pose: &Pose) -> Option<Arc<Thing>> {
        if let Some((_, own)) = self.own.iter().find(|(own, _)| **own == *name) {
            return Some(Arc::clone(own));
        }
        if name == HUNG {
            return self.hung.clone();
        }
        if let Some(person) = people::person(name, pose) {
            return Some(Arc::new(person));
        }
        if let Some(thing) = self.read.get(name) {
            return Some(Arc::clone(thing));
        }
        let (name, (inks, lines)) = STORE.things.get_key_value(name)?;
        let thing = Arc::new(Thing::read(vec![look(inks)], lines.iter().copied()));
        self.read.insert(name, Arc::clone(&thing));
        Some(thing)
    }

    /// Повесить картинку: пока её не сменит другая, она ставится словом `icon`.
    pub(crate) fn hang(&mut self, relief: Arc<Relief>) {
        let fit = Some(relief.fit());
        // Этот цвет не виден: у каждой точки картинки он свой.
        let body = Body::new(Ink::Named([222, 240, 232]), [0.0; 3], Shape::Relief(relief));
        let bodies = vec![body];
        self.hung = Some(Arc::new(Thing {
            fit,
            pieces: vec![Piece {
                bodies,
                ..Piece::default()
            }],
            ..Thing::default()
        }));
    }

    /// Сохранить то, что мозг нарисовал сам: в следующий раз хватит одной строки. Имя должно быть
    /// новым словом, иначе рисунок подменил бы готовую вещь.
    pub(super) fn learn(&mut self, name: &str, thing: Thing) -> bool {
        let name = name.to_lowercase();
        let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let word = name.len() > 1 && name.len() < 20;
        let letters = |b: u8| b.is_ascii_lowercase() || b == b'_' || b == b'-';
        let taken = name == HUNG || STORE.things.contains_key(name) || people::is_known(name);
        if !word || !name.bytes().all(letters) || taken || thing.bodies() < 2 {
            return false;
        }
        self.own.retain(|(own, _)| **own != *name);
        if self.own.len() == MOST_OWN {
            self.own.remove(0);
        }
        self.own.push((name.into(), Arc::new(thing)));
        true
    }
}

/// Четыре цвета, в которых вещь встанет: названные мозгом, а чего он не назвал, то из набора.
pub(super) fn colours(asked: &[[u8; 3]], look: &[[u8; 3]]) -> [[u8; 3]; 4] {
    const ACCENT: [u8; 3] = [222, 72, 34];
    const DEEP: [u8; 3] = [58, 104, 91];
    const LIGHT: [u8; 3] = [222, 240, 232];
    let pick = |at: usize| {
        let own = look.get(at).or(look.first());
        asked.get(at).or(own).copied().unwrap_or(LIGHT)
    };
    let [first, second, third] = std::array::from_fn(pick);
    let warm = i32::from(first[0]) - i32::from(first[2]) > 70;
    [first, second, third, if warm { DEEP } else { ACCENT }]
}

/// Номер набора цветов: одинаковая вещь на одной картине всегда одного цвета, а на новой другая.
pub(super) fn chance(words: [&str; 3]) -> usize {
    let bytes = words.into_iter().flat_map(str::bytes);
    bytes.fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    }) as usize
}

impl Piece {
    /// Тела части, поставленные на картину.
    pub(super) fn put(&self, size: f32, turn: &Place, colours: &[[u8; 3]; 4]) -> Vec<Solid> {
        let bodies = self.bodies.iter();
        bodies.map(|body| body.put(size, turn, colours)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::solid::{Body, Ink, eyes, lump};
    use super::{Place, names};

    /// Глаза видны, какую глубину им ни напиши: у кошки и собаки они тонули в голове.
    #[test]
    fn eyes_lie_on_the_head() {
        let head = lump(&[Body::ball(Ink::Own(0), [0.0; 3], [10.0; 3])], 0.0);
        for deep in [-5.0, 9.0, 12.0] {
            let [left, ..] = eyes(&head, [0.0, 0.0, deep], 8.0, 2.0);
            let left = left.put(1.0, &Place::HERE, &[[0; 3]; 4]);
            assert!(left.place.point([0.0; 3])[2] >= deep.max(9.1), "{deep}");
        }
    }

    /// Незнакомая вещь не рисуется вовсе: всё, что обещано мозгу в его просьбе, должно лежать здесь.
    #[test]
    fn everything_promised_to_the_brain_is_in_store() {
        let language = include_str!("../../../../1-understand/alfred-plan/src/show/language.txt");
        let known: Vec<_> = names().collect();
        let promised = language.lines().find_map(|l| l.strip_prefix("Things: "));
        for name in promised.unwrap().split(' ') {
            assert!(known.contains(&name), "{name}");
        }
    }
}
