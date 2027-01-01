//! Счётчик, как счёты: каждая единица это точка, посчитанные съезжаются влево.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::loose::{is_time, number};
use super::piece::{Caption, Desk, Piece, Tie, beside, digits_fit, digits_high, id};
use super::plan::Block;
use crate::deed::{Deed, Did};
use crate::kit::{Cursor, Icon, Rect, Style, Ui, mix};

/// Точек на одной проволоке.
const RAIL: u32 = 10;
/// Больше проволок не показываем: дальше точки не считают, а смотрят на нить.
const RAILS: u32 = 5;

/// Счётчик.
pub(super) struct Count {
    n: usize,
    name: Caption,
    asked: u32,
    at: u32,
    goal: Option<u32>,
    /// Крупнее цифры не бывают.
    most: f32,
}

/// Что помнится о счётчике.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    asked: u32,
    at: u32,
}

impl Count {
    const SIZE: f32 = 76.0;
    const WIRE: f32 = 30.0;
    const MOST: u32 = 999_999;
    /// Имена кнопок.
    const MORE: &str = "Ещё один";
    const LESS: &str = "Одним меньше";

    pub(super) fn new(n: usize, name: String, at: u32, goal: Option<u32>) -> Self {
        Self {
            n,
            name: Caption::new(name),
            asked: at,
            at,
            goal,
            most: Self::SIZE,
        }
    }

    /// Сколько всего точек: до цели, а без неё до ближайшего целого десятка.
    fn beads(&self) -> u32 {
        let whole = (self.at / RAIL + 1) * RAIL;
        self.goal.map_or(whole, |goal| goal.max(self.at))
    }

    /// С какой точки начинаются счёты: без цели видны последние десятки, прежние уже посчитаны.
    fn from(&self) -> u32 {
        match self.goal {
            Some(_) => 0,
            None => self.beads().saturating_sub(RAIL * RAILS),
        }
    }

    /// Сколько проволок; ноль: до цели слишком далеко, вместо счётов одна нить.
    fn rails(&self) -> u32 {
        match (self.beads() - self.from()).div_ceil(RAIL) {
            rails if rails > RAILS => 0,
            rails => rails,
        }
    }

    /// Счёты. Отвечает, до скольких досчитали нажатием на точку.
    fn abacus(&self, ui: &mut Ui<'_>, place: Rect) -> Option<u32> {
        let (ink, pale, wire, live) = (ui.look.ink, ui.look.rail, ui.look.line, ui.look.live);
        let (beads, from) = (self.beads(), self.from());
        let mut asked = None;
        for rail in 0..self.rails() {
            let y = place.y + Self::WIRE * (rail as f32 + 0.5);
            let first = from + rail * RAIL;
            let on = (beads - first).min(RAIL);
            // Короткая проволока короче: пять подходов не растягиваются на всё окно.
            let step = ((place.w - 40.0) / RAIL as f32).min(26.0);
            let long = step * on as f32 + 44.0;
            let me = id("wire", self.n, rail as usize);
            // Клавишами считают кнопками рядом: точку без указателя не выбрать.
            let touch = ui.touch(me, Rect::new(place.x - 4.0, y - 15.0, long + 8.0, 30.0));
            if touch.hot {
                ui.cursor(Cursor::Hand);
            }
            ui.line([place.x, y], [place.x + long, y], 1.0, wire);
            for i in 0..on {
                let number = first + i;
                let counted = number < self.at;
                let to = if counted { 0.0 } else { 1.0 };
                let slid = ui.spring(id("bead", self.n, number as usize), to, 13.0);
                let left = place.x + (i as f32 + 0.5) * step;
                let x = mix(left, left + 44.0, slid);
                let near = (-((x - touch.at[0]) / step).powi(2) * 1.4).exp() * touch.warm;
                let last = number + 1 == self.at;
                let paint = if last {
                    live
                } else {
                    pale.mix(ink, 1.0 - slid)
                };
                let r = step * mix(0.36, 0.25, slid) + near * 1.4;
                ui.dot([x, y], r, paint);
            }
            if touch.clicked {
                // Нажали на точку: посчитано вместе с ней, а посчитанную последней возвращают.
                let x = touch.at[0] - place.x;
                let mine = self.at.saturating_sub(first).min(on);
                let edge = step * mine as f32 + 22.0;
                let i = if x < edge {
                    x / step
                } else {
                    (x - 44.0) / step
                };
                let i = (i.max(0.0) as u32).min(on - 1);
                let to = first + i + 1;
                asked = Some(if to == self.at { to - 1 } else { to });
            }
        }
        asked
    }

    /// Нить вместо счётов: цель слишком далеко, чтобы считать точки глазами.
    fn thread(&self, ui: &mut Ui<'_>, place: Rect) {
        let (ink, pale, live) = (ui.look.ink, ui.look.rail, ui.look.live);
        let share = self.at as f32 / self.beads().max(1) as f32;
        let share = ui.spring(id("count share", self.n, 0), share.min(1.0), 9.0);
        let count = (place.w / 7.0).round().max(1.0);
        let y = place.y + Self::WIRE / 2.0;
        let head = place.x + place.w * share;
        for i in 0..=count as usize {
            let x = place.x + place.w * i as f32 / count;
            let done = x <= head;
            let r = if done { 2.4 } else { 1.5 };
            ui.dot([x, y], r, if done { ink } else { pale });
        }
        ui.dot([head, y], 5.4, live);
    }
}

impl Piece for Count {
    fn high(&mut self, ui: &mut Ui<'_>, _wide: f32) -> f32 {
        let digits = digits_high(self.most * ui.look.text);
        self.name.high(ui) + digits + 8.0 + Self::WIRE * self.rails().max(1) as f32
    }

    fn asks(&self, _ui: &mut Ui<'_>, _wide: f32, most: f32) -> Tie {
        self.name.asks(most.min(Self::SIZE))
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
        self.most = tie.most;
    }

    fn least(&self) -> f32 {
        230.0
    }

    fn likes(&self) -> f32 {
        380.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let rest = self.name.draw(ui, place);
        let high = digits_high(self.most * ui.look.text);
        // Кнопки у правого края, на середине высоты цифр.
        let middle = rest.y + high * 0.5;
        let mut to = None;
        let add = Rect::around([rest.right() - 24.0, middle], 48.0);
        let off = add.moved(-54.0, 0.0);
        let me = |i| id("count do", self.n, i);
        ui.fill(add, 14.0, ui.look.mint);
        if ui.icon_button(me(0), add, Icon::Add, 20.0, ink, Self::MORE) {
            to = Some(self.at + 1);
        }
        if ui.icon_button(me(1), off, Icon::Less, 20.0, soft, Self::LESS) {
            to = Some(self.at.saturating_sub(1));
        }
        let text = self.at.to_string();
        let room = off.x - rest.x - 60.0;
        let size = digits_fit(ui, &text, room, self.most);
        let left = rest.x - size * 0.06;
        let [wide, _] = ui.digits(id("count", self.n, 0), [left, rest.y], &text, size, ink);
        if let Some(goal) = self.goal {
            let from = (left + wide + 12.0, rest.y, size);
            let said = if self.at >= goal {
                "готово".to_owned()
            } else {
                format!("из {goal}")
            };
            beside(ui, &said, Style::new(16.0), from, off.x - from.0, soft);
        }
        let below = Rect {
            y: rest.y + high + 8.0,
            ..rest
        };
        if self.rails() == 0 {
            self.thread(ui, below);
        } else {
            to = to.or(self.abacus(ui, below));
        }
        if let Some(to) = to {
            self.at = to.min(Self::MOST);
            desk.touched = true;
            ui.stay_awake();
        }
    }

    fn kept(&self, _now: f64) -> Value {
        let kept = Kept {
            asked: self.asked,
            at: self.at,
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = Kept::deserialize(kept) else {
            return;
        };
        if kept.asked == self.asked {
            self.at = kept.at;
        }
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::Count { at, .. } = block {
            *at = self.at;
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            Deed::Reset => true,
            Deed::Set(value) | Deed::By(value) => number(value).is_some() && !is_time(value),
            _ => false,
        }
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        if matches!(deed, Deed::Press(_)) {
            [Self::MORE, Self::LESS].map(str::to_owned).to_vec()
        } else {
            Vec::new()
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let at = f64::from(self.at);
        let to = match deed {
            Deed::Reset => 0.0,
            Deed::Set(value) => number(value).unwrap_or(at),
            Deed::By(value) => at + number(value).unwrap_or(0.0),
            Deed::Press(name) if *name == Self::LESS => at - 1.0,
            Deed::Press(_) => at + 1.0,
            _ => at,
        };
        let to = to.round().clamp(0.0, f64::from(Self::MOST)) as u32;
        if std::mem::replace(&mut self.at, to) == to {
            return Did::Same;
        }
        desk.touched = true;
        Did::Done
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Count { at, .. } = block {
            self.asked = *at;
        }
    }
}
