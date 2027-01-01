//! Кто закончил дело: одна строка журнала ([`TurnEvent::Ended`]).
//!
//! Правило кода называется своим местом: слов хозяина и чужого текста в строке нет.

use std::panic::Location;

use alfred_desktop::Desktop;
use alfred_domain::{EndedBy, TurnEvent};
use alfred_exec::{CancelToken, Clock, IntentLog};

use super::{Flow, PlanReply, Run};
use crate::{TurnEngine, reply};

/// Место, где план остановили, и чем это было.
pub(super) type Stopped = (EndedBy, &'static Location<'static>);

impl Run<'_> {
    /// Остановить план: сработало правило кода.
    #[track_caller]
    pub(super) fn stop(&mut self) -> Flow {
        self.stop_for(EndedBy::Rule)
    }

    /// Остановить план. Запоминается первое место: дальше та же остановка только передаётся.
    #[track_caller]
    pub(super) fn stop_for(&mut self, by: EndedBy) -> Flow {
        self.stopped.get_or_insert((by, Location::caller()));
        Flow::Stop
    }
}

impl PlanReply {
    /// Между кругами хозяин занял окно: дело кончил он. Возвращает, что ему об этом сказать.
    pub fn left_to_owner(&mut self) -> &'static str {
        self.events.push(TurnEvent::Ended {
            by: EndedBy::Owner,
            rule: None,
        });
        reply::OWNER_LEFT
    }
}

/// «step.rs:417».
fn name(at: &Location<'_>) -> Box<str> {
    let file = at.file().rsplit(['/', '\\']).next().unwrap_or_default();
    format!("{file}:{}", at.line()).into()
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Кто закончил дело на этом круге.
    pub(super) fn who_ended(&self, run: &Run<'_>, cancel: &CancelToken) -> TurnEvent {
        let last = run.rounds.as_ref().is_some_and(|r| r.is_last());
        let by = if cancel.is_cancelled() || self.exec.owner_took_over() {
            EndedBy::Owner
        } else if run.pending.is_some() {
            EndedBy::Question
        } else {
            match run.stopped {
                Some((EndedBy::Rule, _)) if last => EndedBy::Limit,
                Some((by, _)) => by,
                None if run.finished => EndedBy::Brain,
                None => EndedBy::Silence,
            }
        };
        TurnEvent::Ended {
            by,
            rule: run.stopped.map(|(_, at)| name(at)),
        }
    }
}
