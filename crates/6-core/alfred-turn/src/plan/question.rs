//! Вопрос хозяину посреди ответа мозга: было ли за ним ещё дело.

use alfred_intent::AppCatalog;
use alfred_plan::{LineSplitter, PlanLine, is_command, parse_line, plain_line};

use super::{Rounds, Run};
use crate::provenance::Seen;

/// Столько знаков спрошенного шага увидит мозг.
const LINE_CHARS: usize = 100;

/// Шаг, на котором план спросил хозяина.
#[derive(Debug, Default)]
pub(super) struct Question {
    line: Option<Box<str>>,
    /// Чужие слова, которые мозг видел до вопроса.
    seen: Box<str>,
    /// Видел ли он и картинку: её слов в `seen` нет.
    pictured: bool,
}

impl Rounds {
    /// Шаг, после которого в ответе мозга были ещё шаги, чужие слова с экранов до него и была ли
    /// там картинка. Без «да» хозяина он не сделан.
    pub(crate) fn asked(&self) -> Option<(&str, &str, bool)> {
        let line = self.question.line.as_deref()?;
        Some((line, &self.question.seen, self.question.pictured))
    }
}

impl Run<'_> {
    /// Шаг `line` ждёт «да» хозяина. `seen`: чужое, которое мозг видел в этом деле.
    pub(super) fn asks(&mut self, line: &str, seen: Seen<'_>) {
        let line: Box<str> = line.trim().chars().take(LINE_CHARS).collect();
        if let Some(r) = self.rounds.as_mut() {
            r.question.line = Some(line).filter(|line| !line.is_empty());
            r.question.seen = seen.text.into();
            r.question.pictured = seen.pictured;
        }
    }

    /// После спрошенного шага делать нечего: «да» закончит дело само.
    pub(super) fn asks_last(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.question.line = None;
        }
    }
}

impl Run<'_> {
    /// Ответ мозга оборвался раньше конца: были ли после вопроса ещё шаги, а если дело идёт дальше,
    /// какие строки мозг должен написать заново.
    pub(super) fn left_over<S: AsRef<str>>(
        &mut self,
        ended: bool,
        (mut lines, mut splitter): (Vec<Box<str>>, LineSplitter),
        chunks: impl Iterator<Item = S>,
        names: &AppCatalog,
    ) {
        if self.pending.is_some() {
            if !steps_left(lines, splitter, chunks, names) {
                self.asks_last();
            }
        } else if !ended && self.more {
            splitter.finish(&mut lines);
            self.cut_short(&lines);
        }
    }
}

/// Остались ли в ответе мозга шаги после вопроса: `lines` уже пришли, остальное ещё в `chunks`.
/// Сами шаги не исполняются: они писались под экран, которого ещё не было. Чтение кончается на
/// первом из них.
fn steps_left<S: AsRef<str>>(
    mut lines: Vec<Box<str>>,
    mut splitter: LineSplitter,
    chunks: impl Iterator<Item = S>,
    names: &AppCatalog,
) -> bool {
    let judge = |lines: &mut Vec<Box<str>>| {
        lines.drain(..).find_map(|line| {
            let line = plain_line(line, names);
            match parse_line(&line, names) {
                PlanLine::Done => Some(false),
                PlanLine::Act(_) | PlanLine::Look(_) | PlanLine::Show(_) | PlanLine::Own(_) => {
                    Some(true)
                }
                PlanLine::Unknown if is_command(&line) => Some(true),
                _ => None,
            }
        })
    };
    if let Some(left) = judge(&mut lines) {
        return left;
    }
    for chunk in chunks {
        splitter.push(chunk.as_ref(), &mut lines);
        if let Some(left) = judge(&mut lines) {
            return left;
        }
    }
    splitter.finish(&mut lines);
    judge(&mut lines).unwrap_or(false)
}
