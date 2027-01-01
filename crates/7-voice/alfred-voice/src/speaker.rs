//! Ведущий хода речи: дельты мозга -> куски -> синтезатор.

use alfred_domain::CancelToken;

use crate::{Chunk, SentenceChunker, Tts, VoiceError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Ход ещё не начат или начат без звука.
    Idle,
    /// `begin` вызван, куски идут.
    Speaking,
    /// Отмена: вход игнорируется до `reset`.
    Stopped,
}

/// Ведёт один ход речи поверх синтезатора.
#[derive(Debug)]
pub struct Speaker<T: Tts> {
    tts: T,
    chunker: SentenceChunker,
    ready: Vec<Chunk>,
    state: State,
    deltas: usize,
    first_chunk_at_delta: Option<usize>,
}

impl<T: Tts> Speaker<T> {
    /// Ведущий над синтезатором.
    pub fn new(tts: T) -> Self {
        Self {
            tts,
            chunker: SentenceChunker::new(),
            ready: Vec::new(),
            state: State::Idle,
            deltas: 0,
            first_chunk_at_delta: None,
        }
    }

    /// Синтезатор (для проверок и настройки).
    pub fn tts(&self) -> &T {
        &self.tts
    }

    /// Номер дельты (с 0), давшей первый звучащий кусок; для замера задержки.
    pub fn first_chunk_at_delta(&self) -> Option<usize> {
        self.first_chunk_at_delta
    }

    /// Следующая фраза — стандартная, из шаблона ответа кода: её можно брать из кэша звука
    /// и класть в него. Пометка действует на ровно этот текст и сбрасывается в `reset`.
    pub fn mark_stock(&mut self, text: &str) {
        self.tts.set_stock(Some(text));
    }

    /// Слова этого хода уже показаны (см. [`Tts::set_shown`]). Сбрасывается в `reset`.
    pub fn mark_shown(&mut self) {
        self.tts.set_shown();
    }

    /// Ответ вот-вот появится: синтезатор может открыть поток заранее.
    pub fn prepare(&mut self) {
        self.tts.prepare();
    }

    /// То же перед живым показом (см. [`Tts::prepare_show`]).
    pub fn prepare_show(&mut self) {
        self.tts.prepare_show();
    }

    /// Подать дельту текста; законченные куски уходят в синтезатор сразу.
    pub fn feed(&mut self, delta: &str, cancel: &CancelToken) -> Result<(), VoiceError> {
        if self.check_cancel(cancel) {
            return Ok(());
        }
        let index = self.deltas;
        self.deltas += 1;
        self.chunker.push(delta, &mut self.ready);
        self.forward(index)
    }

    /// Фраза живого показа целиком: картина привязана к её началу, резать её нельзя.
    pub fn tell(&mut self, text: &str, cancel: &CancelToken) -> Result<(), VoiceError> {
        if self.check_cancel(cancel) {
            return Ok(());
        }
        let index = self.deltas;
        self.deltas += 1;
        // Сказанное до показа звучит раньше него.
        self.chunker.finish(&mut self.ready);
        self.forward(index)?;
        self.speak(text, index, T::tell)
    }

    /// Линия картины к последней фразе показа.
    pub fn draw(&mut self, line: &str, cancel: &CancelToken) {
        if !self.check_cancel(cancel) {
            self.tts.draw(line);
        }
    }

    /// Текст хода кончился: озвучить остаток и закрыть реплику.
    pub fn finish(&mut self, cancel: &CancelToken) -> Result<(), VoiceError> {
        if self.check_cancel(cancel) {
            return Ok(());
        }
        self.chunker.finish(&mut self.ready);
        self.forward(self.deltas)?;
        if self.state == State::Speaking {
            self.state = State::Idle;
            self.tts.end()?;
        }
        Ok(())
    }

    /// Начать новый ход: снять остановку, забыть текст и замеры.
    pub fn reset(&mut self) {
        self.chunker.reset();
        self.ready.clear();
        self.state = State::Idle;
        self.deltas = 0;
        self.first_chunk_at_delta = None;
        self.tts.set_stock(None);
    }

    /// Истина, если ход остановлен; `stop` синтезатору уходит ровно один раз.
    fn check_cancel(&mut self, cancel: &CancelToken) -> bool {
        if self.state != State::Stopped && cancel.is_cancelled() {
            self.state = State::Stopped;
            self.ready.clear();
            self.tts.stop();
        }
        self.state == State::Stopped
    }

    fn forward(&mut self, delta_index: usize) -> Result<(), VoiceError> {
        let mut chunks = std::mem::take(&mut self.ready);
        let mut result = Ok(());
        for chunk in chunks.drain(..) {
            if chunk.new_line {
                self.tts.new_line();
            }
            // Сбой одного куска не бросает остальные: голос мог вернуться, а лицо покажет слова.
            result = result.and(self.speak(&chunk.text, delta_index, T::speak_chunk));
        }
        // Буфер возвращаем пустым: выделенная память переиспользуется.
        self.ready = chunks;
        result
    }

    fn speak(
        &mut self,
        chunk: &str,
        delta_index: usize,
        how: fn(&mut T, &str) -> Result<(), VoiceError>,
    ) -> Result<(), VoiceError> {
        if self.state == State::Idle {
            self.tts.begin_for(chunk)?;
            self.state = State::Speaking;
        }
        how(&mut self.tts, chunk)?;
        self.first_chunk_at_delta.get_or_insert(delta_index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FakeTts, TtsCall};

    #[test]
    fn first_chunk_on_delta_completing_sentence() {
        let cancel = CancelToken::new();
        let mut sp = Speaker::new(FakeTts::default());
        for d in ["Привет", ", хозяин", ".", " Как", " дела?"] {
            sp.feed(d, &cancel).unwrap();
        }
        // Точка в конце ждёт следующий символ, поэтому звук идёт с дельты " Как" (3).
        assert_eq!(sp.first_chunk_at_delta(), Some(3));
        assert_eq!(sp.tts().chunks(), ["Привет, хозяин."]);
        assert_eq!(sp.tts().calls[0], TtsCall::Begin);
        sp.finish(&cancel).unwrap();
        assert_eq!(sp.tts().chunks(), ["Привет, хозяин.", "Как дела?"]);
        assert_eq!(sp.tts().calls.last(), Some(&TtsCall::End));
    }

    #[test]
    fn cancel_mid_stream_stops_once() {
        let cancel = CancelToken::new();
        let mut sp = Speaker::new(FakeTts::default());
        sp.feed("Первое предложение. Второе", &cancel).unwrap();
        cancel.cancel();
        sp.feed(" предложение. Третье. ", &cancel).unwrap();
        sp.feed("Ещё.", &cancel).unwrap();
        sp.finish(&cancel).unwrap();
        assert_eq!(sp.tts().stops(), 1);
        assert_eq!(sp.tts().chunks(), ["Первое предложение."]);
        assert_eq!(sp.tts().calls.last(), Some(&TtsCall::Stop));
    }

    #[test]
    fn reset_allows_new_turn() {
        let cancel = CancelToken::new();
        let mut sp = Speaker::new(FakeTts::default());
        cancel.cancel();
        sp.feed("Текст. ", &cancel).unwrap();
        sp.reset();
        let fresh = CancelToken::new();
        sp.feed("Снова. Да", &fresh).unwrap();
        assert_eq!(sp.tts().chunks(), ["Снова."]);
        assert_eq!(sp.first_chunk_at_delta(), Some(0));
    }
}
