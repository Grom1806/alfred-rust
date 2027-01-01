//! Дело, которое поправил хозяин: что было сделано не так и чем исправлено.

use super::{End, Experience, HIDDEN, MAX_ASK, MAX_HINT, MAX_STEPS, OWNER, Trip, blank};

impl Experience {
    /// Хозяин сказал `said` о деле `self`. `now`: чем оно исправлено, если уже исправлено; его
    /// просьба это слова поправки.
    #[must_use]
    pub fn amended(&self, said: &str, now: Option<&Self>) -> Self {
        let was = |s: &Trip| s.why.as_deref().is_none_or(|w| w == OWNER);
        let was = self.steps.iter().filter(|s| was(s)).take(MAX_STEPS / 2);
        let mut steps: Vec<Trip> = was
            .map(|s| Trip {
                does: s.does.clone(),
                why: Some(OWNER.to_owned()),
            })
            .collect();
        steps.extend(now.iter().flat_map(|n| n.steps.iter().cloned()));
        steps.truncate(MAX_STEPS);
        let fix = now.map_or_else(
            || (said.len() <= MAX_ASK).then(|| blank(said, &[])),
            |n| Some(n.ask.clone()),
        );
        Self {
            steps,
            end: now.map_or(End::Failed, |n| match n.end {
                End::Failed => End::Failed,
                _ => End::Fixed,
            }),
            // Пустые слова тоже поправка.
            fix: Some(fix.unwrap_or_default()),
            checked: None,
            ms: now.map_or(self.ms, |n| n.ms),
            at: now.map_or(self.at, |n| n.at),
            ..self.clone()
        }
    }

    /// Поправлял ли это дело хозяин.
    pub(super) const fn corrected(&self) -> bool {
        self.fix.is_some()
    }

    /// Строки мозгу о поправке. Подписей, которых нет в карте, в них нет.
    pub(super) fn told_by_owner(&self) -> Vec<String> {
        let Some(fix) = &self.fix else {
            return Vec::new();
        };
        let steps = |wrong: bool| {
            let chosen = self
                .steps
                .iter()
                .filter(|s| !s.does.contains(HIDDEN) && s.why.as_deref() == wrong.then_some(OWNER));
            let chosen: Vec<&str> = chosen.map(|s| &*s.does).collect();
            chosen.join("; ")
        };
        let mut out = vec![format!("хозяин поправил «{}»: «{fix}»", self.ask)];
        let (was, now) = (steps(true), steps(false));
        if !was.is_empty() {
            out.push(format!("тогда было сделано не так: {was}"));
        }
        if !now.is_empty() {
            out.push(format!("тогда исправлено так: {now}"));
        }
        for line in &mut out {
            *line = line.chars().take(MAX_HINT).collect();
        }
        out
    }
}
