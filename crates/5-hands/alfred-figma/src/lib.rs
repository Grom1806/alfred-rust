//! Родной драйвер Figma: Альфред не вставляет картинку, а строит настоящие объекты (фреймы,
//! авто-раскладка, стили, компоненты) руками своего плагина (`drivers/figma-alfred`).
//!
//! - [`ops`]: словарь операций и строгая проверка. Мозг может только то, что в нём есть: ни кода,
//!   ни ссылок, ни путей к файлам.
//! - [`server`]: WebSocket только на `127.0.0.1`; команды идут от Альфреда к плагину.
//! - [`sample`]: пробное задание для `alfred --figma-test`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod ops;
pub mod sample;
pub mod server;

pub use ops::{Op, OpsError, Spec, parse_reply, prepare};
pub use sample::sample;
pub use server::{Frame, Hub, JobError, Outcome, PLUGIN_ID, PORT, Socket, run_job};
