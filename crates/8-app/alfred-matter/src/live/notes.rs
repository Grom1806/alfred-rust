//! Надписи поверх точек: подписи к частям картины и субтитры.
//!
//! Точками мелкий текст не прочесть, поэтому он лежит чистыми буквами на полупрозрачной бумаге.

use crate::cloud::Dot;
use crate::form::{BIG, Rect, Setting, seen_at};
use crate::math::{V3, lerp};
use crate::script::Spot;

/// Чем надпись служит: от этого зависят шрифт и поля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Подпись к части: стоит в стороне, к части идёт нить.
    Label,
    /// Подпись прямо на части: число над столбиком, буква на оси.
    Mark,
    /// Название всей картины.
    Title,
    /// Субтитры.
    Speech,
    /// Красная строка: что Альфред сейчас сделает.
    Alarm,
    /// Красная точка у лица; слов на ней нет.
    Spark,
    /// Точка знака под картиной.
    Bead,
    /// Тёмная кромка этой точки: без неё на светлом столе точки не видно.
    Rim,
}

impl Look {
    /// Как выглядит подпись, которая стоит в этом месте.
    pub(super) fn of(spot: Spot) -> Self {
        match spot {
            Spot::Beside => Self::Label,
            Spot::Title => Self::Title,
            Spot::Over | Spot::Under | Spot::At(_) => Self::Mark,
        }
    }
}

/// Надпись на экране в этом кадре.
#[derive(Clone, Debug)]
pub struct Note {
    /// Что написано.
    pub text: Box<str>,
    /// Чем она служит.
    pub look: Look,
    /// Место бумаги.
    pub place: Rect,
    /// К какой точке экрана от неё идёт нить.
    pub tie: Option<[f32; 2]>,
    /// Насколько она видна, от 0 до 1.
    pub shown: f32,
    /// Какая доля слов уже прозвучала, а у красной строки сколько осталось от срока.
    pub read: f32,
    /// Насколько сомкнулись капли красной строки; у остальных надписей ноль.
    pub grown: f32,
}

/// Подпись к части картины.
struct Label {
    part: usize,
    text: Box<str>,
    spot: Spot,
    /// К какому месту части она относится, в её координатах.
    on: V3,
    size: [f32; 2],
    /// С какой стороны от части она стоит: −1 слева, 1 справа.
    side: f32,
    /// На какой фразе её поставили.
    phrase: usize,
    /// Середина, где она сейчас, и куда идёт нить.
    at: Option<[f32; 2]>,
    anchor: [f32; 2],
    shown: f32,
    leaves: bool,
}

/// Все надписи показа.
#[derive(Default)]
pub(super) struct Notes {
    labels: Vec<Label>,
    speech: Option<Speech>,
    /// Нужны ли ещё кадры.
    moving: bool,
}

/// Больше подписей вокруг картины не прочесть.
const MOST: usize = 4;
/// Быстрота, с какой надписи появляются и едут за своей частью.
const FADES: f32 = 9.0;
/// Видимость подписи, пока речь о другой части.
const ASIDE: f32 = 0.25;

/// То, что нужно знать о картине, чтобы расставить подписи.
pub(super) struct Around<'a> {
    /// Места частей на экране.
    pub(super) setting: &'a Setting,
    /// С какой части фигуры начинается картина.
    pub(super) from: usize,
    /// Место картины.
    pub(super) room: Rect,
    /// Середина картины.
    pub(super) middle: [f32; 2],
    /// Верх картины: над ним пишется её название.
    pub(super) top: f32,
    /// Во сколько раз она увеличена.
    pub(super) grow: f32,
    /// Во сколько раз крупнее обычных буквы.
    pub(super) zoom: f32,
    /// О каких частях идёт речь; `None`, если обо всех.
    pub(super) lit: Option<&'a [usize]>,
}

/// Кусок фразы, который читается одним взглядом.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    /// С какого знака фразы он начинается.
    pub(super) from: usize,
    /// Его слова.
    pub(super) text: Box<str>,
    /// Размер вместе с полями.
    pub(super) size: [f32; 2],
}

impl Notes {
    /// Подписать часть `part` надписью размером `size`; пустая убирает прежнюю. Точка `on` в
    /// координатах части, `phrase`: номер фразы, которая звучит.
    pub(super) fn label(
        &mut self,
        part: usize,
        (text, size): (&str, [f32; 2]),
        spot: Spot,
        on: V3,
        phrase: usize,
    ) {
        let same = |old: &&mut Label| old.part == part && old.spot == spot && !old.leaves;
        if let Some(old) = self.labels.iter_mut().find(same)
            && *old.text == *text
        {
            // Руки подтвердили то, что и так написано: мигать ей незачем.
            old.phrase = phrase;
            return;
        }
        self.moving = true;
        if spot == Spot::Beside {
            for old in self.labels.iter_mut().filter(|old| old.part == part) {
                old.leaves |= old.spot == Spot::Beside;
            }
            let stand = self.labels.iter().filter(|label| label.is_beside());
            if stand.count() >= MOST
                && let Some(first) = self.labels.iter_mut().find(|label| label.is_beside())
            {
                first.leaves = true;
            }
        }
        if text.is_empty() {
            return;
        }
        self.labels.push(Label {
            part,
            text: text.into(),
            spot,
            on,
            size,
            side: 0.0,
            phrase,
            at: None,
            anchor: [0.0; 2],
            shown: 0.0,
            leaves: false,
        });
    }

    /// Началась фраза `phrase`: подписи, поставленные раньше прошлой, больше не нужны.
    pub(super) fn next_phrase(&mut self, phrase: usize) {
        const ENOUGH: usize = 2;
        let stand = self.labels.iter().filter(|label| label.is_beside());
        if stand.count() > ENOUGH {
            for label in self.labels.iter_mut().filter(|label| label.is_beside()) {
                label.leaves = label.phrase + 1 < phrase;
                self.moving |= label.leaves;
            }
        }
    }

    /// Частей, для которых `gone`, больше нет, и подписей к ним тоже.
    pub(super) fn forget(&mut self, gone: impl Fn(usize) -> bool) {
        for label in self.labels.iter_mut().filter(|label| gone(label.part)) {
            label.leaves = true;
            self.moving = true;
        }
    }

    /// Прозвучит фраза из кусков `pieces` за `seconds`. Прежняя сразу уступает ей место.
    pub(super) fn say(&mut self, pieces: Vec<Piece>, seconds: f32, now: f64) {
        let last = pieces.last();
        let whole = last.map_or(0, |last| last.from + last.text.chars().count());
        let shown = self.speech.as_ref().map_or(0.0, |speech| speech.shown);
        self.moving = true;
        self.speech = last.is_some().then_some(Speech {
            whole,
            pieces,
            since: now,
            seconds,
            leaves: false,
            shown,
        });
    }

    /// Договорил: субтитры гаснут.
    pub(super) fn hush(&mut self) {
        if let Some(speech) = &mut self.speech {
            speech.leaves = true;
            self.moving = true;
        }
    }

    /// Показ окончен: гаснет всё.
    pub(super) fn leave(&mut self) {
        self.forget(|_| true);
        self.hush();
    }

    /// Есть ли сейчас такие подписи.
    pub(super) fn has(&self, spot: Spot) -> bool {
        let mut labels = self.labels.iter();
        labels.any(|label| label.spot == spot && !label.leaves)
    }

    /// Не осталось ли ни одной надписи, даже гаснущей.
    pub(super) fn is_empty(&self) -> bool {
        self.labels.is_empty() && self.speech.is_none()
    }

    /// Двигаются ли ещё надписи.
    pub(super) fn moves(&self) -> bool {
        self.moving
    }

    /// Подвинуть всё на `dt` секунд и отдать надписи этого кадра. Без картины `around` подписи
    /// гаснут там, где стояли. Субтитры стоят серединой на `speech`.
    pub(super) fn turn(
        &mut self,
        around: Option<&Around>,
        speech: [f32; 2],
        now: f64,
        dt: f32,
    ) -> Vec<Note> {
        let soft = 1.0 - (-dt * FADES).exp();
        self.moving = false;
        let mut notes = Vec::new();
        let spots = around.map(|around| self.places(around));
        for (i, label) in self.labels.iter_mut().enumerate() {
            let lit = around.and_then(|around| around.lit);
            let is_lit = lit.is_none_or(|lit| lit.contains(&label.part));
            let to = match (label.leaves || around.is_none(), label.spot) {
                (true, _) => 0.0,
                (false, Spot::Beside) if !is_lit => ASIDE,
                _ => 1.0,
            };
            label.shown = lerp(label.shown, to, soft);
            let (spot, anchor) = match &spots {
                Some(spots) => spots[i],
                None => (label.at.unwrap_or_default(), label.anchor),
            };
            label.anchor = anchor;
            let at = label.at.get_or_insert(spot);
            *at = [lerp(at[0], spot[0], soft), lerp(at[1], spot[1], soft)];
            let away = (at[0] - spot[0]).abs() + (at[1] - spot[1]).abs();
            self.moving |= (label.shown - to).abs() > 0.01 || away > 0.4;
            let [w, h] = label.size;
            notes.push(Note {
                text: label.text.clone(),
                look: Look::of(label.spot),
                place: Rect {
                    x: at[0] - w / 2.0,
                    y: at[1] - h / 2.0,
                    w,
                    h,
                },
                tie: (label.spot == Spot::Beside).then_some(anchor),
                shown: label.shown,
                read: 1.0,
                grown: 0.0,
            });
        }
        let goes = |leaves: bool, shown: f32| leaves && shown < 0.02;
        self.labels
            .retain(|label| !goes(label.leaves || around.is_none(), label.shown));
        if let Some(said) = &mut self.speech {
            let (note, still) = said.turn(speech, now, soft);
            self.moving |= !still;
            notes.push(note);
        }
        let gone = |speech: &mut Speech| goes(speech.leaves, speech.shown);
        self.speech.take_if(gone);
        notes
    }

    /// Где каждая подпись должна стоять и к какой точке экрана она относится.
    fn places(&mut self, around: &Around) -> Vec<([f32; 2], [f32; 2])> {
        let anchors: Vec<[f32; 2]> = self
            .labels
            .iter()
            .map(|label| {
                let part = around.from + label.part;
                let dot = Dot {
                    pos: label.on,
                    part: u8::try_from(part).unwrap_or(BIG),
                    ..Dot::default()
                };
                seen_at(&dot, around.setting)
            })
            .collect();
        let mut spots: Vec<[f32; 2]> = Vec::with_capacity(self.labels.len());
        let mut lean = 0.0;
        for (label, anchor) in self.labels.iter_mut().zip(&anchors) {
            let spot = label.wants(*anchor, around, lean);
            lean += label.side;
            let [half_w, half_h] = label.size.map(|side| side / 2.0);
            let room = around.room;
            let (left, right) = (room.x + half_w - 40.0, room.x + room.w - half_w + 40.0);
            let (top, bottom) = (room.y + half_h - 60.0, room.y + room.h + 26.0);
            spots.push([
                spot[0].clamp(left.min(right), right.max(left)),
                spot[1].clamp(top.min(bottom), bottom.max(top)),
            ]);
        }
        self.push_apart(&mut spots);
        spots.into_iter().zip(anchors).collect()
    }

    /// Подписи не лежат друг на друге: каждая пара расходится вверх и вниз.
    fn push_apart(&self, spots: &mut [[f32; 2]]) {
        const ROUNDS: usize = 6;
        let fixed = |i: usize| self.labels[i].spot != Spot::Beside;
        for _ in 0..ROUNDS {
            for a in 0..spots.len() {
                for b in a + 1..spots.len() {
                    let gone = self.labels[a].leaves || self.labels[b].leaves;
                    if gone || (fixed(a) && fixed(b)) {
                        continue;
                    }
                    let (one, two) = (self.labels[a].size, self.labels[b].size);
                    let across =
                        f32::midpoint(one[0], two[0]) + 8.0 - (spots[a][0] - spots[b][0]).abs();
                    let down =
                        f32::midpoint(one[1], two[1]) + 6.0 - (spots[a][1] - spots[b][1]).abs();
                    if across <= 0.0 || down <= 0.0 {
                        continue;
                    }
                    let way = if spots[a][1] <= spots[b][1] {
                        -1.0
                    } else {
                        1.0
                    };
                    let both = if fixed(a) || fixed(b) { 1.0 } else { 0.5 };
                    if !fixed(a) {
                        spots[a][1] += way * down * both;
                    }
                    if !fixed(b) {
                        spots[b][1] -= way * down * both;
                    }
                }
            }
        }
    }
}

impl Label {
    /// Стоит ли она сбоку: таких много не нужно.
    fn is_beside(&self) -> bool {
        self.spot == Spot::Beside && !self.leaves
    }

    /// Где подпись стояла бы одна. `lean`: сколько подписей уже стоит справа, без стоящих слева.
    fn wants(&mut self, [x, y]: [f32; 2], around: &Around, lean: f32) -> [f32; 2] {
        let far = 52.0 * around.zoom;
        let [w, h] = self.size;
        match self.spot {
            Spot::Title => [around.middle[0], around.top - h / 2.0 - 12.0],
            Spot::Over => [x, y - h / 2.0 - 5.0],
            Spot::Under => [x, y + h / 2.0 + 9.0],
            Spot::At(_) => [x, y],
            Spot::Beside => {
                let [dx, dy] = [x - around.middle[0], y - around.middle[1]];
                if self.side == 0.0 {
                    let to_right = if dx.abs() > 34.0 * around.grow {
                        dx > 0.0
                    } else {
                        lean <= 0.0
                    };
                    self.side = if to_right { 1.0 } else { -1.0 };
                } else if dx * self.side < -60.0 * around.grow {
                    // Картина выросла, и часть оказалась с другого бока.
                    self.side = -self.side;
                }
                let up = if dy > 60.0 { 4.0 } else { 30.0 };
                [x + self.side * (far + w / 2.0), y - up * around.zoom]
            }
        }
    }
}

/// Фраза, которая звучит.
struct Speech {
    pieces: Vec<Piece>,
    /// Сколько в ней знаков.
    whole: usize,
    since: f64,
    seconds: f32,
    leaves: bool,
    shown: f32,
}

impl Speech {
    /// Кусок, который звучит сейчас. Второй ответ: стоит ли он уже спокойно.
    fn turn(&mut self, [x, y]: [f32; 2], now: f64, soft: f32) -> (Note, bool) {
        let share = ((now - self.since) as f32 / self.seconds.max(0.01)).clamp(0.0, 1.0);
        let said = share * self.whole as f32;
        let begun = self
            .pieces
            .partition_point(|piece| piece.from as f32 <= said);
        let number = begun.saturating_sub(1);
        let piece = &self.pieces[number];
        let long = piece.text.chars().count().max(1) as f32;
        let to = if self.leaves { 0.0 } else { 1.0 };
        self.shown = lerp(self.shown, to, soft);
        let [w, h] = piece.size;
        let note = Note {
            text: piece.text.clone(),
            look: Look::Speech,
            place: Rect {
                x: x - w / 2.0,
                y: y - h / 2.0,
                w,
                h,
            },
            tie: None,
            shown: self.shown,
            read: ((said - piece.from as f32) / long).clamp(0.0, 1.0),
            grown: 0.0,
        };
        (note, share >= 1.0 && (self.shown - to).abs() < 0.01)
    }
}

/// Сколько секунд звучит фраза, если этого никто не сказал.
pub(super) fn seconds_of(text: &str) -> f32 {
    (text.chars().count() as f32 * 0.066 + 0.45).max(1.5)
}

/// Разрезать фразу на куски, которые читаются одним взглядом: почти равные, не длиннее `longest`
/// знаков, разрыв охотнее после знака препинания и не после предлога. У каждого куска номер знака,
/// с которого он начинается.
pub(super) fn pieces(text: &str, longest: usize) -> Vec<(usize, Box<str>)> {
    let mut at = 0;
    let words: Vec<(usize, &str)> = text
        .split_whitespace()
        .map(|word| {
            let from = at;
            at += word.chars().count() + 1;
            (from, word)
        })
        .collect();
    let whole = at.saturating_sub(1);
    let goal = whole as f32 / whole.div_ceil(longest).max(1) as f32;
    let ends = |next: usize| words.get(next).map_or(whole, |(from, _)| from - 1);
    // Лучший разрез первых `n` слов: чего он стоит и где начинается его последний кусок.
    let mut best = vec![(0.0_f32, 0_usize)];
    for n in 1..=words.len() {
        let cost = |from: usize| {
            let long = ends(n) - words[from].0;
            let uneven = (long as f32 - goal) / goal;
            // Слово длиннее строки не режется.
            let over = if long > longest && from + 1 < n {
                1e3
            } else {
                0.0
            };
            best[from].0 + over + 0.7 * uneven * uneven + hitch(&words, n)
        };
        let costs = (0..n).map(|from| (cost(from), from));
        best.push(costs.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default());
    }
    let (mut pieces, mut n) = (Vec::new(), words.len());
    while n > 0 {
        let from = best[n].1;
        let line: Vec<&str> = words[from..n].iter().map(|(_, word)| *word).collect();
        pieces.push((words[from].0, line.join(" ").into()));
        n = from;
    }
    pieces.reverse();
    pieces
}

/// Насколько неловко оборвать фразу перед словом `next`.
fn hitch(words: &[(usize, &str)], next: usize) -> f32 {
    let Some((_, after)) = words.get(next) else {
        return 0.0;
    };
    let before = words[next - 1].1;
    if before.ends_with([',', ':', ';', '.', '!', '?', '…']) {
        return 0.05;
    }
    let hangs = before.chars().count() <= 3;
    let clings = matches!(*after, "бы" | "б" | "же" | "ж" | "ли");
    0.3 + if hangs { 0.35 } else { 0.0 } + if clings { 0.6 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_phrase_breaks_where_one_breathes() {
        let text = "Температура горения в цилиндре выше двух тысяч градусов, поэтому \
                    двигателю нужна вода, которая уносит лишнее тепло к радиатору.";
        let found = pieces(text, 72);
        assert_eq!(found.len(), 2);
        assert!(found[0].1.ends_with(','), "{:?}", found[0].1);
        assert!(found.iter().all(|(_, piece)| piece.chars().count() <= 72));
        let joined: Vec<&str> = found.iter().map(|(_, piece)| &**piece).collect();
        assert_eq!(
            joined.join(" "),
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let second = text.chars().skip(found[1].0).take(5).collect::<String>();
        assert!(found[1].1.starts_with(second.trim()));
        assert_eq!(pieces("  ", 72), []);
        let text = "Произведение равно нулю, только когда хотя бы один из множителей равен нулю.";
        assert_eq!(&*pieces(text, 72)[0].1, "Произведение равно нулю,");
    }
}
