//! Журнал намерений: сначала записать, потом делать.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_domain::{ActionId, ActionOutcome, ActionRequest, FailReason, IntentLog};

/// Итог действия, которое не начато, потому что журнал его не записал.
pub(crate) fn not_logged(e: &io::Error) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: format!(
            "журнал не записался ({}), поэтому действие не выполнено",
            e.kind()
        ),
    })
}

#[derive(Debug)]
struct Entry {
    req: ActionRequest,
    outcome: Option<ActionOutcome>,
}

/// Столько намерений помнит журнал в памяти: он живёт весь день, а в намерении весь текст файла.
const KEPT: usize = 64;

/// Журнал в памяти: для тестов, текстового режима и шагов долгих дел. Старые законченные намерения
/// уходят первыми, незаконченные остаются все. Отравленный мьютекс не роняет процесс. Копия это тот
/// же журнал.
#[derive(Debug, Default, Clone)]
pub struct MemoryIntentLog {
    entries: Arc<Mutex<Vec<Entry>>>,
}

impl MemoryIntentLog {
    /// Пустой журнал.
    pub fn new() -> Self {
        Self::default()
    }

    /// Сколько намерений помнится.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Пуст ли журнал.
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Намерения по порядку и итоги тех, что кончились.
    pub fn all(&self) -> Vec<(ActionRequest, Option<ActionOutcome>)> {
        let entries = self.lock();
        entries
            .iter()
            .map(|e| (e.req.clone(), e.outcome.clone()))
            .collect()
    }

    /// Итог действия, если он записан.
    pub fn outcome_of(&self, id: ActionId) -> Option<ActionOutcome> {
        self.lock()
            .iter()
            .find(|e| e.req.id == id)
            .and_then(|e| e.outcome.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl IntentLog for MemoryIntentLog {
    fn begin(&self, req: &ActionRequest) -> io::Result<()> {
        let mut entries = self.lock();
        if entries.len() >= KEPT
            && let Some(oldest) = entries.iter().position(|e| e.outcome.is_some())
        {
            entries.remove(oldest);
        }
        entries.push(Entry {
            req: req.clone(),
            outcome: None,
        });
        drop(entries);
        Ok(())
    }

    fn finish(&self, id: ActionId, outcome: &ActionOutcome) {
        if let Some(e) = self.lock().iter_mut().find(|e| e.req.id == id) {
            e.outcome = Some(outcome.clone());
        }
    }

    fn pending(&self) -> Vec<ActionRequest> {
        self.lock()
            .iter()
            .filter(|e| e.outcome.is_none())
            .map(|e| e.req.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use alfred_domain::{ActionKind, Channel, Origin, TurnId};

    use super::*;

    #[test]
    fn a_day_of_deeds_stays_small_and_keeps_what_is_unfinished() {
        let log = MemoryIntentLog::new();
        let done = ActionOutcome::Unknown;
        for id in 1..=1000 {
            log.begin(&ActionRequest {
                id: ActionId::new(id),
                turn: TurnId::new(1),
                kind: ActionKind::ReadPage,
                origin: Origin::Owner {
                    channel: Channel::Text,
                },
            })
            .unwrap();
            if id != 1 {
                log.finish(ActionId::new(id), &done);
            }
        }
        assert_eq!(log.len(), KEPT);
        assert_eq!(log.pending().len(), 1);
        assert_eq!(log.outcome_of(ActionId::new(1000)), Some(done));
    }
}
