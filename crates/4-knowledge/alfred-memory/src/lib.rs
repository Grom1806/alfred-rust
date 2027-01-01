//! Память Альфреда: факты о хозяине и журнал бесед, только на этой машине.
//!
//! Хранилище - дозаписываемые JSONL-файлы (`facts.jsonl`, `conversation.jsonl`) без базы данных.
//! Факты пишутся с fsync, файл уплотняется при открытии и по ходу, когда мусора больше 30 %.
//! Оборванная последняя строка (сбой питания) игнорируется. Поиск - BM25 по основам русских слов;
//! личное не отдаётся бесплатным облачным моделям (`ModelTrust::UntrustedCloud`).

mod about;
mod clock;
mod conversation;
mod error;
mod extract;
mod fact;
mod heard;
mod jsonl;
mod memory;
mod recall;
mod recap;
mod secret;
mod talk;
mod text;
mod when;

pub use clock::{Clock, DAY, ManualClock, SystemClock};
pub use conversation::{DaySummary, Turn};
pub use error::MemoryError;
pub use extract::{extract, own_fact};
pub use fact::{Fact, MemoryScope, ModelTrust, NewFact, Outcome, Remembered, Source, Subject};
pub use heard::{HeardFix, HeardStore, MAX_HEARD, MAX_KEY_CHARS};
pub use memory::{Memory, Options, default_dir};
pub use recall::{Recalled, RecalledKind};
pub use recap::{DiaryLine, PastDeed, Recap};
pub use secret::is_sensitive;
pub use text::{mentions, restates, stem, tokens};

#[cfg(test)]
mod tests;
