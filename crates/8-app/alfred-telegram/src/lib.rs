//! Телеграм-мост Альфреда.
//!
//! Устройство по слоям (каждый файл отвечает за одно):
//! - [`token`]: токен бота без утечек (в `Debug` и логах его нет, память затирается);
//! - [`http`]: крошечный HTTPS-клиент к `api.telegram.org` за типажем [`Transport`];
//! - [`api`]: `getUpdates` и `sendMessage`, разбор ответа;
//! - [`pairing`]: кому можно говорить с Альфредом (только привязанный чат, привязка по коду);
//! - [`store`]: где хранится привязанный чат;
//! - [`redact`]: чистка личного из строк журнала;
//! - [`split`]: деление длинного ответа под предел Телеграма;
//! - [`bridge`]: цикл «принять сообщение хозяина / отправить ответ».
//!
//! Крейт не знает ни про движок хода, ни про Windows: ключи и ход подаёт вызывающий.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::assert_is_empty,
        clippy::unnecessary_wraps
    )
)]

pub mod api;
pub mod bridge;
pub mod error;
pub mod http;
pub mod pairing;
pub mod redact;
pub mod split;
pub mod store;
pub mod token;

pub use api::{Api, Update};
pub use bridge::Bridge;
pub use error::TgError;
pub use http::{Https, Transport};
pub use pairing::{Pairing, Verdict};
pub use store::ChatStore;
pub use token::{Token, TokenSource};
