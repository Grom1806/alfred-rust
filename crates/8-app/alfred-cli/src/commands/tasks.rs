//! Долгие дела в процессе CLI: напоминания, таймеры и дела из строк плана.
//!
//! Хранилище лежит рядом с памятью (`<данные>/tasks`). Исполнитель спит на условной переменной,
//! опроса нет. Шаг `say <текст>` (так устроены напоминания и таймеры) доставляется через
//! переданную функцию: в текстовом режиме это печать, в голосовом - речь.
//!
//! Остальные строки плана (`open`, `site`, `remember`, ...) исполняет отдельный движок хода
//! для дел: он собирается при первом таком шаге той же фабрикой, что и обычный, с теми же руками
//! (Chrome, файлы, память, дела). Движок хозяйского потока для этого не нужен: он не переходит
//! между потоками, а шаги идут в рабочих потоках исполнителя. Шаг, которому нужно «да» хозяина
//! или который защита отклонила, считается невыполненным: ночью спросить некого.
//!
//! Дела создаются через `TaskRunner::add`: напоминания и таймеры из фраз и плана - руками дел
//! (`hands::tasks`), дело из нескольких строк плана - [`Tasks::add_plan`].
//!
//! Часовой пояс для «каждый день в…»: на Windows его отдаёт `alfred-files` (`utc_offset_at`),
//! на других системах он UTC, если не задана переменная `ALFRED_UTC_OFFSET_MIN` (минуты к востоку
//! от UTC). Смещение берётся на момент запроса, поэтому смена на летнее время подхватывается.

pub(crate) mod bell;
mod steps;

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use alfred_tasks::{
    FinishKind, NewTask, RunnerConfig, StepResult, StoreError, SystemWall, TaskEvent, TaskId,
    TaskRunner, TaskStore,
};

use self::bell::{Bell, Bells};
use self::steps::{Remind, Report, Steps, System};
use crate::setup::engine::CliEngine;
use crate::waits::{Found, Senses, Watch};

/// Куда доставляется текст для хозяина.
pub(crate) type Deliver = Arc<dyn Fn(&str) + Send + Sync>;

/// Что с отчётом о сообщениях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportNews {
    /// Пришёл его срок.
    Due,
    /// Его сняли с расписания.
    Off,
}

/// Кому отдаётся отчёт: новость и просьба, которой он исполняется.
pub(crate) type ReportTo = Arc<dyn Fn(ReportNews, &str) + Send + Sync>;

/// Свой шаг дела, которому не нужен движок хода (дообучение слуха): возвращает итог шага.
pub(crate) type Hook = Arc<dyn Fn() -> StepResult + Send + Sync>;

/// Строка шага, которую исполняет [`Hook`].
pub(crate) const HOOK_LINE: &str = "voice-train";

/// Просьба хозяина на потом: `do <срок или 0> <слова>`. Разбирается и проходит защиту в свой
/// срок, как обычная.
pub(crate) const DO: &str = "do ";
/// Рассказать, что написали в мессенджерах: `chat-report <срок или 0> <имена программ>`. Самих
/// сообщений здесь нет: их в срок прочитает голосовой цикл, у которого есть мозг.
pub(crate) const REPORT: &str = "chat-report ";
/// Сказать, чего дождались: `tell <событие>\t<слова по умолчанию>`.
pub(crate) const TELL: &str = "tell ";
/// Открыть то, что установилось: `open-installed <событие>`.
pub(crate) const OPEN_INSTALLED: &str = "open-installed ";

/// Поставить программу, о которой хозяин сказал «да»: `install-package <источник> <номер>
/// <название>`.
pub(crate) const INSTALL: &str = "install-package ";
/// Удалить программу, о которой хозяин сказал «да»: `remove-package <источник>\t<запись>\t<название>`.
pub(crate) const REMOVE: &str = "remove-package ";

/// Выключить компьютер: `power-off <shutdown|restart> <срок или 0> <сколько секунд предупреждать>
/// [событие]`.
/// «Да» хозяин сказал, когда ставил.
pub(crate) const POWER: &str = "power-off ";
/// За сколько секунд до выключения сказать о нём вслух.
pub(crate) const POWER_WARN: i64 = 60;
/// Фабрика движка для шагов дел.
pub(crate) type StepFactory = Box<dyn Fn() -> CliEngine + Send + Sync>;

/// Слабая ссылка на исполнитель: руки дел и движок шагов создаются раньше исполнителя,
/// а сильная ссылка из них замкнула бы круг и исполнитель никогда не закрылся бы.
pub(crate) type TaskLink = Arc<Link>;

/// Что рукам дел нужно от запущенных дел.
#[derive(Default)]
pub(crate) struct Link {
    runner: OnceLock<Weak<TaskRunner>>,
    ring: Bells,
}

impl Link {
    /// Чем звонить будильнику и таймеру; звать до [`start`], иначе первое дело звонка не застанет.
    /// Без него их текст только говорится один раз.
    #[cfg_attr(not(all(windows, feature = "voice")), allow(dead_code))]
    pub(crate) fn ringing(&self, bell: impl Bell + 'static) {
        let _ = self.ring.set(Box::new(bell));
    }

    /// Погасить звонок, который звенит сейчас, и назвать его.
    pub(crate) fn hush(&self) -> Option<String> {
        self.ring.get()?.hush()
    }
}

impl std::ops::Deref for Link {
    type Target = OnceLock<Weak<TaskRunner>>;

    fn deref(&self) -> &Self::Target {
        &self.runner
    }
}

/// Пустая связка, которую заполнит [`start`].
pub(crate) fn new_link() -> TaskLink {
    TaskLink::default()
}

/// Смещение в минутах: переменная окружения сильнее системы; вне разумных пределов она не берётся.
fn pick_offset(env: Option<&str>, system_secs: i64) -> i32 {
    env.and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|m| m.abs() <= 14 * 60)
        .unwrap_or_else(|| i32::try_from(system_secs / 60).unwrap_or(0))
}

/// Смещение местного времени от UTC в минутах на момент `at` (секунды Unix): весной и осенью оно
/// меняется, и напоминание на апрель ставится уже по летнему времени.
pub(crate) fn utc_offset_minutes(at: i64) -> i32 {
    pick_offset(
        std::env::var("ALFRED_UTC_OFFSET_MIN").ok().as_deref(),
        alfred_files::utc_offset_at(at),
    )
}

/// Живой исполнитель; пока объект жив, задачи идут. Остановка при `Drop`.
pub(crate) struct Tasks {
    /// Останавливается раньше исполнителя.
    watch: Option<Watch>,
    runner: Arc<TaskRunner>,
    found: Found,
    system: System,
    report: Report,
    remind: Remind,
}

impl Tasks {
    /// Кому отдавать напоминания: их повторяют, если хозяин не расслышал. Без него они идут туда же,
    /// куда и остальное.
    #[cfg_attr(not(all(windows, feature = "voice")), allow(dead_code))]
    pub(crate) fn reminding(self, to: Deliver) -> Self {
        let _ = self.remind.set(to);
        self
    }

    /// Кому отдавать отчёт о сообщениях. Без него Альфред в срок только напомнит о нём.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn reporting(self, to: ReportTo) -> Self {
        let _ = self.report.set(to);
        self
    }

    /// Дать руки в систему: назначенное выключение без них не делается.
    pub(crate) fn with_system(self, system: Arc<dyn alfred_exec::SystemHands>) -> Self {
        let _ = self.system.set(system);
        self
    }

    /// Следить за тем, чего ждут дела. Без глаз (симуляция) ожидания кончаются только сроком.
    pub(crate) fn watching(mut self, senses: Option<Arc<dyn Senses>>) -> Self {
        self.watch =
            senses.and_then(|s| crate::waits::start(&self.runner, s, Arc::clone(&self.found)));
        self
    }

    /// Исполнитель (чтобы читать задачи в проверках).
    pub(crate) const fn runner(&self) -> &Arc<TaskRunner> {
        &self.runner
    }

    /// Дело из нескольких строк плана («открой блокнот», «say готово»): строки идут по порядку.
    /// Строки с действиями не повторяются вслепую: повтор открытия сайта безвреден, а
    /// отправка или удаление - нет, поэтому шаг помечается повторяемым только для `say`.
    pub(crate) fn add_plan(
        &self,
        title: &str,
        lines: &[&str],
        at: Option<alfred_tasks::Schedule>,
    ) -> Result<TaskId, StoreError> {
        let mut task = NewTask::new(title, at).visible();
        for line in lines {
            task = task.step(line, line.starts_with("say "));
        }
        self.runner.add(task)
    }
}

/// Запустить исполнитель над хранилищем в `dir`. Ошибка открытия - одна строка и `None`.
/// `link` получает слабую ссылку на исполнитель для рук дел.
pub(crate) fn start(
    dir: &Path,
    deliver: &Deliver,
    link: &TaskLink,
    make: StepFactory,
) -> Option<Tasks> {
    start_with(dir, deliver, link, make, None)
}

/// То же, с собственным шагом `voice-train` (см. [`Hook`]).
pub(crate) fn start_with(
    dir: &Path,
    deliver: &Deliver,
    link: &TaskLink,
    make: StepFactory,
    hook: Option<Hook>,
) -> Option<Tasks> {
    start_by_clock(dir, deliver, link, make, hook, Arc::new(SystemWall))
}

/// То же по другим часам: на поддельном столе стоит один и тот же день.
pub(crate) fn start_by_clock(
    dir: &Path,
    deliver: &Deliver,
    link: &TaskLink,
    make: StepFactory,
    hook: Option<Hook>,
    clock: Arc<dyn alfred_tasks::WallClock>,
) -> Option<Tasks> {
    let store = match TaskStore::open(dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("задачи не открылись: {e}");
            return None;
        }
    };
    let found = Found::default();
    let system = System::default();
    let report = Report::default();
    let remind = Remind::default();
    let steps = Steps {
        ring: Arc::clone(&link.ring),
        remind: Arc::clone(&remind),
        report: Arc::clone(&report),
        system: Arc::clone(&system),
        found: Arc::clone(&found),
        hook,
        deliver: Arc::clone(deliver),
        make,
        engine: Mutex::new(None),
    };
    let (runner, rx) = TaskRunner::start(
        store,
        Arc::new(steps),
        clock,
        Arc::new(utc_offset_minutes),
        RunnerConfig::default(),
    );
    let runner = Arc::new(runner);
    // Один запуск на процесс; повтор оставил бы прежнюю ссылку, а она живая.
    let _ = link.set(Arc::downgrade(&runner));
    let d = Arc::clone(deliver);
    let tasks = Arc::downgrade(&runner);
    let reports = Arc::clone(&report);
    // Поток спит на канале; он кончается, когда исполнитель закрыт.
    let spawned = std::thread::Builder::new()
        .name("alfred-task-events".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                // Снятый отчёт мог уже уйти циклу и ждать там свободного хозяина.
                if let TaskEvent::Finished(id, FinishKind::Cancelled) = event
                    && let Some(to) = reports.get()
                    && let Some(t) = tasks.upgrade().and_then(|r| r.task(id))
                {
                    for step in &t.steps {
                        if let Some((_, chats)) = steps::report_of(step.line.as_str()) {
                            to(ReportNews::Off, &alfred_intent::report_wish(chats));
                        }
                    }
                }
                if let TaskEvent::Expired(id) = event {
                    let title = tasks.upgrade().and_then(|r| r.task(id));
                    d(&title.map_or_else(
                        || "Сутки прошли, больше не жду.".to_owned(),
                        |t| format!("Не дождался, когда {}. Больше не жду.", t.title.as_str()),
                    ));
                }
                if let TaskEvent::Interrupted(id) = event
                    && let Some(t) = tasks.upgrade().and_then(|r| r.task(id))
                {
                    d(&format!(
                        "Меня прервали посреди дела {}. Сделал ли его, не знаю.",
                        crate::hands::tasks::interrupted_name(&t)
                    ));
                }
                if let TaskEvent::NeedsOwner(id, _) = event {
                    d(&format!(
                        "Задача {} ждёт вашего решения: неизвестно, выполнился ли её шаг.",
                        id.0
                    ));
                }
            }
        });
    if spawned.is_err() {
        eprintln!("поток событий задач не запустился");
    }
    Some(Tasks {
        watch: None,
        runner,
        found,
        system,
        report,
        remind,
    })
}

#[cfg(test)]
mod tests;
