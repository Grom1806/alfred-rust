//! Расчёт перетекания. Он идёт в другом потоке, пока сцена рисует прежнее.

use std::sync::Arc;

use crate::cloud::{Dot, Halt, PAPER, stash};
use crate::flow::{Manner, Pour, Side, loose, pour, pour_sheet, write};
use crate::form::{Form, Rect, Setting};
use crate::rig::{Age, Senses};

/// Лист при картине обходится стольким: остальные точки нужны ей самой.
pub(super) const FOR_SHEET: usize = 14_000;

/// Что меняет перетекание.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// Всё: прежнее уходит, новое приходит.
    All,
    /// Только лист рядом с фигурой: он вышел к ней, сменился или ушёл, а она стоит.
    Sheet,
    /// Только слова: лист прежний и дорастает под них.
    Words,
    /// Только часть картины: её части приходят и уходят, остальные стоят, и лист стоит.
    Growth,
}

/// Задание на перетекание. Его можно посчитать в другом потоке.
pub struct Task {
    pub(super) from: Stood,
    pub(super) to: (Vec<Dot>, Form),
    pub(super) manner: Manner,
}

/// Заказ на перетекание, который считается в стороне от кадров. `None`: его бросили.
pub type Pouring = Box<dyn FnOnce(&Halt) -> Option<Ready> + Send>;

/// Посчитанное перетекание.
pub struct Ready {
    pub(super) pour: Pour,
    pub(super) form: Form,
    pub(super) change: Change,
}

impl Ready {
    /// Остаётся ли лист таким, каким стоит: тогда и буквы на нём прежние.
    pub fn keeps_sheet(&self) -> bool {
        self.change == Change::Growth
    }

    /// Через сколько секунд после начала всё уже на своих местах.
    pub fn lands_in(&self) -> f32 {
        let Manner { spread, flight, .. } = self.pour.manner;
        spread + flight * 0.9
    }
}

/// То, что стоит на экране сейчас: из него и считается перетекание.
pub struct Stood {
    pub(super) dots: Arc<Vec<Dot>>,
    pub(super) form: Form,
    pub(super) setting: Box<Setting>,
    pub(super) seed: u64,
}

impl Task {
    /// То же самое, но фигура приходит сразу с листом на месте `window`. `page` собирает его из
    /// стольких точек, как её спросят.
    #[must_use]
    pub fn with_sheet(self, window: Rect, page: impl FnOnce(usize) -> Vec<Dot>) -> Self {
        let (mut dots, form) = self.to;
        let slots = loose(&dots);
        for (slot, dot) in slots.iter().zip(page(slots.len())) {
            dots[*slot as usize] = dot;
        }
        Self {
            to: (dots, form.with_sheet(Some(window))),
            ..self
        }
    }

    /// Посчитать.
    pub fn run(self) -> Ready {
        let (dots, form) = self.to;
        self.from.flows(&dots, form, self.manner)
    }
}

impl Stood {
    /// Перетечь в `form`, собранную из точек `dots`.
    pub fn flows(&self, dots: &[Dot], form: Form, manner: Manner) -> Ready {
        let pour = self.to(dots, &form, |from, to, seed| pour(from, to, manner, seed));
        Ready {
            pour,
            form,
            change: Change::All,
        }
    }

    fn to(&self, dots: &[Dot], form: &Form, flow: impl FnOnce(&Side, &Side, u64) -> Pour) -> Pour {
        let mut setting = Setting::default();
        form.settle(Age::default(), Senses::default(), &mut setting);
        let from = Side {
            dots: &self.dots,
            form: &self.form,
            setting: &self.setting,
        };
        let to = Side {
            dots,
            form,
            setting: &setting,
        };
        flow(&from, &to, self.seed)
    }

    /// Точки для листа: прежний лист и лишние. Рядом с растущей картиной он берёт не все: иначе ей
    /// было бы не из чего расти.
    fn for_sheet(&self) -> Vec<u32> {
        let mut slots = loose(&self.dots);
        if self.form.guest().is_none() {
            return slots;
        }
        let on_sheet = |slot: &u32| self.dots[*slot as usize].part == PAPER;
        let (mut own, spare): (Vec<u32>, Vec<u32>) = slots.drain(..).partition(on_sheet);
        let most = FOR_SHEET.min(own.len() + spare.len() / 2);
        let more = most.saturating_sub(own.len());
        own.extend(spare.into_iter().take(more));
        own
    }

    /// Дописать стоящий лист: он дорастает до `window`, новые слова набираются из его же точек.
    /// `page` собирает лист со всеми словами из стольких точек, как её спросят; `is_new`: новая ли
    /// здесь буква.
    pub fn written(
        self,
        window: Rect,
        page: impl FnOnce(usize) -> Vec<Dot>,
        is_new: impl Fn(f32, f32) -> bool,
    ) -> Ready {
        let slots = self.for_sheet();
        let to = page(slots.len());
        Ready {
            pour: write(&self.dots, &slots, &to, [window.w, window.h], is_new),
            form: self.form.with_sheet(Some(window)),
            change: Change::Words,
        }
    }

    /// Рядом с фигурой, которая стоит, выложить лист на место `window` или сменить прежний.
    pub fn handed(
        self,
        window: Rect,
        manner: Manner,
        page: impl FnOnce(usize) -> Vec<Dot>,
    ) -> Ready {
        let slots = self.for_sheet();
        let dots = page(slots.len());
        self.sheet(&dots, &slots, Some(window), manner)
    }

    /// Убрать лист туда, откуда он вышел.
    pub fn folded(self, manner: Manner) -> Ready {
        let words = match &self.form {
            Form::Figure { figure, .. } => figure.words,
            _ => None,
        };
        let slots = self.for_sheet();
        let dots = stash(&self.dots, words, slots.len(), self.seed);
        self.sheet(&dots, &slots, None, manner)
    }

    fn sheet(self, dots: &[Dot], slots: &[u32], window: Option<Rect>, manner: Manner) -> Ready {
        let form = self.form.clone().with_sheet(window);
        let pour = self.to(dots, &form, |from, to, seed| {
            pour_sheet(from, to, slots, manner, seed)
        });
        Ready {
            pour,
            form,
            change: Change::Sheet,
        }
    }
}
