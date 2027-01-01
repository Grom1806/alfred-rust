//! Новое окно, которое программа открыла позади.
//!
//! «Да» закрывает вопрос программы, и вперёд выходит то, что стояло за ним: чужая программа. Своё
//! окно прежняя покажет чуть позже, но вперёд Windows его не пустит: кнопку нажал Альфред, и
//! последний ввод был не у неё. Такое окно выводим сами, и дело идёт дальше в нём.

use std::time::Duration;

use alfred_desktop::{Desktop, OwnerHand};
use alfred_domain::{LaunchRef, WindowCmd, WindowRef};

use super::{Moved, Target, clicks};
use crate::hands::same_program;
use crate::{Clock, Executor, IntentLog};

/// Столько ждём нового окна, прежде чем смотреть на чужое.
const BACK_WAIT: Duration = Duration::from_secs(2);

/// Программа, чьё окно закрылось после шага, когда нового ещё не видели.
#[derive(Debug, Clone)]
pub(super) struct Left {
    window: WindowRef,
    /// Её окна до шага: среди них документы хозяина.
    known: Vec<WindowRef>,
    /// Рука хозяина перед шагом.
    hand: Option<OwnerHand>,
    until: Duration,
    /// Мозг ещё не знает, что вместо нового окна впереди чужое.
    unseen: bool,
}

impl Left {
    /// Впереди чужое, а мозг об этом ещё не знает.
    pub(super) const fn unseen(&self) -> bool {
        self.unseen
    }

    /// Новое ли это окно той же программы.
    fn opened<D: Desktop>(&self, desktop: &D, window: WindowRef) -> bool {
        !self.known.contains(&window) && same_program(desktop, self.window, window)
    }

    /// Впереди новое окно программы, и открыл его не хозяин.
    pub(super) fn returned<D: Desktop>(&self, desktop: &D, front: WindowRef) -> bool {
        self.opened(desktop, front) && self.quiet(desktop)
    }

    /// Хозяин с тех пор ничего не трогал: окно впереди выбрал не он.
    fn quiet<D: Desktop>(&self, desktop: &D) -> bool {
        let hand = desktop.owner_hand();
        clicks(hand) == clicks(self.hand) && hand.is_some_and(|h| !h.typing())
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Впереди `front`, чужая программа, а окно прошлого шага закрылось. Чужая показала ещё одно своё
    /// окно: своего всё ещё ждём.
    pub(super) fn left_behind(&self, t: &Target, front: WindowRef) -> Option<Left> {
        if let Some(left) = &t.left {
            return (!same_program(&self.desktop, left.window, front)).then(|| left.clone());
        }
        let other = |w: &WindowRef| !same_program(&self.desktop, *w, front);
        let window = t.window.filter(|w| t.moved == Moved::Step && other(w))?;
        let open = self.desktop.observe(window).is_ok_and(|s| s.visible);
        (!open).then(|| Left {
            window,
            known: t.known.clone(),
            hand: t.hand,
            until: self.clock.now().saturating_add(BACK_WAIT),
            unseen: true,
        })
    }

    /// Вывести вперёд новое окно программы прошлого шага. Ложь: она работает, а окна ещё нет.
    pub(crate) fn raise_left(&self) -> bool {
        let Some(left) = self.aim.lock().now.left.clone() else {
            return true;
        };
        let launch = LaunchRef {
            pid: left.window.pid,
        };
        let windows = self.desktop.windows_of(launch).unwrap_or_default();
        let fresh = windows.iter().find(|w| left.opened(&self.desktop, **w));
        // Программа закончила, у неё остались прежние окна или хозяин взялся сам: ждать нечего.
        let over = fresh.is_none() && !windows.is_empty()
            || self.desktop.launch_alive(launch) != Some(true)
            || !left.quiet(&self.desktop);
        if over {
            self.uncovered();
            self.aim.lock().now.left = None;
            return true;
        }
        fresh.is_some_and(|w| {
            let _ = self.desktop.set_state(*w, WindowCmd::Focus);
            self.settle() == Some(*w)
        })
    }

    /// Дать программе прошлого шага показать новое окно, если прежнее закрылось.
    pub(super) fn await_left(&self) {
        let going = {
            let s = self.aim.lock();
            s.on && !s.now.stopped
        };
        if !going {
            return;
        }
        self.settle();
        while !self.raise_left() {
            let until = self.aim.lock().now.left.as_ref().map(|l| l.until);
            if until.is_none_or(|until| self.clock.now() >= until) {
                self.uncovered();
                break;
            }
            self.clock.sleep(self.cfg.poll_every);
        }
    }

    /// Нового окна не дождались: впереди то, что стояло за прежним, хоть бы и переписка хозяина.
    /// Писать туда вслепую нельзя, сначала мозг смотрит на экран.
    pub(super) fn uncovered(&self) {
        let left = &mut self.aim.lock().now.left;
        if left.as_mut().is_some_and(|l| std::mem::take(&mut l.unseen)) {
            self.aim.document_turned();
        }
    }
}
