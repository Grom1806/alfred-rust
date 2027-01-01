//! Банк голоса хозяина: каждая фраза сохраняется звуком (WAV 16 кГц, моно) и подписью.
//!
//! Подпись попадает в `labeled/` только когда ей можно верить: код исполнил фразу удачно и хозяин
//! не отменил её 15 с, либо хозяин сам поправил слух («нет, я сказал …»). Всё остальное лежит
//! в `unlabeled/` как сырьё на будущее, с отдельным меньшим пределом. Банк живёт только на ПК
//! хозяина: никуда не отправляется и в журнал не попадает.
//!
//! Запись идёт в фоновом потоке ([`Bank`]); цикл голоса только передаёт буфер и не ждёт диска.
//! Над банком работает расписание дообучения ([`autotrain`]): решает по минутам размеченной речи,
//! простою ПК, питанию и полноэкранной игре, а запуск и замеры машины берёт через типажи.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod autotrain;
mod bank;
mod command;
mod error;
mod first;
mod label;
mod store;
mod wav;

pub use bank::{Bank, MAX_MS, MIN_MS, Save};
pub use command::{
    Command, confirm_delete_phrase, count_phrase, deleted_phrase, disabled_phrase, is_undo_phrase,
    parse_command, recording_phrase,
};
pub use error::BankError;
pub use first::{FIRST_PHRASES, FirstPhrases, Outcome};
pub use label::{Label, Source};
pub use store::{Caps, Stats, Store, count_records};
pub use wav::{HEADER_LEN, duration_ms, encode as encode_wav, write_to as write_wav};
