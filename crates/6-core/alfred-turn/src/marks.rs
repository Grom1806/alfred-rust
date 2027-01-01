//! Отметки времени по стадиям хода: где уходят миллисекунды.

use std::time::Duration;

use alfred_domain::{Stage, TurnEvent, TurnId};

/// Отсчёт одного хода. `Copy`: не держит заимствований, не выделяет памяти.
#[derive(Clone, Copy)]
pub(crate) struct Marker {
    turn: TurnId,
    /// Время начала хода по часам движка.
    start: Duration,
    on: bool,
}

impl Marker {
    /// Начать отсчёт хода в момент `start`.
    pub(crate) const fn new(turn: TurnId, start: Duration, on: bool) -> Self {
        Self { turn, start, on }
    }

    /// Номер хода, к которому относятся отметки.
    pub(crate) const fn turn(self) -> TurnId {
        self.turn
    }

    /// Дописать отметку `stage` в момент `now`; при выключенных отметках ничего не делает.
    pub(crate) fn mark(self, now: Duration, stage: Stage, events: &mut Vec<TurnEvent>) {
        if !self.on {
            return;
        }
        let us = now.saturating_sub(self.start).as_micros();
        events.push(TurnEvent::Mark {
            turn: self.turn,
            stage,
            at_us: u64::try_from(us).unwrap_or(u64::MAX),
        });
    }

    /// Сколько места под события добавить на отметки.
    pub(crate) const fn extra(self, n: usize) -> usize {
        if self.on { n } else { 0 }
    }
}
