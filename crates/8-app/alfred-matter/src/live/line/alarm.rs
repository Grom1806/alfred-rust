//! Красная строка, красное окно и красная точка среди остальных строк.

use std::collections::VecDeque;

use super::super::alarm::{Red, Warning};
use super::{Inbox, Line, Seen};

/// Просьба, которая ждёт ответа лица. Они не стирают друг друга и идут мимо обычных просьб.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alarm {
    /// Зажечь строку или, если слов нет, убрать её.
    Warn(Warning),
    /// Открыть окно или, если слов нет, убрать его.
    Red(Red),
}

/// Тревоги, которых лицо ещё не видело, и включён ли полный доступ.
#[derive(Default)]
pub(super) struct Alarms {
    waiting: VecDeque<Alarm>,
    open: bool,
}

impl Seen {
    /// Прочесть строку о тревоге. Ответ: есть ли в ней новое. `None`: она о другом.
    pub(super) fn alarm(&mut self, line: &mut Line) -> Option<bool> {
        if let Some(open) = line.open {
            return Some(std::mem::replace(&mut self.alarms.open, open) != open);
        }
        let warn = line.warn.take().map(Alarm::Warn);
        let alarm = warn.or_else(|| line.red.take().map(Alarm::Red))?;
        self.alarms.waiting.push_back(alarm);
        Some(true)
    }
}

impl Inbox {
    /// Забрать следующую тревогу.
    pub fn alarm(&self) -> Option<Alarm> {
        self.seen().alarms.waiting.pop_front()
    }

    /// Включён ли полный доступ.
    pub fn is_open(&self) -> bool {
        self.seen().alarms.open
    }
}
