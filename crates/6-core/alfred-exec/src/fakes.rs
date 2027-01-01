//! Поддельные службы для тестов: всё в памяти, вызовы записываются, сбои по просьбе.
//!
//! Подделки публичны: тесты верхних крейтов собирают исполнитель на них же.

mod files;
mod tasks;
mod web;

pub use files::FakeFiles;
pub use tasks::FakeTasks;
pub use web::FakeWeb;

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::services::{DiaryLine, HandsError, MemoryHands, Past, Stored};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Подделка памяти: список фактов, поиск по вхождению слова запроса.
#[derive(Default)]
pub struct FakeMemory {
    facts: Mutex<Vec<String>>,
    past: Mutex<Option<(String, Past)>>,
    diary: Mutex<Vec<DiaryLine>>,
}

impl FakeMemory {
    /// Пустая память.
    pub fn new() -> Self {
        Self::default()
    }

    /// Что сейчас помнит.
    pub fn facts(&self) -> Vec<String> {
        lock(&self.facts).clone()
    }

    /// На вопрос `phrase` ответить прошедшим `past`.
    pub fn set_past(&self, phrase: &str, past: Past) {
        *lock(&self.past) = Some((phrase.to_owned(), past));
    }

    /// Строка журнала, новее прежних.
    pub fn add_diary(&self, line: DiaryLine) {
        lock(&self.diary).insert(0, line);
    }

    fn hit(fact: &str, query: &str) -> bool {
        let f = fact.to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .any(|w| f.contains(w))
    }
}

impl MemoryHands for FakeMemory {
    fn diary(&self, most: usize) -> Vec<DiaryLine> {
        lock(&self.diary).iter().take(most).cloned().collect()
    }

    fn remember(&self, text: &str) -> Result<Stored, HandsError> {
        let mut f = lock(&self.facts);
        if f.iter().any(|x| x == text) {
            return Ok(Stored::Already);
        }
        f.push(text.to_owned());
        Ok(Stored::Saved)
    }

    fn recall(&self, query: &str) -> Result<Vec<Box<str>>, HandsError> {
        Ok(lock(&self.facts)
            .iter()
            .filter(|f| Self::hit(f, query))
            .take(3)
            .map(|f| f.as_str().into())
            .collect())
    }

    fn forget(&self, query: &str) -> Result<crate::Forgotten, HandsError> {
        let mut f = lock(&self.facts);
        let before = f.len();
        f.retain(|x| !Self::hit(x, query));
        let gone = before - f.len();
        Ok(crate::Forgotten {
            count: gone,
            facts: gone,
            kept: 0,
        })
    }

    fn keep_in_mind(&self, _on: bool) {}

    fn past(&self, phrase: &str) -> Option<Past> {
        let past = lock(&self.past);
        past.as_ref()
            .filter(|(asked, _)| asked == phrase)
            .map(|(_, past)| past.clone())
    }
}
