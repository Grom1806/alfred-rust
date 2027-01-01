//! Задача и её шаги.

use serde::{Deserialize, Serialize};

use crate::schedule::Schedule;
use crate::secret::Secret;

/// Номер задачи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(pub u64);

/// Чего ждёт задача.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitFor {
    /// Момента времени (секунды Unix).
    Until(i64),
    /// События вида `app_closed:telegram`.
    Event(Box<str>),
    /// Решения хозяина (исход шага неизвестен).
    Owner,
}

/// Почему задача провалилась. Без текста хозяина: только коды.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailReason {
    /// Шаг, который нельзя повторять, завершился ошибкой с кодом.
    StepFailed(u16),
    /// Повторяемый шаг исчерпал попытки.
    RetriesExhausted(u16),
    /// Не удалось записать намерение на диск: действовать вслепую нельзя.
    StoreError,
    /// Расписание не имеет срабатываний.
    BadSchedule,
    /// Не удалось запустить рабочий поток.
    Spawn,
}

/// Состояние задачи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    /// Готова к запуску.
    Pending,
    /// Исполняется.
    Running,
    /// Ждёт срока, события или хозяина.
    Waiting(WaitFor),
    /// Приостановлена хозяином.
    Paused,
    /// Выполнена.
    Done,
    /// Провалена.
    Failed(FailReason),
    /// Отменена.
    Cancelled,
}

/// Состояние шага.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepState {
    /// Не начат.
    Todo,
    /// Намерение записано, итога нет.
    Running,
    /// Выполнен.
    Done,
    /// Закончился ошибкой.
    Failed,
    /// Неизвестно, выполнен ли (сбой посреди действия).
    Unknown,
}

/// Шаг: строка плана на языке Альфреда (`open telegram`, `say ...`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Строка плана; может содержать текст хозяина, поэтому `Secret`.
    pub line: Secret,
    /// Можно ли безопасно повторить после сбоя.
    pub idempotent: bool,
    /// Состояние.
    pub state: StepState,
    /// Сколько раз начинали.
    pub attempts: u32,
    /// Код итога (без текста).
    pub result_summary_code: Option<u16>,
}

impl Step {
    /// Новый шаг.
    pub fn new(line: &str, idempotent: bool) -> Self {
        Self {
            line: Secret::new(line),
            idempotent,
            state: StepState::Todo,
            attempts: 0,
            result_summary_code: None,
        }
    }
}

/// Задача.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Номер.
    pub id: TaskId,
    /// Название хозяина; в `Debug` только длина.
    pub title: Secret,
    /// Когда создана (секунды Unix).
    pub created: i64,
    /// Состояние.
    pub state: TaskState,
    /// Шаги по порядку.
    pub steps: Vec<Step>,
    /// Индекс следующего шага.
    pub cursor: usize,
    /// Расписание.
    pub schedule: Option<Schedule>,
    /// Показывать ли хозяину ход выполнения.
    pub owner_visible_progress: bool,
}

impl Task {
    /// Такая же новая задача: те же слова, шаги с начала и то же расписание.
    #[must_use]
    pub fn again(&self) -> NewTask {
        let step = |s: &Step| Step::new(s.line.as_str(), s.idempotent);
        NewTask {
            title: self.title.clone(),
            steps: self.steps.iter().map(step).collect(),
            schedule: self.schedule.clone(),
            owner_visible_progress: self.owner_visible_progress,
        }
    }

    /// Закончена навсегда.
    pub fn is_terminal(&self) -> bool {
        matches!(self.state, TaskState::Done | TaskState::Cancelled)
    }
}

/// Описание новой задачи (номер и время создания назначает хранилище).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTask {
    /// Название.
    pub title: Secret,
    /// Шаги.
    pub steps: Vec<Step>,
    /// Расписание.
    pub schedule: Option<Schedule>,
    /// Показывать ли ход выполнения.
    pub owner_visible_progress: bool,
}

impl NewTask {
    /// Задача без шагов.
    pub fn new(title: &str, schedule: Option<Schedule>) -> Self {
        Self {
            title: Secret::new(title),
            steps: Vec::new(),
            schedule,
            owner_visible_progress: false,
        }
    }

    /// Добавить шаг.
    #[must_use]
    pub fn step(mut self, line: &str, idempotent: bool) -> Self {
        self.steps.push(Step::new(line, idempotent));
        self
    }

    /// Показывать ход выполнения хозяину.
    #[must_use]
    pub fn visible(mut self) -> Self {
        self.owner_visible_progress = true;
        self
    }
}

/// Состояние новой (или поставленной на расписание заново) задачи в момент `now`.
pub fn initial_state(
    schedule: Option<&Schedule>,
    now: i64,
    offset: &dyn Fn(i64) -> i32,
) -> TaskState {
    match schedule {
        None => TaskState::Pending,
        Some(Schedule::After(ev) | Schedule::AfterBy { event: ev, .. }) => {
            TaskState::Waiting(WaitFor::Event(ev.clone()))
        }
        Some(s) => s
            .next_fire(now, offset)
            .map_or(TaskState::Failed(FailReason::BadSchedule), |t| {
                TaskState::Waiting(WaitFor::Until(t))
            }),
    }
}
