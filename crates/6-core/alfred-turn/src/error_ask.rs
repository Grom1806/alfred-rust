//! «Что это за ошибка?»: известный код объясняет код сразу, без мозга. Остальное мозг объяснит по
//! окну ошибки (`TurnEngine::screen_context_for`). «Почему закрылась игра?» отвечает журнал Windows.

use alfred_desktop::Desktop;
use alfred_domain::TurnEvent;
use alfred_exec::{Clock, FrontError, IntentLog};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Готовое объяснение ошибки. `None`: спросили о другом или объяснять мозгу.
    pub(crate) fn error_question(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        if !input.origin.speaks_for_owner() {
            return None;
        }
        let crash = self.exec.crash_told(input.text, self.parser.catalog());
        let text = match crash {
            Some(text) => text,
            None => match self.exec.front_error(input.text) {
                Some(FrontError::Told(text)) => text,
                _ => return None,
            },
        };
        let turn = self.ids.turn();
        Some(TurnReply {
            text,
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        })
    }
}
