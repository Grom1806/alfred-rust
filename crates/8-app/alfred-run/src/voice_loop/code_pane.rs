//! Окно вопроса о коде из почты: показать вместе с вопросом, убрать вместе с ним, принять нажатие.

use std::sync::mpsc::Receiver;
use std::time::Instant;

use alfred_desktop::Desktop;
use alfred_ear::Recognizer;
use alfred_turn::{Clock, CodeCard, CodeClick, IntentLog};
use alfred_voice::Tts;

use super::VoiceLoop;
use crate::AudioFrame;

/// Отдаёт код строки с этим номером тому, кто его рисует.
pub type CodeOf<'a> = dyn FnMut(usize, &mut dyn FnMut(&str)) + 'a;

/// Окно с кодом. Спрашивают его на каждом кадре, поэтому ждать в нём нельзя.
pub trait CodePane: Send {
    /// Показать вопрос вместо прежнего. Код из `code_of` только нарисовать: не хранить и не
    /// писать в журнал.
    fn show(&mut self, card: &CodeCard, code_of: &mut CodeOf<'_>);
    /// Вопроса больше нет.
    fn hide(&mut self);
    /// Что хозяин нажал. Окно, которое не открылось или упало, это не ответ: вопрос ждёт голоса.
    fn clicked(&mut self) -> Option<CodeClick>;
}

/// Подключённое окно и вопрос, который оно показывает.
pub(super) struct CodeWindow {
    pane: Box<dyn CodePane>,
    shown: Option<Instant>,
}

impl CodeWindow {
    pub(super) fn new(pane: impl CodePane + 'static) -> Self {
        Self {
            pane: Box::new(pane),
            shown: None,
        }
    }
}

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Привести окно к вопросу движка: новый показать, снятый и просроченный убрать.
    pub(super) fn tend_code(&mut self) {
        let Some(window) = self.code_window.as_mut() else {
            return;
        };
        let card = self.engine.code_card();
        let until = card.as_ref().map(|card| card.until);
        if until == window.shown {
            return;
        }
        window.shown = until;
        let engine = &self.engine;
        match card {
            Some(card) => window.pane.show(&card, &mut |row, draw| {
                engine.show_code(row, |code| draw(code));
            }),
            None => window.pane.hide(),
        }
    }

    /// Нажатое в окне. Сначала сверка с вопросом: нажатие на просроченном она выбросит вместе с ним.
    pub(super) fn hear_code(&mut self, rx: &mut Receiver<AudioFrame>) {
        self.tend_code();
        let Some(window) = self.code_window.as_mut() else {
            return;
        };
        let Some(click) = window.pane.clicked() else {
            return;
        };
        // Ответ дан, и дочитывать вопрос незачем.
        self.front.pressed();
        if click == CodeClick::Close {
            // Хозяин сам закрыл окно и видит это: слова лишние.
            drop(self.engine.code_click(click));
        } else {
            self.beside(rx, |s| {
                s.front.begin_turn();
                let cancel = s.front.cancel.clone();
                let reply = s.engine.code_click(click);
                s.forward(&reply.events);
                s.front.say(&reply.text, &cancel);
                s.front.finish_speech(&cancel);
                s.front.end_turn();
            });
            self.hearing.after_turn("", true);
        }
        self.tend_code();
    }
}
