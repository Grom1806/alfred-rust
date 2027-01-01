//! Тревога на экране: красная строка, красное окно и красная точка.
//!
//! Лицо здесь отвечает Альфреду, и на каждую просьбу ответ один. Строка и окно, которых хозяин не
//! увидел, отвечают «спрятано»: молча сделанного без предупреждения не бывает.

use std::sync::Arc;

use super::super::Reply;
use super::super::alarm::{Answer, Gate, Key, Said, Spark, Strip, corner};
use super::super::line::{Alarm, Wish};
use super::super::notes::{Look, Note};
use super::Face;
use crate::form::Rect;
use crate::layer::ShowError;

/// Что из этого сейчас есть.
#[derive(Default)]
pub(super) struct Alarms {
    /// Строка и её размер.
    strip: Option<(Strip, [f32; 2])>,
    /// Красное окно: пока оно не получило ответ, остальные просьбы ждут.
    gate: Option<Gate>,
    spark: Spark,
}

impl Alarms {
    pub(super) fn asks(&self) -> bool {
        self.gate.is_some()
    }
}

impl Face<'_> {
    /// Прочесть всё, что прислано о тревоге.
    pub(super) fn heed(&mut self) -> Result<(), ShowError> {
        while let Some(alarm) = self.inbox.alarm() {
            match alarm {
                Alarm::Warn(warning) if warning.text.is_empty() => {
                    let strip = self.alarms.strip.as_mut();
                    if let Some((strip, _)) = strip.filter(|(strip, _)| strip.id() == warning.id) {
                        strip.leave(self.layer.now);
                    }
                }
                Alarm::Warn(warning) => {
                    self.drop_strip();
                    self.come_forward()?;
                    let zoom = self.room().zoom();
                    let size = self.layer.measure(&warning.text, Look::Alarm, zoom)?;
                    self.alarms.strip = Some((Strip::new(warning), size));
                }
                Alarm::Red(red) if red.is_empty() => {
                    if self.alarms.gate.as_ref().map(Gate::id) == Some(red.id) {
                        self.shut(Said::Hidden);
                    }
                }
                Alarm::Red(red) => {
                    self.shut(Said::Hidden);
                    self.come_forward()?;
                    self.alarms.gate = Some(Gate::new(red.id));
                    self.want(Wish::Red(Arc::new(red)));
                }
            }
        }
        Ok(())
    }

    /// Встать туда, где хозяин сейчас работает, поверх остальных окон.
    fn come_forward(&mut self) -> Result<(), ShowError> {
        if self.layer.stage.is_empty() {
            self.settle_in()?;
        }
        // Занят ли он игрой, нужно знать сейчас, а не через секунду.
        self.layer.ask_soon();
        self.layer.raise();
        Ok(())
    }

    /// Нажали на `at`. `false`: красного окна нет, и нажатие значит то же, что всегда.
    pub(super) fn press_red(&mut self, key: Option<usize>, real: bool) -> bool {
        let now = self.layer.now;
        let gate = self.alarms.gate.as_mut();
        gate.map(|gate| gate.press(key.and_then(Key::numbered), real, now))
            .is_some()
    }

    /// Отпустили кнопку мыши.
    pub(super) fn release_red(&mut self, at: [i32; 2], real: bool) {
        let key = self.layer.key_at(self.layer.screen.inside(at));
        let gate = self.alarms.gate.as_mut();
        if let Some(said) = gate.and_then(|gate| gate.release(key.and_then(Key::numbered), real)) {
            self.shut(said);
        }
    }

    /// Ответить о красном окне и убрать его.
    pub(super) fn shut(&mut self, said: Said) {
        if let Some(gate) = self.alarms.gate.take() {
            self.answer(gate.id(), said);
            if matches!(self.wanted, Wish::Red(_)) {
                self.want(Wish::Rest);
            }
        }
    }

    fn drop_strip(&mut self) {
        let strip = self.alarms.strip.take();
        if let Some((strip, _)) = strip.filter(|(strip, _)| strip.is_awaited()) {
            self.answer(strip.id(), Said::Hidden);
        }
    }

    fn answer(&self, id: u32, said: Said) {
        (self.tell)(Reply::Alarm(Answer { id, said }));
    }

    /// Показать их хозяину сейчас нельзя.
    pub(super) fn hide_alarms(&mut self) {
        self.drop_strip();
        self.shut(Said::Hidden);
    }

    /// Можно ли уже прочесть красное окно и открылась ли в нём кнопка согласия.
    pub(super) fn guard_red(&mut self) {
        let is_whole = matches!(self.shown, Wish::Red(_))
            && self.is_shown()
            && self.layer.stage.page_is_whole();
        if let Some(gate) = &mut self.alarms.gate {
            gate.stands(is_whole, self.layer.now);
            self.layer.open_key(gate.opened(self.layer.now));
        }
    }

    /// Место красной точки, если полный доступ включён и лицо на экране.
    fn spark_at(&self) -> Option<[f32; 2]> {
        let is_on = self.inbox.is_open() && !matches!(self.shown, Wish::Red(_));
        is_on.then(|| corner(self.layer.stage.form())).flatten()
    }

    /// Нужны ли тревоге кадры.
    pub(super) fn is_alarmed(&self) -> bool {
        let Alarms { strip, gate, spark } = &self.alarms;
        strip.is_some()
            || gate
                .as_ref()
                .is_some_and(|gate| gate.is_opening(self.layer.now))
            || spark.moves(self.spark_at())
    }

    /// Надписи тревоги в этом кадре.
    pub(super) fn alarm_notes(&mut self, dt: f32) -> Vec<Note> {
        const SPARK: f32 = 11.0;
        let (now, room, to) = (self.layer.now, self.room(), self.spark_at());
        let mut notes = Vec::new();
        if let Some(([x, y], shown)) = self.alarms.spark.step(to, dt) {
            let side = SPARK * room.zoom();
            notes.push(Note {
                text: Box::default(),
                look: Look::Spark,
                place: Rect {
                    x: x - side / 2.0,
                    y: y - side / 2.0,
                    w: side,
                    h: side,
                },
                tie: None,
                shown,
                read: 1.0,
                grown: 0.0,
            });
        }
        if let Some((strip, size)) = &mut self.alarms.strip {
            if let Some(grown) = strip.grown(now) {
                notes.push(Note {
                    text: strip.text().into(),
                    look: Look::Alarm,
                    place: Strip::place(room.free, *size),
                    tie: None,
                    shown: 1.0,
                    read: strip.left(now),
                    grown,
                });
            } else {
                self.drop_strip();
            }
        }
        notes
    }

    /// Кадр показан: сказать Альфреду, что строку уже можно прочесть.
    pub(super) fn answer_shown(&mut self) {
        let now = self.layer.now;
        if let Some((strip, _)) = &mut self.alarms.strip
            && strip.shown(now)
        {
            let id = strip.id();
            self.answer(id, Said::Shown);
        }
    }
}
