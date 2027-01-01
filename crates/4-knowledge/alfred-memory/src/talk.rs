//! Разговор хозяина с Альфредом: что было вчера, на чём прервались и «забудь это».
//!
//! Хранятся только просьбы самого хозяина ([`Memory::add_turn`]): ответов, экрана и чужих слов
//! здесь нет.

use crate::error::MemoryError;
use crate::memory::Memory;
use crate::text::Doc;
use crate::when::{Span, common, named, past};

/// Столько просьб напоминается за раз.
const SHOWN: usize = 5;
/// Без темы хватает последних: «как мы вчера говорили».
const SHOWN_BARE: usize = 3;

/// Последний обмен: что из него осталось в памяти.
#[derive(Default)]
pub(crate) struct Exchange {
    pub(crate) facts: Vec<u64>,
    turn: bool,
    closed: bool,
}

impl Exchange {
    /// Записан факт этого обмена.
    pub(crate) fn fact(&mut self, id: u64) {
        if self.closed {
            *self = Self::default();
        }
        self.facts.retain(|f| *f != id);
        self.facts.push(id);
    }

    /// Записана просьба: обмен закончен.
    pub(crate) fn said(&mut self) {
        if self.closed {
            *self = Self::default();
        }
        (self.turn, self.closed) = (true, true);
    }
}

impl Memory {
    /// Прошлые просьбы хозяина, если он о них вспоминает, каждая со временем, от старых к новым.
    /// `None`: фраза не о прошлом разговоре. Пустой список: за то время ничего нет.
    #[must_use]
    pub fn recall_talk(&self, phrase: &str, budget_chars: usize) -> Option<Vec<String>> {
        let now = self.clock.now();
        let offset = (self.opts.utc_offset)(now);
        let span = past(phrase, now, offset)?;
        let asked = Doc::new(phrase);
        let topic: Vec<&str> = asked.terms().filter(|t| !common(t)).collect();
        let within = |s: &Span, at: u64| (s.from..s.to).contains(&at);
        let mut found: Vec<(usize, usize)> = self
            .turns
            .iter()
            .enumerate()
            .filter(|(_, t)| within(&span, t.turn.at) && !t.turn.is_hidden())
            .map(|(i, t)| (topic.iter().filter(|w| t.doc.tf(w) > 0).count(), i))
            .collect();
        let best = found.iter().map(|(hits, _)| *hits).max().unwrap_or(0);
        if best > 0 {
            found.retain(|(hits, _)| *hits == best);
        } else if !topic.is_empty() && !span.named {
            // «Мы говорили про отпуск», а об отпуске ни слова: чужая тема только сбила бы.
            return Some(Vec::new());
        }
        let shown = if best > 0 { SHOWN } else { SHOWN_BARE };
        let skip = found.len().saturating_sub(shown);
        Some(self.lines(found.drain(skip..).map(|(_, i)| i), now, budget_chars))
    }

    /// Последние просьбы не старше `secs`: связь после перезапуска.
    #[must_use]
    pub fn last_talk(&self, secs: u64, count: usize, budget_chars: usize) -> Vec<String> {
        let now = self.clock.now();
        let fresh: Vec<usize> = self
            .turns
            .iter()
            .enumerate()
            .filter(|(_, t)| now.saturating_sub(t.turn.at) <= secs && !t.turn.is_hidden())
            .map(|(i, _)| i)
            .collect();
        let skip = fresh.len().saturating_sub(count);
        self.lines(fresh.into_iter().skip(skip), now, budget_chars)
    }

    /// Просьбы строками со временем; не влезшее в предел отбрасывается со старого конца.
    fn lines(&self, picked: impl Iterator<Item = usize>, now: u64, budget: usize) -> Vec<String> {
        let offset = |at: u64| (self.opts.utc_offset)(at);
        let picked: Vec<usize> = picked.collect();
        let each = budget / picked.len().max(1);
        picked
            .into_iter()
            .filter_map(|i| self.turns.get(i))
            .map(|t| {
                let when = named(t.turn.at, now, offset(t.turn.at));
                let room = each.saturating_sub(when.chars().count() + 2);
                let mut said: String = t.turn.owner.chars().take(room).collect();
                if t.turn.owner.chars().count() > room {
                    said.push('…');
                }
                match t.turn.alfred.as_str() {
                    "" => format!("{when}: {said}"),
                    end => format!("{when}: {said} ({end})"),
                }
            })
            .collect()
    }

    /// Обмен кончился, а просьба не записана: «забудь это» дальше прежнего не достаёт.
    pub fn end_exchange(&mut self) {
        if self.exchange.closed {
            self.exchange = Exchange::default();
        }
        self.exchange.closed = true;
    }

    /// «Забудь это»: последняя просьба и то, что из неё запомнено. Возвращает стёртые тексты;
    /// пусто, если от последнего обмена в памяти ничего не осталось.
    pub fn forget_last(&mut self) -> Result<Vec<String>, MemoryError> {
        let last = std::mem::take(&mut self.exchange);
        let mut gone = Vec::new();
        // Обмен без записанной просьбы: «запомни» раз за разом. Это последнее из них.
        let facts = if last.closed {
            last.facts
        } else {
            last.facts.last().copied().into_iter().collect()
        };
        let texts = self.facts.iter().filter(|e| facts.contains(&e.fact.id));
        gone.extend(texts.map(|e| e.fact.text.clone()));
        self.erase_facts(&facts)?;
        if last.turn
            && let Some(said) = self.turns.pop()
        {
            gone.push(said.turn.owner);
            self.rewrite_conversation()?;
        }
        Ok(gone)
    }
}
