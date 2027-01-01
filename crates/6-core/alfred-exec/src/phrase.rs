//! Хозяин ещё говорит, а законченная часть его просьбы уже делается. Показать и прочитать можно сразу,
//! остальное ждёт, пока он договорит: «открой почту и найди …» может кончиться словами «нет, не надо».

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_domain::ActionKind;

use crate::{CancelToken, Clock, Executor, IntentLog};

/// Дольше просьбу не договаривают: конец фразы, видно, не расслышан.
const LONGEST: Duration = Duration::from_secs(20);

/// Фраза, которая ещё звучит. Конец отмечает слух, и все копии видят его сразу.
#[derive(Debug, Clone, Default)]
pub struct Phrase(Arc<AtomicBool>);

impl Phrase {
    /// Хозяин договорил, и начатое остаётся в силе.
    pub fn end(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Договорил ли он.
    pub fn ended(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Что начнут теперь, хозяин просил фразой, которую ещё не договорил; `None`: договорил.
    pub fn while_said(&self, phrase: Option<Phrase>) {
        *self.phrase.lock().unwrap_or_else(PoisonError::into_inner) = phrase;
    }

    /// Хозяин просит новое: первое дело ещё впереди.
    pub(crate) fn no_deed_yet(&self) {
        *self
            .first_deed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Началось дело `kind`. Прочитать и ответить это не дело.
    pub(crate) fn note_deed(&self, kind: &ActionKind) {
        if !kind.only_tells() {
            self.first_deed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_with(|| self.clock.now());
        }
    }

    /// Как давно началось первое дело этой просьбы. Для журнала: успело ли оно раньше конца фразы.
    pub fn first_deed_ago(&self) -> Option<Duration> {
        let first = *self
            .first_deed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Some(self.clock.now().saturating_sub(first?))
    }

    /// Дождаться конца фразы перед тем, что нельзя сделать раньше. `false`: её оборвали, и всё, что
    /// шло следом, отменено тоже.
    pub(crate) fn may_start(&self, kind: &ActionKind, cancel: &CancelToken) -> bool {
        let phrase = self
            .phrase
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(phrase) = phrase.filter(|_| !kind.only_shows()) else {
            return true;
        };
        let began = self.clock.now();
        while !phrase.ended() {
            if cancel.is_cancelled() || self.clock.now().saturating_sub(began) > LONGEST {
                cancel.cancel();
                return false;
            }
            self.clock.sleep(self.cfg.poll_every);
        }
        !cancel.is_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};
    use alfred_desktop::{FakeDesktop, LaunchScript};
    use alfred_domain::{
        ActionId, ActionOutcome, ActionRequest, AppId, Channel, FrontOp, Origin, TurnId,
    };

    /// Часы, за которыми хозяин договаривает.
    struct Speech {
        time: ManualClock,
        ends: Option<(Duration, Phrase)>,
    }

    impl Clock for Speech {
        fn now(&self) -> Duration {
            self.time.now()
        }

        fn sleep(&self, d: Duration) {
            self.time.sleep(d);
            if let Some((at, phrase)) = &self.ends
                && self.now() >= *at
            {
                phrase.end();
            }
        }
    }

    fn hands(ends: Option<Duration>) -> Executor<FakeDesktop, Speech, MemoryIntentLog> {
        let desktop = FakeDesktop::new();
        desktop.install(notepad(), LaunchScript::OpensWindowAfter { polls: 0 });
        let phrase = Phrase::default();
        let clock = Speech {
            time: ManualClock::new(),
            ends: ends.map(|at| (at, phrase.clone())),
        };
        let ex = Executor::new(
            desktop,
            clock,
            MemoryIntentLog::new(),
            ExecConfig::default(),
        );
        ex.while_said(Some(phrase));
        ex
    }

    fn notepad() -> AppId {
        AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное"))
    }

    fn asked(id: u64, kind: ActionKind) -> ActionRequest {
        ActionRequest {
            id: ActionId::new(id),
            turn: TurnId::new(1),
            kind,
            origin: Origin::Owner {
                channel: Channel::Voice,
            },
        }
    }

    #[test]
    fn a_window_opens_at_once_and_closes_only_after_the_phrase() {
        let ex = hands(Some(Duration::from_secs(3)));
        let cancel = CancelToken::new();
        let open = asked(1, ActionKind::OpenApp { app: notepad() });
        assert!(ex.execute(&open, &cancel).is_success());
        assert!(ex.clock().now() < Duration::from_secs(1));
        let close = asked(2, ActionKind::CloseApp { app: notepad() });
        let _ = ex.execute(&close, &cancel);
        assert!(ex.clock().now() >= Duration::from_secs(3));
        assert!(!cancel.is_cancelled());
    }

    #[test]
    fn what_changes_something_is_dropped_with_the_phrase() {
        for ends in [None, Some(Duration::from_secs(60))] {
            let ex = hands(ends);
            let cancel = CancelToken::new();
            let undo = asked(1, ActionKind::UndoLast);
            let end = ex.execute(&undo, &cancel);
            let dropped = ActionOutcome::Cancelled {
                before_start: true,
                observed: None,
            };
            assert_eq!(end, dropped);
            // Дальше по плану тоже ничего не делается.
            assert!(cancel.is_cancelled());
            assert_eq!(ex.log().pending().len(), 0);
        }
    }

    #[test]
    fn after_the_phrase_nothing_waits() {
        let ex = hands(None);
        ex.while_said(None);
        let close = ActionKind::FrontWindow { op: FrontOp::Close };
        assert!(ex.may_start(&close, &CancelToken::new()));
        assert_eq!(ex.clock().now(), Duration::ZERO);
    }
}
