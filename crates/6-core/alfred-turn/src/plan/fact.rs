//! Строка мозга `remember`: в память идут только слова самого хозяина.
//!
//! Мозг видел экран, где могла быть чужая переписка, письмо или страница. Поэтому его пересказ
//! сверяется с фразой хозяина ещё до защиты; чего хозяин не говорил, то не запоминается.

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, Origin, Target};
use alfred_exec::{Clock, IntentLog};

use super::Run;
use crate::TurnEngine;
use alfred_plan::PlanLine;

/// Хозяин просил запомнить то, чего сам не сказал.
const NOT_SAID: &str =
    "Запоминаю только то, что сказали вы сами. Скажите это словами, и я запомню.";

/// То же мозгу: молча пропавшую строку он считал сделанной.
const NOT_HIS_WORDS: &str =
    "not remembered: only what he said about himself in his own words is kept";

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Шаг, каким его можно исполнить; `None`: запоминать нечего, план идёт дальше, а мозг узнаёт почему.
    pub(super) fn owners_fact(
        &self,
        kind: ActionKind,
        line: &str,
        run: &mut Run<'_>,
    ) -> Option<ActionKind> {
        let ActionKind::Remember { text } = &kind else {
            return Some(kind);
        };
        // После чужой страницы строку отклонит защита и скажет об этом хозяину.
        let foreign = run.origin == Origin::Model { foreign_seen: true };
        if foreign || self.check_task.is_empty() || self.smart.page().is_some() {
            return Some(kind);
        }
        if let Some(own) = alfred_memory::own_fact(text.as_str(), &self.check_task) {
            return Some(ActionKind::Remember {
                text: Target::new(&own),
            });
        }
        let asked = self.check_task.to_lowercase();
        if asked.contains("запомни") || asked.contains("запиши") {
            run.say(NOT_SAID);
        }
        Self::not_kept(line, NOT_HIS_WORDS, run);
        None
    }

    /// Действие строки, уходящей в поток, после той же сверки. Чему нужен текст, который ещё не пришёл,
    /// то возвращается мозгу.
    pub(super) fn owned_act(
        &self,
        line: PlanLine,
        text: &str,
        run: &mut Run<'_>,
    ) -> Option<ActionKind> {
        let PlanLine::Act(kind) = line else {
            return None;
        };
        let kind = self.owners_fact(kind, text, run)?;
        if run.text_first(&kind) {
            self.put_back(&kind, text, run);
            return None;
        }
        Some(kind)
    }

    /// Последняя сверка, общая для всех путей плана: слова в `remember` хозяйские.
    pub(super) fn keeps_foreign(&self, kind: &ActionKind) -> bool {
        matches!(kind, ActionKind::Remember { text }
            if alfred_memory::own_fact(text.as_str(), &self.check_task).as_deref()
                != Some(text.as_str().trim()))
    }
}
