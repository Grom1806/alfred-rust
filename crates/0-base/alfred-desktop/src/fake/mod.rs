//! Поддельный рабочий стол для тестов и текстового режима.
//!
//! Ничего не запускает по-настоящему. Поведение каждой программы задаётся сценарием
//! [`LaunchScript`], а счётчик запусков позволяет тестам проверить «ровно один запуск».

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_domain::{AppId, WindowRef};

use crate::{DesktopError, InvokeOutcome, UiElement, UiOp};

mod desktop;
mod field;
mod room;
#[cfg(test)]
mod tests;
mod ui;

pub use desktop::{BackgroundScript, CloseScript, FakeDesktop, LaunchScript};
pub use field::NewSheet;
pub use room::{FakeRoom, PageTab};
pub use ui::{FakeUiHands, Moused, UiScript};
