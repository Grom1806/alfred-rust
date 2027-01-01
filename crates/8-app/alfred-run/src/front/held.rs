//! Речь, пока хозяин ещё говорит: мозг уже делает начало его фразы, но перебивать его ответом нельзя.

use alfred_ear::Recognizer;
use alfred_turn::CancelToken;
use alfred_voice::Tts;

use super::Front;
use crate::listen::{Begun, lock};
use crate::repeat::Said;

/// Сказанное раньше, чем хозяин договорил.
#[derive(Debug, Default)]
pub(super) struct Held {
    /// Прозвучит после его слов.
    pub(super) said: Said,
    /// Он договорил и ждёт: ход уже идёт как обычный.
    over: bool,
}

impl<R: Recognizer, T: Tts> Front<R, T> {
    /// Мозг берётся за `begun`: дальше его слова копятся, а не звучат, и слух сам бросит начатое, если
    /// хозяин передумает.
    pub(crate) fn hold_words(&mut self, begun: Begun) {
        self.held = Some(Held::default());
        lock(&self.ears).begun = Some(begun);
    }

    /// Начало сделано, слова снова звучат сразу. Возвращает накопленное и то, начался ли уже ход.
    pub(crate) fn take_held(&mut self) -> (String, bool) {
        lock(&self.ears).begun = None;
        let held = self.held.take().unwrap_or_default();
        (held.said.last().unwrap_or_default().to_owned(), held.over)
    }

    /// Хозяин договорил, а начало его фразы ещё делается: дальше его ждут, как в обычном ходе, и новая
    /// просьба по имени перебивает.
    pub(super) fn owner_waits(&mut self) {
        if self.held.is_some() {
            self.begin_turn();
        }
        if let Some(held) = self.held.as_mut() {
            held.over = true;
        }
    }

    /// Дать знать, что дело ещё идёт. Пока хозяин говорит сам, он этого не ждёт.
    pub(crate) fn say_still(&mut self, text: &str, cancel: &CancelToken) {
        let held = self.held.take();
        if held.as_ref().is_none_or(|h| h.over) {
            self.say_stock(text, cancel);
        }
        self.held = held;
    }
}
