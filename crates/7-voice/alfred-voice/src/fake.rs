//! Записывающий синтезатор для тестов: звука нет, сети нет.

use crate::{Tts, VoiceError};

/// Один записанный вызов синтезатора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtsCall {
    /// `begin`.
    Begin,
    /// `speak_chunk` с текстом.
    Chunk(Box<str>),
    /// `draw` с линией картины.
    Draw(Box<str>),
    /// `end`.
    End,
    /// `stop`.
    Stop,
}

/// Синтезатор-пустышка: помнит вызовы по порядку.
#[derive(Debug, Default)]
pub struct FakeTts {
    /// Все вызовы с начала жизни.
    pub calls: Vec<TtsCall>,
}

impl FakeTts {
    /// Сколько раз вызывали `stop`.
    pub fn stops(&self) -> usize {
        self.calls.iter().filter(|c| **c == TtsCall::Stop).count()
    }

    /// Тексты озвученных кусков по порядку.
    pub fn chunks(&self) -> Vec<&str> {
        self.calls
            .iter()
            .filter_map(|c| match c {
                TtsCall::Chunk(t) => Some(&**t),
                _ => None,
            })
            .collect()
    }
}

impl Tts for FakeTts {
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.calls.push(TtsCall::Begin);
        Ok(())
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.calls.push(TtsCall::Chunk(text.into()));
        Ok(())
    }
    fn draw(&mut self, line: &str) {
        self.calls.push(TtsCall::Draw(line.into()));
    }
    fn is_drawn(&self) -> bool {
        // Картина последней реплики; следующая обычная её сменила бы.
        self.calls
            .iter()
            .rev()
            .take_while(|c| **c != TtsCall::Begin)
            .any(|c| matches!(c, TtsCall::Draw(_)))
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        self.calls.push(TtsCall::End);
        Ok(())
    }
    fn stop(&mut self) {
        self.calls.push(TtsCall::Stop);
    }
}
