//! Типы исполнителя: итоги шагов, события и настройки.

use alfred_domain::CancelToken;

use crate::task::TaskId;

/// Итог одного шага от исполнителя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepResult {
    /// Выполнен, код итога.
    Done(u16),
    /// Не выполнен (можно повторять, если шаг идемпотентен).
    Failed(u16),
    /// Неизвестно, выполнен ли.
    Unknown,
}

/// Исполнитель шага: разобрать строку, пройти защиту, выполнить (реализует движок хода).
pub trait StepExecutor: Send + Sync + 'static {
    /// Выполнить строку плана. Должен смотреть на `cancel` и вернуться быстро.
    fn execute(&self, line: &str, cancel: &CancelToken) -> StepResult;

    /// То же для первого шага дела, поставленного на время: исполнитель знает, вовремя ли оно
    /// началось, и опоздавшее может назвать пропущенным.
    fn execute_due(&self, line: &str, due: Due, cancel: &CancelToken) -> StepResult {
        let _ = due;
        self.execute(line, cancel)
    }
}

/// Срок, по которому дело началось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    /// Назначенный момент, секунды Unix; у повтора последний из наступивших.
    pub at: i64,
    /// На сколько секунд опоздали: компьютер спал или Альфред был закрыт.
    pub late: i64,
    /// Сколько более ранних раз повтора прошло совсем без Альфреда.
    pub missed: u32,
}

/// Чем закончилась задача.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishKind {
    /// Все шаги выполнены.
    Done,
    /// Провалена.
    Failed,
    /// Отменена.
    Cancelled,
}

/// Почему нужен хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedsOwnerReason {
    /// Шаг оборвался сбоем, и неизвестно, сделан ли он; повторять нельзя без подтверждения.
    UnknownOutcome,
}

/// События хода; текста хозяина в них нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskEvent {
    /// Задача пошла исполняться.
    Started(TaskId),
    /// Шаг `idx` выполнен.
    StepDone(TaskId, usize),
    /// Задача ушла в ожидание (срок, повтор, событие).
    Waiting(TaskId),
    /// Задача закончилась (повторяющаяся после этого ждёт следующего срока).
    Finished(TaskId, FinishKind),
    /// Срок ожидания события вышел: задача снята, её шаги не исполнялись.
    Expired(TaskId),
    /// Шаг повторяющегося дела оборвался сбоем: исход неизвестен, дело ждёт следующего срока.
    Interrupted(TaskId),
    /// Нужно решение хозяина.
    NeedsOwner(TaskId, NeedsOwnerReason),
}

/// Решение хозяина по шагу с неизвестным исходом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepVerdict {
    /// Шаг был выполнен: идти дальше.
    WasDone,
    /// Не выполнен: повторить.
    Retry,
    /// Отказаться от задачи.
    Abandon,
}

/// Настройки исполнителя.
#[derive(Debug, Clone, Copy)]
pub struct RunnerConfig {
    /// Сколько задач исполняется одновременно.
    pub max_concurrent: usize,
    /// Сколько раз пробовать повторяемый шаг.
    pub max_attempts: u32,
    /// Первая пауза перед повтором, секунд; дальше удваивается.
    pub backoff_base: i64,
    /// Потолок паузы, секунд.
    pub backoff_cap: i64,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 2,
            max_attempts: 4,
            backoff_base: 5,
            backoff_cap: 3600,
        }
    }
}
