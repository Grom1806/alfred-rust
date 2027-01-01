//! Где в показе что стоит и как это видно в этом кадре.

use std::sync::Arc;

use super::super::hall::Margins;
use super::super::notes::{Around, Note};
use super::{Desk, Play, Shown};
use crate::form::{Form, Rect, View};
use crate::math::V3;
use crate::scene::Figure;
use crate::script::Spot;
use crate::stage::Stage;

impl Play {
    /// За какое место части держится подпись, в её осях.
    pub(super) fn hold(&self, part: usize, spot: Spot) -> Option<V3> {
        let (low, high) = self.picture.corners(part)?;
        let middle = |axis: usize| f32::midpoint(low[axis], high[axis]);
        Some(match spot {
            Spot::Beside => [middle(0), middle(1), high[2] * 0.6],
            Spot::Over => [middle(0), high[1], 0.0],
            Spot::Under => [middle(0), low[1], 0.0],
            Spot::Title => [middle(0), middle(1), 0.0],
            Spot::At(at) => at,
        })
    }

    /// Приглушить всё, о чём сейчас речь не идёт.
    pub(super) fn light<D: Desk>(&self, desk: &mut D) {
        const HOST: f32 = 0.25;
        let (first, last) = (self.first(), self.first() + self.picture.len());
        let lit = self.lit.as_deref();
        desk.stage().dim(|part| match lit {
            Some(_) if part < first => HOST,
            Some(lit) if part < last && !lit.contains(&(part - first)) => 1.0,
            _ => 0.0,
        });
    }

    /// Номер первой части картины среди всех.
    pub(super) fn first(&self) -> usize {
        self.host.as_ref().map_or(0, |host| host.parts.len())
    }

    pub(super) fn figure(&self) -> Arc<Figure> {
        Arc::new(match &self.host {
            Some(host) => self.picture.beside(host),
            None => self.picture.figure(),
        })
    }

    pub(super) fn redraw<D: Desk>(&self, desk: &mut D) {
        desk.stage().redraw(self.figure());
    }

    /// Ширина листа, если он стоит сбоку от картины.
    pub(super) fn sheet_width(&self) -> Option<f32> {
        self.sheet.as_ref().map(|paper| paper.size[0])
    }

    /// Место картины.
    pub(super) fn room(&self) -> Rect {
        let low = self.big.as_ref().map_or(0.0, |big| big.high + 10.0);
        self.hall.picture(self.sheet_width(), low)
    }

    /// Как картина должна быть видна.
    pub(super) fn view(&self) -> View {
        let room = self.room();
        // Между делами сцена не сжимается: иначе она с каждым из них уменьшалась бы и росла снова.
        let end = self.fills || self.is_whole();
        let margins = Margins {
            side: if self.notes.has(Spot::Beside) {
                20.0
            } else {
                4.0
            },
            over: match () {
                () if self.notes.has(Spot::Title) => 44.0,
                () if self.notes.has(Spot::Over) => 20.0,
                () => 4.0,
            },
            under: if self.notes.has(Spot::Under) {
                24.0
            } else {
                0.0
            },
        };
        // Насколько ближнее крупнее, зависит от величины картины, но лишь чуть-чуть.
        let about = room.h / 300.0;
        let reach = self.picture.reach(self.yaw, about);
        View {
            yaw: self.yaw,
            ..self.hall.fit(room, reach, margins, end)
        }
    }

    pub(super) fn aim<D: Desk>(&self, desk: &mut D) {
        let big = self.big.as_ref().map_or(0.0, |big| big.high);
        let whole = self.hall.picture(self.sheet_width(), 0.0);
        desk.stage().look_at(self.view(), self.hall.big(whole, big));
    }

    /// Место показа, пока на нём ничего нет.
    pub(super) fn form(&self, view: View) -> Form {
        Form::show(self.hall.picture(None, 0.0), view)
    }

    /// Надписи этого кадра. `leaves`: показ уже сменило другое, и они только гаснут.
    pub fn notes(&mut self, stage: &Stage, now: f64, dt: f32, leaves: bool) -> Vec<Note> {
        if leaves {
            self.notes.leave();
        }
        let lit = self.lit.clone();
        let view = stage.form().guest().map(|guest| guest.view);
        let around = view
            .filter(|_| !leaves && self.shown == Shown::Own)
            .map(|view| {
                let reach = self.picture.reach(view.yaw, view.grow);
                let high = reach.map_or(292.0, |reach| reach.high[1]);
                Around {
                    setting: &stage.settings()[1],
                    from: self.first(),
                    room: self.room(),
                    middle: [view.foot[0], view.foot[1] - 140.0 * view.grow],
                    top: view.foot[1] - high * view.grow,
                    grow: view.grow,
                    zoom: self.hall.zoom(),
                    lit: lit.as_deref(),
                }
            });
        self.notes
            .turn(around.as_ref(), self.hall.speech(), now, dt)
    }

    /// Где середина субтитров и во сколько раз крупнее обычных здесь всё.
    pub fn speech_spot(&self) -> ([f32; 2], f32) {
        (self.hall.speech(), self.hall.zoom())
    }

    /// Уступить место субтитров раньше срока: голос уже стих.
    pub fn hush_speech(&mut self) {
        self.told.clear();
        self.notes.hush();
    }

    /// Двигаются ли ещё надписи: тогда нужны кадры, даже если точки стоят.
    pub fn moves(&self) -> bool {
        self.notes.moves()
    }

    /// Сжалось ли в точку всё, что на картине было: закрытое окно, например.
    pub fn is_bare(&self, now: f64) -> bool {
        let is_still = !self.is_working() && now >= self.still;
        let is_own = self.shown == Shown::Own && self.sheet.is_none();
        is_own && is_still && self.picture.reach(self.yaw, 1.0).is_none()
    }

    /// Не осталось ли от показа даже гаснущих надписей.
    pub fn is_gone(&self) -> bool {
        self.notes.is_empty()
    }
}
