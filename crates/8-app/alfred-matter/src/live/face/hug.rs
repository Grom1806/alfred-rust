//! Перенос окна на экране: точки обнимают настоящее окно и едут за ним.
//!
//! Возят его руки Альфреда, но трогают только по слову точек: «держим» или «везите без нас». Слово на
//! каждую просьбу одно, см. [`Promise`]. Опоздавший обхват хуже, чем никакого: окно, которое уехало
//! раньше точек, они не догоняют.
//!
//! Здесь на каждом кадре спрашивают, где окно, и обхват встаёт туда же: если программа упрётся или
//! встанет по-своему, видно будет правду.

use super::super::carry::{Carried, GRAB, Grasp, Promise, TAKES};
use super::super::line::Wish;
use super::Face;
use crate::cloud::rope;
use crate::form::Form;
use crate::layer::ShowError;
use crate::sys::window_at;

/// Где окно ждёт точек. `None`: его закрыли или оно уехало без них.
fn waits_at(window: &Carried) -> Option<[i32; 4]> {
    window_at(window.id).filter(|seen| !window.has_left(*seen))
}

impl Face<'_> {
    /// Хлынуть к окну, которое сейчас повезут.
    pub(super) fn embrace(&mut self, window: Carried) -> Result<(), ShowError> {
        let Some(seen) = waits_at(&window) else {
            self.let_go();
            return Ok(());
        };
        if !self.cover(seen, window.to)? {
            self.let_go();
            return Ok(());
        }
        let window = self.layer.screen.rect(seen.map(|edge| edge as f32));
        let form = Form::Rope {
            window,
            grip: TAKES,
        };
        let (total, stood) = (self.layer.dots(), self.layer.stage.stood());
        self.flow(None, move || stood.flows(&rope(total, window), form, GRAB));
        Ok(())
    }

    /// Точки тронулись к окну.
    pub(super) fn grasp(&mut self) {
        if let Wish::Carry(window) = self.wanted {
            let seen = waits_at(&window).unwrap_or(window.from);
            let (now, left) = (self.layer.now, self.landed - self.layer.now);
            let gathers = self.layer.stage.time() + left as f32;
            self.hug = Some(Grasp::new(window, seen, gathers, now));
        }
    }

    /// Поставить обхват туда, где окно в этом кадре, и сказать рукам, когда он сомкнулся.
    pub(super) fn keep_hold(&mut self, dt: f32) {
        let layer = &mut self.layer;
        let Form::Rope { .. } = layer.stage.form() else {
            return;
        };
        let Some(grasp) = &mut self.hug else {
            return;
        };
        let seen = window_at(grasp.window().id);
        let clocks = (layer.now, layer.stage.time());
        let hold = grasp.step(seen, clocks, dt, layer.ahead());
        let place = layer.screen.rect(hold.edges);
        layer.stage.follow(place, hold.grip, dt);
        if hold.lands {
            let [middle, _] = place.middle();
            layer
                .stage
                .splash([middle, place.y + place.h], 300.0, 240.0);
        }
        if let Wish::Carry(_) = self.shown {
            self.leaves = grasp.leaves();
        }
        // Пока рассчитывают новый обхват, прежний ещё на экране и за него не отвечает.
        let is_own = |promise: &mut Promise| promise.is_about(grasp.window());
        if grasp.holds()
            && let Some(promise) = self.promise.take_if(is_own)
        {
            promise.keep();
        }
    }

    /// Не ждут ли руки зря: точки к их окну уже не придут. Слова и дела обхват не отменяют, а голос
    /// хозяина и его «убери» отменяют, пока он не сомкнулся.
    pub(super) fn keep_word(&mut self) {
        let Some(promise) = &self.promise else {
            return;
        };
        let is_stopped = self.wanted == Wish::Listen || self.hurries || self.inbox.is_closed();
        let flies = self
            .hugged()
            .is_some_and(|hug| promise.is_about(hug.window()) && !hug.is_over(self.layer.now));
        if !self.is_reaching() && (is_stopped || !flies) {
            self.let_go();
        }
    }

    /// Точек у окна не будет. Руки слышат об этом сразу, просьба больше ни к чему, а точки, если уже
    /// летят к нему, поворачивают прочь.
    pub(super) fn let_go(&mut self) {
        let is_there = self.hugged().is_some();
        // «Везите без нас» говорит само обещание, когда его роняют.
        if let Some(promise) = self.promise.take()
            && let Some(hug) = &mut self.hug
            && is_there
            && promise.is_about(hug.window())
        {
            hug.let_go();
            self.hurries = true;
        }
        if let Wish::Carry(_) = self.wanted {
            self.want(Wish::Rest);
        }
        if self.layer.stage.is_empty() {
            // Дороги не будет, и держать под неё слой на два экрана незачем.
            self.lands = None;
        }
    }

    /// Окно, у которого сейчас точки.
    fn hugged(&self) -> Option<&Grasp> {
        let is_there = matches!(self.layer.stage.form(), Form::Rope { .. });
        self.hug.as_ref().filter(|_| is_there)
    }

    /// Обхват рассчитывают: это сотая доля секунды.
    pub(super) fn is_reaching(&self) -> bool {
        let is_wanted = matches!(self.wanted, Wish::Carry(_)) && !self.layer.is_hushed();
        is_wanted && self.shown != self.wanted
    }

    /// Окно ещё едет. Пока оно не встало, точки его не бросают, разве что заговорит хозяин или
    /// руки возьмутся за другое окно.
    pub(super) fn is_carrying(&self) -> bool {
        let is_urgent = matches!(self.wanted, Wish::Listen | Wish::Carry(_));
        let hug = self.hugged().filter(|_| !is_urgent);
        hug.is_some_and(|hug| !hug.is_over(self.layer.now))
    }
}
