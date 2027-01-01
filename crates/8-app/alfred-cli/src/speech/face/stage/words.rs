//! Слова Альфреда на экране: что сказано и сколько этому стоять.

use std::time::Duration;

use super::scene::{PER_CHAR, reading};

/// Предел длины текста на листе, символов.
const MAX_TEXT: usize = 1000;
/// Как часто спрашивать голос, звучит ли он ещё.
const STILL_TALKING: Duration = Duration::from_millis(250);

/// Что с ними делает голос.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Voice {
    /// Ещё не начал, или о нём ничего не известно.
    #[default]
    Waits,
    /// Произносит.
    Sounds,
    /// Договорил.
    Over,
}

#[derive(Debug, Default)]
pub(super) struct Words {
    text: String,
    /// Голоса нет: слова только читают.
    is_mute: bool,
    voice: Voice,
    /// После них началось новое дело.
    is_past: bool,
    /// Сколько им стоять, когда их дослушали.
    rests: Duration,
}

impl Words {
    pub(super) fn as_str(&self) -> &str {
        &self.text
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Сколько символов на листе.
    pub(super) fn chars(&self) -> u32 {
        u32::try_from(self.text.chars().count()).unwrap_or(u32::MAX)
    }

    pub(super) const fn is_mute(&self) -> bool {
        self.is_mute
    }

    pub(super) const fn mute(&mut self, is_mute: bool) {
        self.is_mute = is_mute;
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
    }

    /// Дальше с новой строки. Показывать пока нечего: строка встанет на лист вместе со словами.
    pub(super) fn break_line(&mut self) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
    }

    /// Началось новое дело: дальше речь уже о нём.
    pub(super) const fn pass(&mut self) {
        self.is_past = true;
    }

    /// Сказано дальше. Слова о прошлом деле уходят, если стояли подписью под сценой (`is_caption`)
    /// или уже отзвучали: длинная работа иначе копила бы отчёт о каждом шаге, и ответ хозяин искал
    /// бы в конце листа. А лист, который ещё звучит или который некому прочесть вслух, дописывается.
    pub(super) fn push(&mut self, chunk: &str, is_caption: bool) {
        let is_over = is_caption || self.voice == Voice::Over;
        if std::mem::take(&mut self.is_past) && is_over && !self.is_mute {
            self.text.clear();
        }
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push(' ');
        }
        self.text.push_str(chunk);
        if let Some((cut, _)) = self.text.char_indices().nth(MAX_TEXT) {
            self.text.truncate(cut);
        }
    }

    /// Дослушав, их держать ещё `rests`. Возвращает весь срок по числу букв: голос ещё не начал, а
    /// без голоса другого счёта и нет.
    pub(super) fn stand(&mut self, rests: Duration) -> Duration {
        self.voice = Voice::Waits;
        self.rests = rests;
        let chars = self.chars();
        rests
            + if self.is_mute {
                reading(chars)
            } else {
                PER_CHAR * chars
            }
    }

    /// Дослушав, держать их не меньше `rests`.
    pub(super) fn rest_for(&mut self, rests: Duration) {
        self.rests = self.rests.max(rests);
    }

    /// Сколько им ещё стоять, если голос известен точно. Расчёт по буквам ошибается в обе стороны:
    /// длинный ответ либо гас вместе с последним словом, либо висел ещё полминуты.
    pub(super) const fn hear(&mut self, sounding: Option<bool>) -> Option<Duration> {
        match sounding {
            _ if self.is_mute => None,
            Some(true) => {
                self.voice = Voice::Sounds;
                Some(STILL_TALKING)
            }
            Some(false) if matches!(self.voice, Voice::Sounds) => {
                self.voice = Voice::Over;
                Some(self.rests)
            }
            _ => None,
        }
    }
}
