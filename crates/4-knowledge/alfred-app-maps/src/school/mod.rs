//! «Школа программ». Сначала без мозга: из карты сразу получаются команды на каждый пункт меню,
//! кнопку и клавишу (проверены по построению). Потом быстрый мозг параллельно, по разделам,
//! добавляет только синонимы и цепочки, а код проверяет их по той же карте.
//!
//! Мозгу уходят только имя программы, версия и подписи пунктов меню, кнопок, вкладок, флажков и
//! списков с клавишами. Ни содержимого, ни названий документов и окон, ни списков «недавние».
//! Программы, где подписи — это сами данные (браузеры, переписка, почта, файлы, пароли), не
//! учатся вовсе. Не больше [`DAILY_APPS`] программ в сутки и один раз на версию.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use alfred_app_commands::{Learned, builtin, chord_ok, file_menu, fold};
use alfred_desktop::{UiRole, Via, normalize};
use alfred_domain::{AppId, Reversibility};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AppMap, MapNode, MapStore};

/// Программ в сутки.
pub const DAILY_APPS: u32 = 10;
/// Предел подписей для мозга во всех разделах вместе, байт.
pub const DIGEST_MAX_BYTES: usize = 12 * 1024;
/// Подписей в одном запросе, байт.
const CHUNK_BYTES: usize = 7 * 512;
/// Запросов к мозгу одновременно.
const PARALLEL: usize = 4;
/// Цепочек от мозга в пакете.
const MAX_COMMANDS: usize = 80;
/// Команд прямо из карты.
const MAX_INSTANT: usize = 600;
/// Пакет должен читаться: у `alfred-app-commands` есть предел файла.
const MAX_PACK_BYTES: usize = 240 * 1024;
/// Фраз у одной команды.
const MAX_PHRASES: usize = 8;
/// Шагов в команде.
const MAX_STEPS: usize = 6;
/// Пауза, пока раскрывается меню.
const MENU_WAIT_MS: u16 = 150;

mod about;
#[cfg(test)]
mod capture_gate_tests;
mod digest;
mod keys;
mod pack;
mod private_hosts;
mod private_tabs;
mod rules;
mod run;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tests;

pub use self::about::private_about;
pub use self::digest::*;
pub use self::keys::{deletes, key_closed, own_keys_fit, turns_document};
pub use self::pack::*;
pub use self::private_hosts::{
    Personal, exam_path, host_privacy, messages_path, page_privacy, path_privacy, pay_path,
    private_host, private_path,
};
pub use self::private_tabs::private_tab;
pub use self::rules::*;
pub use self::run::*;
