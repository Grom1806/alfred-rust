//! Долгие дела: задача из строк плана, расписание, журнал на диске и фоновый исполнитель.
//!
//! Покой почти бесплатный: исполнитель спит на условной переменной до ближайшего срока
//! или внешнего толчка, таймеров-опросов нет. Намерение шага пишется на диск (с fsync)
//! до исполнения; шаг, который не повторить безопасно, после сбоя ждёт хозяина.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod day;
mod reminder;
mod runner;
mod schedule;
mod secret;
mod store;
mod task;

pub use day::{DayDue, NoDay, local_day, on_day};
pub use reminder::{next_local_time, reminder, scheduled, timer};
pub use runner::{
    Due, FinishKind, ManualWall, NeedsOwnerReason, RunnerConfig, StepExecutor, StepResult,
    StepVerdict, SystemWall, TaskEvent, TaskRunner, WallClock,
};
pub use schedule::{Schedule, Weekdays};
pub use secret::Secret;
pub use store::{StoreError, TaskStore};
pub use task::{
    FailReason, NewTask, Step, StepState, Task, TaskId, TaskState, WaitFor, initial_state,
};

#[cfg(test)]
mod runner_tests;
