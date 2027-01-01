//! Сценарный распознаватель для тестов: каждый `accept` показывает следующую гипотезу.

use crate::{EarError, Recognizer};

/// Распознаватель по сценарию. После конца сценария держит последнюю гипотезу.
#[derive(Debug, Default)]
pub struct FakeRecognizer {
    script: Vec<Box<str>>,
    final_text: Option<Box<str>>,
    cursor: usize,
    fail_accept: bool,
    /// Всего принято отсчётов.
    pub accepted_samples: usize,
    /// Сколько раз вызывали `finalize`.
    pub finalize_calls: usize,
    /// Сколько раз вызывали `reset`.
    pub resets: usize,
}

impl FakeRecognizer {
    /// Сценарий гипотез и финальный текст.
    pub fn new(script: &[&str], final_text: Option<&str>) -> Self {
        Self {
            script: script.iter().map(|s| (*s).into()).collect(),
            final_text: final_text.map(Into::into),
            ..Self::default()
        }
    }

    /// Заставить `accept` падать.
    pub fn failing() -> Self {
        Self {
            fail_accept: true,
            ..Self::default()
        }
    }
}

impl Recognizer for FakeRecognizer {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        if self.fail_accept {
            return Err(EarError::Backend("fake"));
        }
        self.accepted_samples += pcm.len();
        if !pcm.is_empty() {
            self.cursor += 1;
        }
        Ok(())
    }

    fn partial(&mut self) -> Option<&str> {
        let idx = self.cursor.min(self.script.len()).checked_sub(1)?;
        self.script.get(idx).map(AsRef::as_ref)
    }

    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        self.finalize_calls += 1;
        self.cursor = 0;
        Ok(self.final_text.clone())
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.cursor = 0;
    }
}
