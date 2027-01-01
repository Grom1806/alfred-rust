//! Как список выглядит: «2 из 5», строки под рукой и строка, в которую дописывают.

use std::f32::consts::{PI, TAU};

use super::list::{Act, Drag, FOOT, List, ROW, Row, WORDS};
use super::piece::{Desk, beside, id};
use crate::kit::{EditAsk, Grip, Icon, Rect, Style, Ui, mix, spread};

/// Насколько слова правее края: там стоит кольцо.
pub(super) const TEXT: f32 = 36.0;
/// Место справа под крестик.
pub(super) const CROSS: f32 = 40.0;

impl List {
    /// «2 из 5» и по точке на строку: какие уже отмечены.
    pub(super) fn tally(&self, ui: &mut Ui<'_>, place: Rect) {
        const SIZE: f32 = 54.0;
        const STEP: f32 = 14.0;
        let (ink, soft, pale, live) = (ui.look.ink, ui.look.soft, ui.look.pale, ui.look.live);
        let (done, all) = (self.done(), self.rows.len());
        let digits = id("list done", self.n, 0);
        let left = place.x - SIZE * 0.06;
        let [wide, _] = ui.digits(digits, [left, place.y], &done.to_string(), SIZE, ink);
        let x = left + wide + 9.0;
        let said = format!("из {all}");
        let style = Style::new(16.0);
        let wide = beside(ui, &said, style, (x, place.y, SIZE), 120.0, soft);
        let from = x + wide + 20.0;
        let room = place.right() - from;
        let most = (room / 7.0).floor().max(1.0) as usize;
        let count = all.min(most);
        let step = (room / count as f32).min(STEP);
        let y = place.y + SIZE * ui.look.text * 0.835 - 5.0;
        let next = self.rows.iter().position(|row| !row.done);
        // Всё отмечено: по точкам один раз пробегает волна.
        let over = ui.spring(id("list over", self.n, 0), f32::from(done == all), 3.0);
        for i in 0..count {
            let at = i * all / count;
            let Some(row) = self.rows.get(at) else {
                continue;
            };
            let on = ui.spring(id("list bead", self.n, row.key), f32::from(row.done), 9.0);
            let is_next = next == Some(at);
            let paint = if is_next { live } else { pale.mix(ink, on) };
            let hot = ui.warmth(id("list row", self.n, row.key));
            let pop = 1.0 + 0.5 * (on * PI).sin() + 0.35 * hot;
            let wave = if done == all && over < 1.0 {
                ui.wave_over(over, i as f32 / count as f32)
            } else {
                1.0
            };
            let at = [from + (i as f32 + 0.5) * step, y];
            ui.dot(at, step * 0.32 * pop * wave, paint);
        }
    }

    /// Все строки. Отвечает, что сделали.
    pub(super) fn lines(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) -> Option<Act> {
        let mut act = None;
        let mut slot = 0.0;
        let rows = std::mem::take(&mut self.rows);
        for row in &rows {
            let high = row.high[2];
            let key = id("list y", self.n, row.key);
            let held = self.drag.as_ref().is_some_and(|drag| drag.key == row.key);
            let y = if held && self.drag.as_ref().is_some_and(|drag| drag.moved) {
                ui.warmth(key)
            } else {
                ui.spring(key, slot, 18.0)
            };
            let line = Rect::new(place.x - 8.0, place.y + y, place.w + 16.0, high);
            if held || ui.sees(line) {
                act = act.or(self.line(ui, line, slot + place.y, row));
            }
            slot += high;
        }
        self.rows = rows;
        self.settle(ui);
        desk.touched |= self.drag.as_ref().is_some_and(|drag| drag.moved);
        act
    }

    /// Строка в руке встаёт на ближайшее к ней место, остальные расступаются.
    fn settle(&mut self, ui: &Ui<'_>) {
        let Some(drag) = self.drag.as_ref().filter(|drag| drag.moved) else {
            return;
        };
        let Some(from) = self.rows.iter().position(|row| row.key == drag.key) else {
            return;
        };
        let top = ui.warmth(id("list y", self.n, drag.key));
        let row = self.rows.remove(from);
        let mut best = (f32::MAX, 0);
        let mut slot = 0.0;
        for at in 0..=self.rows.len() {
            let far = (slot - top).abs();
            if far < best.0 {
                best = (far, at);
            }
            slot += self.rows.get(at).map_or(0.0, |row| row.high[2]);
        }
        self.rows.insert(best.1, row);
    }

    /// Одна строка; `rest`: где она стояла бы, если бы её не держали.
    fn line(&mut self, ui: &mut Ui<'_>, line: Rect, rest: f32, row: &Row) -> Option<Act> {
        let me = id("list row", self.n, row.key);
        let mut act = None;
        let warm = ui.warmth(me);
        let led = self
            .drag
            .as_ref()
            .is_some_and(|d| d.key == row.key && d.moved);
        // Крестик лежит на строке, поэтому спрашивает о руке раньше неё.
        if warm > 0.05 && !led {
            let cross = Rect::new(line.right() - 42.0, line.y + 5.0, 36.0, 36.0);
            let soft = ui.look.soft.faded(warm);
            let key = id("list cross", self.n, row.key);
            if ui.icon_button(key, cross, Icon::Close, 13.0, soft, "Убрать") {
                act = Some(Act::Remove(row.key));
            }
        }
        let touch = ui.button(me, line);
        match (touch.grip, &mut self.drag) {
            (Grip::Taken, drag) => {
                *drag = Some(Drag {
                    key: row.key,
                    grip: touch.at[1] - line.y,
                    moved: false,
                });
            }
            (Grip::Held, Some(drag)) => {
                let top = touch.at[1] - drag.grip;
                drag.moved |= (top - rest).abs() > 6.0;
                if drag.moved {
                    let was = ui.warmth(id("list y", self.n, row.key));
                    let y = top - (line.y - was);
                    ui.set_spring(id("list y", self.n, row.key), y);
                }
            }
            (Grip::Dropped, drag) => {
                let moved = drag.take().is_some_and(|drag| drag.moved);
                if touch.clicked && !moved && act.is_none() {
                    act = Some(Act::Flip(row.key));
                }
            }
            _ if touch.clicked && act.is_none() => act = Some(Act::Flip(row.key)),
            _ => {}
        }
        if led {
            let lifted = line;
            ui.above(|ui| {
                ui.fill(lifted, 10.0, ui.look.paper);
                ui.fill(lifted, 10.0, ui.look.mint);
                self.inside(ui, lifted, row, 1.0);
            });
        } else {
            ui.fill(line, 10.0, ui.look.mint.faded(touch.warm * 0.8));
            self.inside(ui, line, row, touch.warm);
        }
        act
    }

    /// Кольцо, слова и точки поверх них.
    fn inside(&self, ui: &mut Ui<'_>, line: Rect, row: &Row, warm: f32) {
        let seen = ui.spring(id("list in", self.n, row.key), 1.0, 8.0);
        let done = ui.spring(id("list strike", self.n, row.key), f32::from(row.done), 7.5);
        let x = line.x + 8.0;
        ring(ui, [x + 11.0, line.y + ROW / 2.0], done, warm, seen);
        let wide = line.w - 16.0 - TEXT - CROSS;
        let [first, high] = ui.measure(&row.text, WORDS, wide);
        let ink = ui.look.ink.mix(ui.look.soft, done).faded(seen);
        let place = Rect::new(x + TEXT, line.y + (line.h - high) / 2.0, wide, high);
        ui.words(&row.text, WORDS, place, ink);
        if done > 0.0 {
            let one = WORDS.size * ui.look.text * WORDS.lead;
            let whole = ui.measure(&row.text, WORDS.lines(1), 4_000.0)[0];
            let second = if high > one * 1.5 {
                (whole - first).clamp(0.0, wide)
            } else {
                0.0
            };
            let mut left = (first + second) * spread(0.0, 1.0, done);
            for (n, long) in [first, second].into_iter().enumerate() {
                let to = left.min(long);
                let y = place.y + one * (n as f32 + 0.5) + 1.0;
                strike(ui, place.x, to, y);
                left -= to;
            }
        }
    }

    /// Строка, в которую дописывают, и ссылка справа.
    pub(super) fn foot(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let now = ui.now();
        if self.gone.as_ref().is_some_and(|gone| gone.until <= now) {
            self.gone = None;
        }
        if let Some(gone) = &self.gone {
            ui.wake_in(gone.until - now);
        }
        let said = self.link().unwrap_or_default();
        let mut room = place.w - TEXT;
        if said.is_empty() {
            self.low = false;
        } else {
            let [wide, _] = ui.measure(said, Style::new(15.0), 300.0);
            self.low = room - wide < 150.0;
            let at = if self.low {
                [place.x + TEXT, place.y + FOOT + 2.0]
            } else {
                room -= wide + 24.0;
                [place.right() - wide, place.y + 14.0]
            };
            if ui.link(id("list link", self.n, 0), at, said, 15.0).0 {
                if self.gone.is_some() {
                    self.give_back();
                } else {
                    self.remove(now, |row| row.done);
                }
                desk.touched = true;
            }
        }
        let plus = Rect::around([place.x + 11.0, place.y + FOOT / 2.0], 36.0);
        let soft = ui.look.soft;
        let pressed = ui.icon_button(
            id("list plus", self.n, 0),
            plus,
            Icon::Add,
            15.0,
            soft,
            "Дописать",
        );
        let field = Rect::new(place.x + TEXT, place.y + 5.0, room, FOOT - 10.0);
        let ask = EditAsk {
            hint: if self.rows.is_empty() {
                "Напишите первое"
            } else {
                "Дописать"
            },
            size: 16.0,
            many: false,
        };
        let me = id("list add", self.n, 0);
        let done = ui.edit(me, field, &mut self.add, &ask);
        if pressed {
            ui.choose(Some(me));
        }
        desk.touched |= done.changed;
        if done.changed || std::mem::take(&mut self.follows) {
            desk.seek = Some(place);
        }
        if (done.entered || pressed) && self.put(ui) {
            desk.touched = true;
            desk.grown = true;
            // Поле опустится под новую строку только в следующем кадре.
            self.follows = true;
            ui.stay_awake();
        }
    }
}

/// Кольцо из точек; отмечено, и внутри из них же собирается галочка.
fn ring(ui: &mut Ui<'_>, [x, y]: [f32; 2], done: f32, warm: f32, seen: f32) {
    const BEADS: usize = 12;
    const R: f32 = 9.4;
    const CHECK: [[f32; 2]; 6] = [
        [-4.6, 0.1],
        [-2.3, 2.4],
        [0.0, 4.4],
        [1.7, 1.6],
        [3.4, -1.2],
        [5.1, -4.0],
    ];
    let (ink, pale) = (ui.look.ink, ui.look.pale);
    for i in 0..BEADS {
        let a = i as f32 / BEADS as f32 * TAU;
        let swell = 1.0 + 0.3 * warm * (1.0 - done);
        let at = [x + a.sin() * R, y - a.cos() * R];
        ui.dot(at, 1.55 * swell * seen, ink.mix(pale, done));
    }
    for (i, [dx, dy]) in CHECK.into_iter().enumerate() {
        let k = spread(i as f32 * 0.11, i as f32 * 0.11 + 0.42, done);
        ui.dot([x + dx, y + dy - 0.4], 1.6 * k * seen, ink);
    }
}

/// Точки поверх слов; последняя ещё растёт.
fn strike(ui: &mut Ui<'_>, x: f32, long: f32, y: f32) {
    const STEP: f32 = 4.6;
    let soft = ui.look.soft;
    let count = (long / STEP).floor() as usize;
    for i in 0..count {
        let last = spread(0.0, 4.0 * STEP, long - i as f32 * STEP);
        ui.dot([x + (i as f32 + 0.5) * STEP, y], mix(0.4, 1.25, last), soft);
    }
}
