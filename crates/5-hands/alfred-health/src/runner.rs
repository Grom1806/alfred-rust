//! Типаж запуска проб: в бою PowerShell, в тестах заготовленные ответы.

use std::time::Duration;

use crate::error::RunError;
use crate::process;

/// Срок одной пробы.
const PROBE_TIMEOUT: Duration = Duration::from_secs(40);

/// Исполнитель скриптов-проб. Скрипты только читают и печатают один JSON.
pub trait Runner: Sync {
    /// Запускает скрипт и возвращает всё, что он напечатал.
    fn run(&self, script: &str) -> Result<String, RunError>;
}

/// Настоящий PowerShell. Вне Windows всегда `Unavailable`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PowerShell;

impl Runner for PowerShell {
    fn run(&self, script: &str) -> Result<String, RunError> {
        process::run(script, PROBE_TIMEOUT)
    }
}
