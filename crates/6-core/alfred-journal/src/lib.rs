//! Журнал на диске.
//!
//! [`FileIntentLog`] хранит намерения так, чтобы после сбоя было видно, что начато и не закончено
//! (запись `begin` попадает на диск до действия). [`EventLog`] пишет события хода построчно.
//! В файлы идут только номера, виды и итоги: тексты хозяина в доменных типах не живут.

mod event_log;
mod file_log;
mod line;
mod rungs;
mod trace;

pub use event_log::{EventLog, VoiceTimes};
pub use file_log::{COMPACT_THRESHOLD, FileIntentLog, IoErrors};
pub use rungs::rungs_report;
pub use trace::{Diverged, Input, Level, Limits, Recorder, Replayer, Step, digest, load, sweep};
