//! Журнал намерений текстового входа: в памяти или на диске (`--journal`).

use alfred_domain::{ActionId, ActionOutcome, ActionRequest};
use alfred_journal::FileIntentLog;
use alfred_turn::{IntentLog, MemoryIntentLog};

/// Журнал в памяти (по умолчанию) или файловый.
pub(crate) enum CliLog {
    Memory(MemoryIntentLog),
    File(FileIntentLog),
}

impl IntentLog for CliLog {
    fn begin(&self, req: &ActionRequest) -> std::io::Result<()> {
        match self {
            Self::Memory(l) => l.begin(req),
            Self::File(l) => l.begin(req),
        }
    }

    fn finish(&self, id: ActionId, outcome: &ActionOutcome) {
        match self {
            Self::Memory(l) => l.finish(id, outcome),
            Self::File(l) => l.finish(id, outcome),
        }
    }

    fn pending(&self) -> Vec<ActionRequest> {
        match self {
            Self::Memory(l) => l.pending(),
            Self::File(l) => l.pending(),
        }
    }
}
