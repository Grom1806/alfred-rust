//! Растущая картина: новые части прилетают к тем, что уже стоят, ненужные уходят, а в конце вся
//! картина проясняется.
//!
//! Каждый раз летят только те точки, которым есть куда. Остальные стоят и перемены не замечают,
//! поэтому собеседник рядом с картиной и лист при ней живут своей жизнью.

use std::sync::Arc;

use super::plan::{Change, FOR_SHEET, Ready, Stood, Task};
use crate::cloud::{
    Dot, Halt, Mask, PAPER, flag, letters, match_places, sculpt_from, sculpt_part, stash,
};
use crate::dice::Dice;
use crate::flow::{Manner, Pour};
use crate::form::{BIG, Form, Rect, Setting, View, seen_at};
use crate::rig::{Age, Senses};
use crate::scene::Figure;

/// Перемена картины за одно перетекание.
pub struct Growth {
    /// С какой части фигуры начинается картина: раньше идут части собеседника, если он здесь.
    pub from: usize,
    /// Картина со всеми частями, какие будут стоять после него.
    pub figure: Arc<Figure>,
    /// Номера частей, которые приходят.
    pub come: Vec<usize>,
    /// Номера частей, которые уходят; [`BIG`] это крупная надпись.
    pub gone: Vec<usize>,
    /// Новая крупная надпись и середина её низа на экране.
    pub big: Option<(Arc<Mask>, [f32; 2])>,
    /// Шаг между точками в единицах картины.
    pub step: f32,
    /// Как картина будет видна, когда всё прилетит.
    pub view: View,
}

/// Часть растёт быстро: речь её не ждёт.
const GROWS: Manner = Manner {
    spread: 0.24,
    flight: 0.46,
    swirl: 12.0,
    arc: 0.16,
    squeeze: [0.35, 0.5],
    thick: 12.0,
    drop: 0.30,
    stays: false,
};

/// Проясняется картина на месте: лететь никому не нужно.
const CLEARS: Manner = Manner {
    spread: 0.75,
    flight: 0.34,
    swirl: 0.0,
    arc: 0.0,
    squeeze: [1.0, 1.0],
    thick: 3.0,
    drop: 0.30,
    stays: true,
};

/// Ненужные точки уходят раньше, чем придут последние новые.
const LEAVE_EARLY: f32 = 0.5;

impl Growth {
    /// Точки всего, что приходит, снизу вверх; их не больше `left`. `None`: лепку бросили.
    fn arrivals(&self, mut left: usize, seed: u64, halt: &Halt) -> Option<Vec<Dot>> {
        /// Одной части достаётся не больше такой доли оставшихся точек, но и не меньше скольких-то.
        const SHARE: f32 = 0.42;
        const FEWEST: usize = 260;
        let most = |left: usize, share: f32| ((left as f32 * share) as usize).max(FEWEST).min(left);
        let mut dots = Vec::new();
        for part in &self.come {
            let most = most(left, SHARE);
            let seed = seed + *part as u64;
            let made = sculpt_part(&self.figure, *part, self.step, most, seed, halt)?;
            left -= made.len();
            dots.extend(made);
        }
        if let Some((mask, _)) = &self.big {
            dots.extend(letters(mask, most(left, 0.4).min(9_000), seed));
        }
        Some(dots)
    }
}

impl Stood {
    /// Первые части новой картины собираются из всего, что было на экране. `form`: место показа.
    /// `None`: лепку бросили.
    pub fn first(self, growth: &Growth, form: Form, manner: Manner, halt: &Halt) -> Option<Ready> {
        let total = self.dots.len();
        let mut dots = growth.arrivals(total, self.seed, halt)?;
        let words = growth.figure.words;
        dots.extend(stash(&dots, words, total - dots.len(), self.seed));
        let form = grown_form(form, growth);
        let task = Task {
            from: self,
            to: (dots, form),
            manner,
        };
        Some(task.run())
    }

    /// Показ начинается с листа: он собирается из всего, что было на экране, а лишние точки ждут в
    /// нём своей очереди.
    pub fn opened(
        self,
        form: Form,
        window: Rect,
        manner: Manner,
        page: impl FnOnce(usize) -> Vec<Dot>,
    ) -> Ready {
        let total = self.dots.len();
        let mut dots = page(FOR_SHEET.min(total));
        dots.extend(stash(&dots, None, total - dots.len(), self.seed));
        let task = Task {
            from: self,
            to: (dots, form.with_sheet(Some(window))),
            manner,
        };
        task.run()
    }

    /// Части приходят и уходят, остальные стоят. `None`: лепку бросили.
    pub fn grown(self, growth: &Growth, halt: &Halt) -> Option<Ready> {
        /// Столько точек уже идут потоком подольше.
        const MANY: f32 = 22_000.0;
        let is_shown = |dot: &Dot| dot.flags & flag::MUTE == 0;
        let leaves = |dot: &Dot| is_shown(dot) && growth.gone.contains(&usize::from(dot.part));
        let mut slots = slots_where(&self.dots, leaves);
        let leaving = slots.len();
        slots.extend(self.spare());
        let mut dots = growth.arrivals(slots.len(), self.seed, halt)?;
        let coming = dots.len();
        slots.truncate(coming.max(leaving));

        // Кому не нашлось нового места, прячутся в том, что осталось стоять.
        let lost = slots.len() - coming;
        if lost > 0 {
            let stays = self.dots.iter().filter(|dot| is_shown(dot) && !leaves(dot));
            let stays: Vec<Dot> = stays.chain(&dots).copied().collect();
            let hidden = stash(&stays, growth.figure.words, lost, self.seed);
            let early = |i: usize| i as f32 / lost as f32 * LEAVE_EARLY;
            dots.extend(hidden.into_iter().enumerate().map(|(i, dot)| Dot {
                order: early(i),
                ..dot
            }));
        }
        let manner = Manner {
            spread: GROWS.spread + 0.4 * (slots.len() as f32 / MANY).min(1.0),
            ..GROWS
        };
        let form = grown_form(self.form.clone(), growth);
        Some(self.moved(&slots, dots, form, growth.view, manner))
    }

    /// Всё нарисовано: картина собирается заново из `count` точек, мельче и чётче, волной снизу
    /// вверх. Стоящие точки идут на ближайшие новые места. Так же она и редеет, когда точек не
    /// хватает. `None`: лепку бросили.
    pub fn refined(
        self,
        figure: &Arc<Figure>,
        view: View,
        count: usize,
        halt: &Halt,
    ) -> Option<Ready> {
        /// Насколько рваная у волны кромка.
        const RAGGED: f32 = 0.14;
        /// Стоящие точки мельчают, только когда новые уже сели между ними: иначе по картине шла бы
        /// прореха. Такая доля волны и есть это ожидание.
        const WAITS: f32 = 0.44;
        let from = self.form.guest().map_or(0, |guest| guest.from);
        let own = |dot: &Dot| {
            let part = usize::from(dot.part);
            dot.flags & flag::MUTE == 0 && part >= from && part < figure.parts.len()
        };
        let standing = slots_where(&self.dots, own);
        let made = sculpt_from(figure, from, count, self.seed, halt)?;
        let stood: Vec<Dot> = standing
            .iter()
            .map(|slot| self.dots[*slot as usize])
            .collect();
        let matched = match_places(&stood, &made);

        let mut setting = Setting::default();
        let form = self.form.clone().redrawn(Arc::clone(figure));
        form.settle(Age::default(), Senses::default(), &mut setting);
        let height = |dot: &Dot| -seen_at(dot, &setting)[1];
        let heights = made.iter().map(height);
        let (low, high) = heights.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), at| {
            (low.min(at), high.max(at))
        });
        let mut dice = Dice::new(self.seed ^ 0xC1EA);
        let mut wave = |dot: &Dot| {
            let up = (height(dot) - low) / (high - low).max(1.0);
            up * (1.0 - RAGGED) + dice.roll() * RAGGED
        };

        let (mut slots, mut dots, mut lost) = (Vec::new(), Vec::new(), Vec::new());
        let mut free = vec![true; made.len()];
        for (slot, place) in standing.iter().zip(&matched) {
            let Some(place) = place else {
                lost.push(*slot);
                continue;
            };
            free[*place as usize] = false;
            let dot = made[*place as usize];
            slots.push(*slot);
            dots.push(Dot {
                order: WAITS + wave(&dot) * (1.0 - WAITS),
                ..dot
            });
        }
        // Свободные места занимают те, кому ближнего не нашлось, а потом лишние.
        let mut hands = lost.into_iter().chain(self.spare());
        for (dot, _) in made.iter().zip(&free).filter(|(_, free)| **free) {
            let Some(slot) = hands.next() else {
                break;
            };
            slots.push(slot);
            dots.push(Dot {
                order: wave(dot) * (1.0 - WAITS),
                ..*dot
            });
        }
        // Кто и после этого без места, но был виден, прячется.
        let shown = |slot: &u32| self.dots[*slot as usize].flags & flag::MUTE == 0;
        let on_sheet = |slot: &u32| self.dots[*slot as usize].part == PAPER;
        let left: Vec<u32> = hands
            .filter(|slot| shown(slot) && !on_sheet(slot))
            .collect();
        dots.extend(stash(&made, figure.words, left.len(), self.seed));
        slots.extend(left);
        Some(self.moved(&slots, dots, form, view, CLEARS))
    }

    /// Точки, которые сейчас ничего не показывают: лишние, а за ними растворившиеся в листе.
    fn spare(&self) -> Vec<u32> {
        let mut spare = slots_where(&self.dots, |dot| dot.flags & flag::MUTE != 0);
        spare.extend(slots_where(&self.dots, |dot| {
            dot.part == PAPER && dot.flags & flag::MUTE == 0
        }));
        spare
    }

    /// Точки `slots` летят на места `dots`, остальные стоят.
    fn moved(self, slots: &[u32], dots: Vec<Dot>, form: Form, view: View, manner: Manner) -> Ready {
        let mut there = Setting::default();
        let mut arrived = form.clone();
        if let Some(guest) = arrived.guest_mut() {
            guest.view = view;
        }
        arrived.settle(Age::default(), Senses::default(), &mut there);
        let was = slots.iter().map(|slot| &self.dots[*slot as usize]);
        let from = middle(was, slots.len(), &self.setting);
        let to = middle(dots.iter(), dots.len(), &there);
        let pour = Pour::between(from, to, manner);
        Ready {
            pour: Pour { dots, ..pour }.among(&self.dots, slots),
            form,
            change: Change::Growth,
        }
    }
}

/// Место показа `form` после перемены `growth`. Рядом с собеседником картина начинается здесь же.
fn grown_form(form: Form, growth: &Growth) -> Form {
    let mut form = form
        .redrawn(Arc::clone(&growth.figure))
        .with_guest(growth.from, growth.view);
    if let Some(guest) = form.guest_mut() {
        match growth.big {
            Some((_, at)) => guest.big = Some(at),
            None if growth.gone.contains(&usize::from(BIG)) => guest.big = None,
            None => {}
        }
    }
    form
}

fn slots_where(dots: &[Dot], fits: impl Fn(&Dot) -> bool) -> Vec<u32> {
    let slots = (0..).zip(dots);
    slots
        .filter(|(_, dot)| fits(dot))
        .map(|(slot, _)| slot)
        .collect()
}

/// Середина точек на экране; хватает нескольких сотен из них.
fn middle<'a>(dots: impl Iterator<Item = &'a Dot>, count: usize, setting: &Setting) -> [f32; 2] {
    const PROBES: usize = 400;
    let mut sum = [0.0; 2];
    let mut seen = 0.0;
    for dot in dots.step_by(count / PROBES + 1) {
        let [x, y] = seen_at(dot, setting);
        sum = [sum[0] + x, sum[1] + y];
        seen += 1.0;
    }
    sum.map(|v| v / f32::max(seen, 1.0))
}
