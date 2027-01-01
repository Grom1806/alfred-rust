//! Перемены: какие части прилетают вместе, как пишется лист и как картина проясняется.

use std::sync::Arc;

use super::super::cast::BRISK;
use super::{Desk, Doing, Headline, Play, Shown};
use crate::cloud::{Mask, PAPER, flag};
use crate::flow::Manner;
use crate::form::BIG;
use crate::script::Step;
use crate::stage::{Growth, Pouring, Ready, Stage};

/// Дело нередко кончается раньше, чем собралась его сцена, поэтому она собирается за секунду с
/// небольшим: быстрее уже мелькает в углу глаза.
const SWIFT: Manner = Manner {
    spread: 0.42,
    flight: 0.62,
    ..BRISK
};

impl Play {
    /// Взять из очереди части, которые прилетят вместе: вещь приходит сразу со всем, из чего она
    /// состоит, а если вещей накопилось много, то и по нескольку.
    pub(super) fn grow<D: Desk>(&mut self, desk: &mut D) -> Result<(), D::Error> {
        /// С таким запасом точек новой части уже не слепить.
        const FEW: usize = 1400;
        /// Картина из стольких точек может поделиться.
        const SHARES: usize = 3000;
        let (standing, spare) = self.count(desk.stage());
        if self.shown == Shown::Own && spare < FEW && standing >= SHARES && !self.thinned {
            self.thinned = true;
            self.thin(standing, desk);
            return Ok(());
        }
        self.thinned = false;

        let of_picture = |step: &&Step| !matches!(step, Step::Say(_) | Step::Picture);
        let is_thing = |step: &Step| matches!(step, Step::Part(drawn) if drawn.of.is_none());
        let waiting = self.steps.iter().take_while(of_picture);
        let mut things = match waiting.filter(|step| is_thing(step)).count() {
            // Дело быстрее своей сцены: всё, что в ней есть, приходит сразу.
            _ if self.hall.is_aside() => usize::MAX,
            0..=2 => 1,
            3..=6 => 2,
            _ => 3,
        };
        let first = self.first();
        let (mut come, mut then) = (Vec::new(), Vec::new());
        let mut gone = std::mem::take(&mut self.leaving);
        let mut big = None;
        while let Some(step) = self.steps.pop_front() {
            match step {
                Step::Part(drawn) if drawn.of.is_some() || things > 0 => {
                    things -= usize::from(drawn.of.is_none());
                    if let Some(old) = drawn.instead {
                        gone.extend(self.take_away(old).map(|part| first + part));
                    }
                    self.picture.push(*drawn);
                    come.push(self.picture.len() - 1);
                }
                Step::Drop(part) if !come.contains(&part) => {
                    gone.extend(self.take_away(part).map(|part| first + part));
                }
                // Это над картиной уже написано.
                Step::Big(text) if self.big.as_ref().is_some_and(|big| *big.text == *text) => {}
                Step::Big(text) if big.is_none() => {
                    if self.big.take().is_some() {
                        gone.push(BIG.into());
                    }
                    big = Some(text);
                }
                Step::Label { .. }
                | Step::Go { .. }
                | Step::Open { .. }
                | Step::Light(_)
                | Step::Turn(_) => then.push(step),
                other => {
                    self.steps.push_front(other);
                    break;
                }
            }
        }
        let big = big.filter(|text| !text.is_empty());
        let big = big.map(|text| self.headline(&text, desk)).transpose()?;
        self.order(come, gone, big, then, desk);
        Ok(())
    }

    /// Крупная надпись над картиной: её буквы и середина низа.
    pub(super) fn headline<D: Desk>(
        &mut self,
        text: &str,
        desk: &mut D,
    ) -> Result<(Arc<Mask>, [f32; 2]), D::Error> {
        const HIGHEST: f32 = 96.0;
        let room = self.hall.picture(self.sheet_width(), 0.0);
        let mask = desk.big(text, [room.w * 0.9, HIGHEST * self.hall.zoom()])?;
        let high = mask.size[1] as f32 / mask.scale;
        let text = text.into();
        self.big = Some(Headline { text, high });
        Ok((mask, self.hall.big(room, high)))
    }

    /// Заказать перемену картины.
    pub(super) fn order<D: Desk>(
        &mut self,
        come: Vec<usize>,
        gone: Vec<usize>,
        big: Option<(Arc<Mask>, [f32; 2])>,
        then: Vec<Step>,
        desk: &mut D,
    ) {
        let (first, figure) = (self.first(), self.figure());
        let shown = come.iter().filter(|part| self.picture.stands(**part));
        let growth = Growth {
            from: first,
            figure,
            come: shown.map(|part| first + part).collect(),
            gone,
            big,
            step: self.step,
            view: self.view(),
        };
        let stood = desk.stage().stood();
        let stands = self.shown == Shown::Own;
        let form = self.form(growth.view);
        let manner = if self.hall.is_aside() { SWIFT } else { BRISK };
        desk.pour(Box::new(move |halt| {
            if stands {
                stood.grown(&growth, halt)
            } else {
                stood.first(&growth, form, manner, halt)
            }
        }));
        self.doing = Some(Doing::Growth { come, then });
    }

    /// Написать лист: новый или с дописанными строками.
    pub(super) fn lay<D: Desk>(&mut self, desk: &mut D) -> Result<(), D::Error> {
        let most = [self.hall.sheet_width(), self.hall.sheet_height()];
        let paper = desk.page(&self.page, most)?;
        self.aside |= !self.picture.is_empty() || self.host.is_some();
        let window = self.hall.sheet(paper.size, self.aside);
        let (stood, dots) = (desk.stage().stood(), paper.dots());
        let was = self.sheet.replace(paper.clone());
        let form = self.form(self.view());
        let pour: Pouring = match was {
            _ if self.shown != Shown::Own => {
                Box::new(move |_| Some(stood.opened(form, window, BRISK, dots)))
            }
            Some(was) if paper.mask.continues(&was.mask) => {
                Box::new(move |_| Some(stood.written(window, dots, |x, y| !was.mask.inked(x, y))))
            }
            _ => Box::new(move |_| Some(stood.handed(window, BRISK, dots))),
        };
        desk.pour(pour);
        self.doing = Some(Doing::Sheet);
        Ok(())
    }

    /// Точек не хватает: стоящая картина чуть редеет и отдаёт лишнее.
    pub(super) fn thin<D: Desk>(&mut self, standing: usize, desk: &mut D) {
        const KEEPS: f32 = 0.62;
        self.refine((standing as f32 * KEEPS) as usize, 1.25, desk);
    }

    /// Всё нарисовано: свободные точки идут в картину, и она становится чётче.
    pub(super) fn clear<D: Desk>(&mut self, desk: &mut D) {
        /// Мельче этого шага на экране разницы уже не видно.
        const FINEST: f32 = 0.72;
        const WORTH: f32 = 1.05;
        self.aim(desk);
        // Сцена дела короткая и стоит такой, какой собралась: рябь в углу глаза отвлекала бы хозяина,
        // а следующее дело ждало бы, пока она уляжется.
        if self.hall.is_aside() {
            return;
        }
        let (standing, spare) = self.count(desk.stage());
        if standing == 0 {
            return;
        }
        let closer = self.step * self.view().grow / FINEST;
        let all = (standing + spare) as f32;
        let all = all.min(standing as f32 * closer * closer);
        if all > standing as f32 * WORTH {
            let step = (standing as f32 / all).sqrt();
            self.refine(all as usize, step, desk);
        }
    }

    pub(super) fn refine<D: Desk>(&mut self, count: usize, step: f32, desk: &mut D) {
        let (figure, view) = (self.figure(), self.view());
        let stood = desk.stage().stood();
        desk.pour(Box::new(move |halt| {
            stood.refined(&figure, view, count, halt)
        }));
        self.doing = Some(Doing::Clear(step));
    }

    /// Рассчитанное началось.
    pub(super) fn begin<D: Desk>(&mut self, ready: Ready, desk: &mut D) {
        let lands = ready.lands_in();
        desk.begin(ready);
        self.landing = desk.now() + f64::from(lands);
        match self.doing.take() {
            Some(Doing::Growth { come, then }) => {
                self.shown = Shown::Own;
                let age = desk.stage().age() + lands;
                for part in come {
                    self.picture.born(part, age);
                }
                self.aside |= !self.picture.is_empty();
                self.put_sheet(desk);
                self.redraw(desk);
                let then = then.into_iter().map(|step| (self.landing, step));
                self.later.extend(then);
            }
            Some(Doing::Sheet) => self.shown = Shown::Own,
            Some(Doing::Clear(step)) => self.step *= step,
            Some(Doing::Wave) | None => {}
        }
        self.aim(desk);
    }

    /// Лист стоит там, где ему теперь место.
    pub(super) fn put_sheet<D: Desk>(&mut self, desk: &mut D) {
        if let Some(paper) = &self.sheet {
            let window = self.hall.sheet(paper.size, self.aside);
            if desk.stage().form().sheet() != Some(window) {
                desk.stage().slide(window);
            }
        }
    }

    /// Убрать вещь `part` со всеми её частями. Ответ: какие из них правда стояли.
    pub(super) fn take_away(&mut self, part: usize) -> impl Iterator<Item = usize> + use<> {
        let own = self.picture.family(part);
        let own: Vec<usize> = own.filter(|part| self.picture.stands(*part)).collect();
        self.picture.drop_part(part);
        self.notes.forget(|part| own.contains(&part));
        if self
            .lit
            .as_ref()
            .is_some_and(|lit| lit.first() == Some(&part))
        {
            self.lit = None;
        }
        own.into_iter()
    }

    /// Сколько точек стоит в картине и сколько свободно.
    pub(super) fn count(&self, stage: &Stage) -> (usize, usize) {
        let own = self.first()..self.first() + self.picture.len();
        stage.dots().iter().fold((0, 0), |(standing, spare), dot| {
            let is_spare = dot.flags & flag::MUTE != 0 || dot.part == PAPER;
            let stands = !is_spare && own.contains(&usize::from(dot.part));
            (
                standing + usize::from(stands),
                spare + usize::from(is_spare),
            )
        })
    }
}
