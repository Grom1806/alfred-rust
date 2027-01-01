//! Задания урока: что мозг знает о программе и о чём его просят.

use alfred_brains::BrainRouter;
use alfred_desktop::normalize;
use alfred_lessons::tasks::{TASKS_SYSTEM, Task, level_ask, parse_tasks};
use alfred_turn::TurnConfig;

use super::print;
use crate::lessons::working::called_off;
use crate::mind::brain::Brain;
use crate::mind::config::{Backend, Env, Plan};
use crate::mind::memory_ctx::MemoryPrompt;

/// Подписочный мозг без памяти хозяина и с пустой историей.
pub(super) fn fresh_brain(order: &[Backend]) -> Brain {
    let mut env = Env::from_process();
    env.race = false;
    let router = BrainRouter::new(Plan::decide(order, &env).build(&env));
    Brain::from_inner(alfred_run::Brain::new(
        Box::new(router),
        Box::new(MemoryPrompt::new(None, false)),
        &TurnConfig::default(),
    ))
}

/// Что известно о программе до урока.
pub(super) struct Facts {
    /// Подписи меню, кнопок и полей для мозга.
    pub(super) labels: String,
    /// Версия программы.
    pub(super) version: String,
    /// Все имена карты в нормальной форме.
    pub(super) names: Vec<String>,
    /// Справка из сети и то, чего ещё не пробовали: о чём придумывать задания.
    pub(super) help: String,
    /// Надписи пустого листа, которые читаются кодом: строка состояния.
    pub(super) captions: Vec<String>,
}

impl Facts {
    /// Есть ли такая подпись в программе.
    pub(super) fn knows(&self, label: &str) -> bool {
        let want = normalize(label);
        self.names.iter().any(|n| *n == *want)
    }

    /// По каким надписям можно проверять итог.
    fn readable(&self) -> String {
        if self.captions.is_empty() {
            "The window has no readable captions: never use `shown` in a check.".to_owned()
        } else {
            format!(
                "Captions readable on the empty sheet, for `shown`: {}",
                self.captions.join("; ")
            )
        }
    }
}

/// Задания уровня `level`, придуманные мозгом. `brief`: что уже выучено и что не вышло.
pub(super) fn plan_tasks(
    order: &[Backend],
    facts: &Facts,
    level: u8,
    brief: &str,
    homework: &[String],
) -> Result<Vec<Task>, &'static str> {
    // Листа на экране нет: пока мозг думает, хозяин может работать.
    let stop = called_off;
    let user = format!(
        "Facts about the program (data):\n{}\n{}\n{}{brief}\n\n{}",
        facts.labels,
        facts.readable(),
        facts.help,
        level_ask(level)
    );
    let plan = || {
        let reply = crate::lessons::school::ask_model(order, TASKS_SYSTEM, &user, false, &stop)?;
        let mut tasks = parse_tasks(&reply, &|label| facts.knows(label), homework);
        if facts.captions.is_empty() {
            tasks.retain(|t| !t.by_caption());
        }
        if tasks.is_empty() {
            return Err("мозг не придумал ни одного задания с проверяемым итогом");
        }
        Ok(tasks)
    };
    // Один сорванный ответ не стоит всего урока: знакомство уже позади.
    let tasks = plan().or_else(|why| {
        if called_off() {
            return Err(why);
        }
        print(&format!("{why}; спрашиваю ещё раз"));
        plan()
    })?;
    Ok(tasks)
}
