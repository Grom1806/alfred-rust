//! Мозг Альфреда: провайдер Claude Code CLI в потоковом JSON.
//!
//! Используется подписка хозяина: один тёплый процесс
//! `claude -p --input-format stream-json --output-format stream-json --verbose`
//! живёт между ходами. Прямой API (платный ключ) станет запасным провайдером позже.
//!
//! Что подтверждено документацией (code.claude.com/docs/en/headless, agent-sdk/typescript):
//! флаги, события `system/init`, `assistant`, `stream_event` (`text_delta`), `result`
//! (`is_error` при подтипе `success` бывает при лимитах), запрос `interrupt` в control-протоколе.
//! Не подтверждено и принято по формату Agent SDK: точная форма входной строки
//! `{"type":"user","message":{...}}` (без `session_id`) и форма `control_request` для `interrupt`.
//! Тексты хозяина и ответов не логируются и не попадают в ошибки.

pub mod config;
pub mod error;
pub mod event;
pub mod protocol;
mod pump;
mod retold;
pub mod session;

pub use config::CliConfig;
pub use error::BrainError;
pub use event::{BrainEvent, ErrorKind, TurnStats};
pub use session::{CliSession, on_spawn, spawned};
