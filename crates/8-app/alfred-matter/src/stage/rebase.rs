//! Сцена переходит на другой экран, а всё видимое остаётся где было: меняется только начало отсчёта
//! и масштаб.

use super::Stage;
use crate::form::{Form, Rect, View};

/// Как места одного экрана считать на другом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    /// На сколько сдвинуть.
    pub by: [f32; 2],
    /// Во сколько раз перед этим увеличить.
    pub grow: f32,
}

impl Shift {
    /// Ничего не менять.
    pub(super) const NONE: Self = Self {
        by: [0.0; 2],
        grow: 1.0,
    };

    pub(super) fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [x * self.grow + self.by[0], y * self.grow + self.by[1]]
    }

    pub(super) fn rect(self, Rect { x, y, w, h }: Rect) -> Rect {
        let [x, y] = self.point([x, y]);
        let [w, h] = [w, h].map(|side| side * self.grow);
        Rect { x, y, w, h }
    }

    fn view(self, view: View) -> View {
        View {
            foot: self.point(view.foot),
            grow: view.grow * self.grow,
            ..view
        }
    }

    /// Место потока: четвёртое число не место, его правит вызвавший.
    fn bend(self, [x, y, z, last]: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.point([x, y]);
        [x, y, z * self.grow, last]
    }

    /// Сначала `self`, потом `then`.
    fn and(self, then: Self) -> Self {
        Self {
            by: then.point(self.by),
            grow: self.grow * then.grow,
        }
    }

    fn form(self, form: &mut Form) {
        match form {
            Form::Away { at } => *at = self.point(*at),
            Form::Figure {
                foot,
                grow,
                taken,
                page,
                guest,
                ..
            } => {
                *foot = self.point(*foot);
                *grow *= self.grow;
                *taken = self.rect(*taken);
                *page = page.map(|page| self.rect(page));
                if let Some(guest) = guest {
                    guest.view = self.view(guest.view);
                    guest.big = guest.big.map(|at| self.point(at));
                }
            }
            Form::Wave { room } => *room = self.rect(*room),
            Form::Rope { window, .. } | Form::Page { window } => *window = self.rect(*window),
        }
    }
}

impl Stage {
    /// Тот же показ на экране `screen` (в единицах Windows) с масштабом `scale`. `shift`: как
    /// прежние места считать на нём.
    pub fn rebase(&mut self, screen: [f32; 2], scale: f32, shift: Shift) {
        self.screen = screen;
        self.scale = scale;
        shift.form(&mut self.now.form);
        if let Some(before) = &mut self.before {
            shift.form(&mut before.form);
        }
        for sheet in self.sheets.iter_mut().flatten() {
            sheet.window = shift.rect(sheet.window);
            sheet.dots *= shift.grow;
            if let Some((from, to, _)) = &mut sheet.grows {
                *from = shift.rect(*from);
                *to = shift.rect(*to);
            }
        }
        self.view = self.view.map(|view| shift.view(view));
        self.big = shift.point(self.big);
        // Указатель на новом экране ещё не видели.
        self.hand.at = None;
        self.trail.rebase(shift);
        let [x, y, power, radius] = self.splash;
        let [x, y] = shift.point([x, y]);
        self.splash = [x, y, power * shift.grow, radius * shift.grow];
        for bend in &mut self.frame.bend {
            *bend = shift.bend(*bend);
            bend[3] *= shift.grow;
        }
        for hub in &mut self.frame.hub {
            *hub = shift.bend(*hub);
        }
        // Сами точки помнит видеокарта: она сдвинет их на следующем кадре.
        self.shift = self.shift.and(shift);
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::{Mask, page, rope};
    use crate::flow::Manner;
    use crate::form::seen_at;

    /// Где на экране видно каждую сотую точку.
    fn seen(stage: &Stage) -> Vec<[f32; 2]> {
        let setting = &stage.settings()[1];
        let dots = stage.dots().iter().step_by(100);
        dots.map(|dot| seen_at(dot, setting)).collect()
    }

    #[test]
    fn nothing_moves_when_the_screen_becomes_wider() {
        // Главный экран справа от второго, и масштаб у него полуторный.
        let shift = Shift {
            by: [2560.0, 40.0],
            grow: 1.5,
        };
        let window = Rect {
            x: 300.0,
            y: 200.0,
            w: 380.0,
            h: 240.0,
        };
        let sheet = page(2000, [380.0, 240.0], 20.0, &Mask::default());
        let hug = Form::Rope { window, grip: 0.4 };
        for (dots, form) in [(rope(2000, window), hug), (sheet, Form::Page { window })] {
            let mut stage = Stage::new(2000, [1600.0, 900.0], 1.5);
            let task = stage.plan(dots, form, Manner::HUG);
            stage.begin(task.run());
            for _ in 0..30 {
                stage.advance(1.0 / 60.0);
            }
            let (was, bend) = (seen(&stage), stage.frame().bend[1]);
            stage.rebase([4160.0, 1440.0], 1.0, shift);
            stage.rebase([4160.0, 1440.0], 1.0, Shift::NONE);
            for (was, is) in was.iter().zip(seen(&stage)) {
                let there = shift.point(*was);
                let gap = (there[0] - is[0]).hypot(there[1] - is[1]);
                assert!(gap < 0.5, "{there:?} {is:?}");
            }
            let there = shift.point([bend[0], bend[1]]);
            assert_eq!(stage.frame().bend[1][..2], there);
            // Видеокарте о переходе говорит ровно один кадр.
            stage.advance(1.0 / 60.0);
            assert_eq!(stage.frame().moved, [2560.0, 40.0, 1.5, 0.0]);
            stage.advance(1.0 / 60.0);
            assert_eq!(stage.frame().moved, [0.0, 0.0, 1.0, 0.0]);
        }
    }
}
