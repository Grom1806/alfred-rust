//! Рисунок строками: мозг пишет картину словами, одна строка это одна вещь или одно тело.
//!
//! Здесь нет списка картин нарочно. Мозг придумывает картину под каждую фразу заново, а код только
//! ставит вещи так, чтобы они стояли ровно: чашка на стол, человек на стул, руки на клавиши. Строки
//! приходят по одной, пока мозг ещё думает, и картина растёт вместе с ними. Непонятая строка
//! пропускается: одна ошибка не должна стоить всей картины.

mod beast;
mod library;
mod people;
mod picture;
mod place;
mod pose;
mod signs;
mod solid;
mod wish;

use std::collections::HashMap;
use std::sync::Arc;

use library::{Thing, chance, colours};
pub use library::{Things, names};
use people::Pose;
pub use picture::{Drawn, FACING, Picture, Reach};
use picture::{key, roll};
pub(crate) use solid::numbers;
use solid::{Body, three};
use wish::Wish;

use crate::math::{Place, V3, add, scale, sub};
use crate::scene::{Move, MoveKind, Part};

/// Больше частей рядом с собеседником не поместится: остальные места заняты им самим.
pub const MOST_PARTS: usize = 34;
/// Больше тел лепить слишком долго.
const MOST_BODIES: usize = 340;
/// Дальше этого части не ездят и не поворачиваются.
const FARTHEST: f32 = 1800.0;

/// Картина, которая растёт по строке.
pub struct Sketch {
    drafts: Vec<Draft>,
    /// Где какая часть; повторённое имя достаётся новой.
    by: HashMap<Box<str>, usize>,
    /// Часть, которую сейчас дописывают.
    current: Option<usize>,
    bodies: usize,
    /// Во сколько раз первая вещь крупнее своей настоящей величины: остальные встают с ней вровень.
    scale: f32,
    ready: usize,
    /// Повторённая картина приходит в других цветах.
    salt: Box<str>,
}

/// Часть картины и то, что нужно, чтобы поставить на неё следующую.
struct Draft {
    call: Box<str>,
    drawn: Drawn,
    /// Её место на картине и поворот вместе с опорой.
    pivot: V3,
    frame: Place,
    /// Насколько её приподняли, чтобы она легла ровно на верх вещи.
    lift: f32,
    stood: Option<Stood>,
}

/// Вещь из запаса, которая уже стоит.
#[derive(Clone)]
struct Stood {
    thing: Arc<Thing>,
    /// Имя в запасе и которая из его расцветок взята.
    name: Box<str>,
    look: usize,
    size: f32,
    /// Во сколько раз крупнее настоящей величины то, что встанет рядом.
    scale: f32,
    turn: f32,
    place: Place,
}

impl Sketch {
    /// Чистая картина. `salt` меняет цвета вещей: с одинаковым картина выйдет одинаковой.
    pub fn new(salt: &str) -> Self {
        Self {
            drafts: Vec::new(),
            by: HashMap::new(),
            current: None,
            bodies: 0,
            scale: 0.0,
            ready: 0,
            salt: salt.into(),
        }
    }

    /// Сколько первых частей дописаны и больше не изменятся: последняя ещё пишется.
    pub fn ready(&self) -> usize {
        self.ready
    }

    /// Больше строк к этим частям не будет.
    pub fn close(&mut self) {
        self.rest();
        self.current = None;
        self.ready = self.drafts.len();
    }

    /// Номер части по имени, которым её назвал мозг.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.by.get(name).copied()
    }

    /// Часть, какой она написана.
    pub fn drawn(&self, number: usize) -> Option<&Drawn> {
        self.drafts.get(number).map(|draft| &draft.drawn)
    }

    /// С этих слов начинаются строки рисунка.
    pub(crate) fn knows(word: &str) -> bool {
        const WORDS: [&str; 12] = [
            "use", "part", "flow", "arrow", "waves", "melt", "move", "from", "then", "roams",
            "more", "keep",
        ];
        solid::is_shape(word) || WORDS.contains(&word)
    }

    /// Прочитать строку рисунка. `false`: строка не понята и пропущена.
    pub fn line(&mut self, words: &[&str], things: &mut Things) -> bool {
        let Some((kind, rest)) = words.split_first() else {
            return true;
        };
        match *kind {
            "use" => Wish::read(rest, things)
                .and_then(|wish| self.stand(wish, things))
                .is_some(),
            "part" => {
                let (on, place) = match rest {
                    [_, "on", on, place @ ..] => (Some(*on), place),
                    _ => (None, rest.get(1..).unwrap_or_default()),
                };
                let name = rest.first().filter(|_| self.drafts.len() < MOST_PARTS);
                let Some(name) = name else {
                    self.current = None;
                    return false;
                };
                let part = self.open(name, on, three(&numbers(place, 600.0), 0));
                self.ready = part;
                true
            }
            "flow" | "arrow" | "waves" => {
                self.rest();
                self.current = None;
                self.sign(kind, rest).is_some()
            }
            // Прежняя вещь дописана, дальше пойдут новые.
            "more" => {
                self.rest();
                self.current = None;
                true
            }
            "keep" => self.keep(rest.first().copied(), things),
            word if solid::is_shape(word) => self.body(words),
            _ => self.current.is_some_and(|part| self.detail(part, words)),
        }
    }

    /// Нарисованное тело. Если часть ещё не начата, она начинается сама.
    fn body(&mut self, words: &[&str]) -> bool {
        if self.bodies >= MOST_BODIES {
            return false;
        }
        let part = match self.current {
            Some(part) => part,
            None if self.drafts.len() < MOST_PARTS => self.open("a", None, [0.0; 3]),
            None => return false,
        };
        let draft = &mut self.drafts[part];
        let Some(body) = Body::read(words, draft.pivot, false) else {
            return false;
        };
        let solid = body.put(1.0, &Place::HERE, &[[0; 3]; 4]);
        draft.drawn.part.solids.push(solid);
        self.bodies += 1;
        true
    }

    /// Сплавленность, движения и ключи части.
    fn detail(&mut self, part: usize, words: &[&str]) -> bool {
        let [kind, rest @ ..] = words else {
            return false;
        };
        let draft = &mut self.drafts[part].drawn.part;
        let given = numbers(rest, FARTHEST);
        let last = draft.keys.last().copied();
        match *kind {
            "melt" => draft.blend = given.first().copied().unwrap_or(12.0).clamp(0.0, 30.0),
            "roams" => draft.roams = true,
            "move" => {
                // Одинаковые движения разных частей не должны идти в ногу.
                let step = read_move(rest, (part as f32 * 0.37).fract());
                let Some(step) = step.filter(|_| draft.moves.len() < 4) else {
                    return false;
                };
                draft.moves.push(step);
            }
            "from" if last.is_none() => draft.keys.push(key(0.0, &given)),
            "from" => {}
            "then" => {
                let Some((time, way)) = given.split_first() else {
                    return false;
                };
                if draft.keys.len() > 24 {
                    return false;
                }
                let before = last.unwrap_or_else(|| {
                    let still = key(0.0, &[]);
                    draft.keys.push(still);
                    still
                });
                draft.keys.push(key(time.max(before.t + 0.05), way));
                let keys = draft.keys.clone();
                let facing = self.drafts[part].drawn.facing;
                let all = self.drafts.iter_mut().map(|draft| &mut draft.drawn);
                roll(part, &keys, &facing, all);
            }
            _ => return false,
        }
        true
    }

    /// Начать новую часть, нарисованную самим мозгом: её оси всегда как у всей картины.
    fn open(&mut self, name: &str, on: Option<&str>, at: V3) -> usize {
        self.rest();
        let name = short(name);
        let on = on.and_then(|on| self.find(on));
        let on = on.filter(|on| self.find(name) != Some(*on));
        let turn = on.map(|on| self.drafts[on].frame.back());
        let part = self.add(name, on, at, turn);
        self.current = Some(part);
        part
    }

    /// Добавить часть с местом `at` на картине и поворотом `turn` внутри опоры.
    fn add(&mut self, call: &str, on: Option<usize>, at: V3, turn: Option<Place>) -> usize {
        let under = on.map(|on| &self.drafts[on]);
        let frame = under.map_or(Place::HERE, |under| under.frame);
        let base = under.map_or([0.0; 3], |under| under.pivot);
        let turn = turn.unwrap_or(Place::HERE);
        let number = self.drafts.len();
        let draft = Draft {
            call: call.into(),
            drawn: Drawn {
                part: Part {
                    id: format!("p{number}").into(),
                    parent: on,
                    place: Place::at(frame.back().way(sub(at, base))).of(&turn),
                    blend: 0.0,
                    moves: Vec::new(),
                    keys: Vec::new(),
                    poses: Vec::new(),
                    late: 0.0,
                    roams: false,
                    solids: Vec::new(),
                },
                of: None,
                instead: self.by.insert(call.into(), number),
                swing: None,
                wheel: None,
                facing: Place::HERE,
            },
            pivot: at,
            frame: frame.of(&turn),
            lift: under.map_or(0.0, |under| under.lift),
            stood: None,
        };
        self.drafts.push(draft);
        number
    }

    /// Поставить вещь из запаса.
    fn stand(&mut self, mut wish: Wish, things: &mut Things) -> Option<usize> {
        self.rest();
        self.current = None;
        if self.drafts.len() >= MOST_PARTS {
            return None;
        }
        // Опоры ещё нет: «сидит на кресле» ставит и кресло.
        if let Some(on) = wish.on.filter(|on| self.find(on).is_none())
            && let Some(name) = things.known(on)
            && !people::is_known(&name)
            && name != wish.name
        {
            let under = Wish {
                name,
                call: Some(on),
                at: wish.at,
                ..Wish::default()
            };
            if self.stand(under, things).is_some() {
                wish.at = [0.0; 3];
            }
        }
        let mut pose = Pose::new(&wish.words);
        let mut thing = things.get(&wish.name, &pose)?;
        let on = wish.on.and_then(|on| self.find(on));
        let perch = on.map(|on| self.perch(on));
        let stood = on.and_then(|on| self.drafts[on].stood.clone());

        let low = stood.is_some() && (wish.at[1] < 0.0 || pose.sits() || pose.lies());
        let by = [wish.at[0], if low { 0.0 } else { wish.at[1] }, wish.at[2]];
        let mut place = add(perch.map_or([0.0; 3], |perch| perch.at), by);

        let long = thing.long();
        let near = stood.as_ref().map_or(self.scale, |stood| stood.scale);
        // Мелкое без размера чуть крупнее, чем в жизни, как в детской книжке: чашку рядом с
        // человеком должно быть видно.
        let big = (60.0 / long).powf(0.42).clamp(1.0, 2.3);
        let mut size = match wish.size {
            Some(size) => size.clamp(4.0, 600.0) / long,
            None if near > 0.0 => near * big,
            None if long > 150.0 => 230.0 / long,
            None => 170.0 / long,
        };
        let seat = stood.as_ref().filter(|seat| seat.is_seat());
        if let Some((seat, knee)) = seat.zip(thing.knee) {
            // На стуле и скамейке сидят по росту: иначе ноги висят высоко над полом.
            size = size.clamp(0.88 * seat.size, 1.2 * seat.size);
            place = add(place, seat.brink(knee * size));
        }
        let around = if wish.size.is_some() {
            size / big
        } else {
            size
        };
        if self.scale == 0.0 {
            self.scale = around;
        }
        let with_seat = stood
            .as_ref()
            .filter(|_| thing.knee.is_some() || thing.lies);
        let usual = with_seat.map_or(thing.turn, |seat| seat.turn);
        let turn = wish.turn.unwrap_or(usual);
        if thing.knee.is_some() {
            pose.seat = Some(place[1] / size);
            pose.desk = self.desk_before(place, turn, size);
            thing = things.get(&wish.name, &pose)?;
        }

        let call = wish
            .call
            .map_or_else(|| self.free_name(&wish.name), |call| short(call).into());
        let look = self.look_for(&wish.name, &call, thing.looks.len());
        let colours = colours(
            &wish.colours,
            thing.looks.get(look).map_or(&[], Vec::as_slice),
        );
        let tilt = wish.tilt.map_or(Place::HERE, Place::turn);
        let facing = tilt.of(&Place::turn([0.0, turn, 0.0]));
        let under = perch.map(|perch| perch.part);
        let scale = if wish.size.is_none() && near > 0.0 {
            near
        } else {
            around
        };
        let stood = Stood {
            thing,
            name: wish.name,
            look,
            size,
            scale,
            turn,
            place: facing,
        };
        let main = self.build(&call, under, place, stood, &colours);
        self.ready = main;
        self.current = Some(main);
        Some(main)
    }

    /// Расцветка вещи из `count`: такая, какой у стоящих тёзок ещё нет. Два друга рядом не должны
    /// оказаться близнецами.
    fn look_for(&self, name: &str, call: &str, count: usize) -> usize {
        let count = count.max(1);
        let first = chance([name, call, &self.salt]) % count;
        let is_taken = |look: &usize| {
            let mut stood = self.drafts.iter().filter_map(|draft| draft.stood.as_ref());
            stood.any(|stood| *stood.name == *name && stood.look == *look)
        };
        let mut free = (0..count).map(|step| (first + step) % count);
        free.find(|look| !is_taken(look)).unwrap_or(first)
    }

    /// Собрать вещь из её частей. Чему не хватило места, то остаётся неподвижной частью целого.
    fn build(
        &mut self,
        call: &str,
        on: Option<usize>,
        at: V3,
        stood: Stood,
        colours: &[[u8; 3]; 4],
    ) -> usize {
        let Stood { thing, size, .. } = &stood;
        let (thing, size) = (Arc::clone(thing), *size);
        let facing = stood.place;
        let frame = on.map_or(Place::HERE, |on| self.drafts[on].frame);
        // Поворот вещи в осях опоры.
        let own = frame.back().of(&facing);
        let crowded = self.drafts.len() + thing.pieces.len() > MOST_PARTS
            || self.bodies + thing.bodies() > MOST_BODIES;
        self.bodies += thing.bodies();
        let main = self.add(call, on, at, None);
        self.drafts[main].stood = Some(stood);
        self.drafts[main].drawn.facing = facing;
        for (number, piece) in thing.pieces.iter().enumerate() {
            if number > 0 && crowded {
                let home = Place::at(own.way(scale(piece.at, size))).of(&own);
                let solids = piece.put(size, &home, colours);
                self.drafts[main].drawn.part.solids.extend(solids);
                continue;
            }
            let part = if number == 0 {
                main
            } else {
                let holder = piece.on.as_deref();
                let holder = holder.and_then(|on| self.find(&format!("{call}.{on}")));
                let holder = holder.unwrap_or(main);
                let at = add(at, facing.way(scale(piece.at, size)));
                let turn = (holder == main).then_some(own);
                self.add(&format!("{call}.{}", piece.call), Some(holder), at, turn)
            };
            let turn = if number == 0 { &own } else { &Place::HERE };
            let drawn = &mut self.drafts[part].drawn;
            drawn.part.blend = piece.blend * size;
            drawn.part.moves = piece.moves.iter().map(|step| step.sized(size)).collect();
            drawn.part.solids = piece.put(size, turn, colours);
            drawn.of = (number > 0).then_some(main);
            drawn.wheel = piece.roll.map(|radius| radius * size);
            drawn.swing = piece
                .swing
                .map(|way| std::array::from_fn(|i| if i < 3 { way[i] * size } else { way[i] }));
        }
        main
    }

    fn free_name(&self, name: &str) -> Box<str> {
        if self.find(name).is_none() {
            return name.into();
        }
        let names = (2..).map(|number| format!("{name}{number}"));
        let mut free = names.filter(|name| self.find(name).is_none());
        free.next().map_or_else(|| name.into(), Into::into)
    }
}

fn short(name: &str) -> &str {
    let end = name.char_indices().nth(24).map_or(name.len(), |(at, _)| at);
    &name[..end]
}

/// `sway 5 3 .2`: движение, размах, период и сдвиг. У вращения вторым стоит ось.
fn read_move(words: &[&str], phase: f32) -> Option<Move> {
    let (kind, rest) = words.split_first()?;
    let axis = match rest.get(1) {
        Some(&"x") => 0,
        Some(&"z") => 2,
        _ => 1,
    };
    let (kind, most) = match *kind {
        "sway" => (MoveKind::Sway, 60.0),
        "nod" => (MoveKind::Nod, 40.0),
        "turn" => (MoveKind::Turn, 180.0),
        "bob" => (MoveKind::Bob, 60.0),
        "slide" => (MoveKind::Slide, 90.0),
        "push" => (MoveKind::Push, 60.0),
        "hop" => (MoveKind::Hop, 70.0),
        "pulse" => (MoveKind::Pulse, 0.4),
        "breathe" => (MoveKind::Breathe, 0.12),
        "blink" => (MoveKind::Blink, 1.0),
        "spin" => (MoveKind::Spin(axis), 720.0),
        _ => return None,
    };
    let given = numbers(rest, FARTHEST);
    let given = |at: usize| given.get(at).copied();
    Some(Move {
        kind,
        amount: given(0).unwrap_or(0.0).clamp(-most, most),
        period: given(1).unwrap_or(3.0).clamp(0.15, 20.0),
        phase: given(2).unwrap_or(phase).clamp(0.0, 1.0),
        when: None,
    })
}

impl Move {
    /// То же движение вещи, которая в `size` раз крупнее: длины растут вместе с ней, углы нет.
    fn sized(self, size: f32) -> Self {
        let long = matches!(
            self.kind,
            MoveKind::Bob | MoveKind::Slide | MoveKind::Push | MoveKind::Hop
        );
        let amount = if long {
            self.amount * size
        } else {
            self.amount
        };
        Self { amount, ..self }
    }
}
