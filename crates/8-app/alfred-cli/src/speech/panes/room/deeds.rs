//! Вид и дела уже открытого окна: что из этого просили, что ответил процесс и что с просьбой, если его
//! больше нет.

use std::mem;
use std::sync::Arc;

use super::super::line::{self, Did, Pane};
use super::super::news::Pressed;
use super::super::secret::Secret;
use super::{Ask, Asked, Line, NOT_SO, Room, Sight};

impl Ask {
    fn acts_in(&self, pane: &Pane) -> bool {
        matches!(self, Self::Do(asked) if asked.is(pane))
    }
}

impl Room {
    pub(super) fn look(&mut self, pane: Pane, line: Secret) {
        let text = Arc::new(line);
        let ask = Some(Ask::Look(pane, Arc::clone(&text)));
        self.queue.push_back(Line { text, ask });
    }

    /// Окна уже нет: просивший узнаёт об этом сразу.
    pub(super) fn act(&mut self, pane: Pane, line: Secret) {
        if self.find(&pane).is_none() {
            return self.pressed.push(Pressed::Closed(pane));
        }
        self.queue.push_back(Line {
            text: Arc::new(line),
            ask: Some(Ask::Do(pane)),
        });
    }

    /// Звонок погашен: карточка уходит, а таймеры своих окон успокаиваются.
    pub(super) fn hushed(&mut self) {
        if self.find(&Pane::Ring).is_some() {
            self.close(Some(&Pane::Ring));
        } else if self.windows.iter().any(|w| w.sight == Sight::Shown) {
            self.tell(line::close(&Pane::Ring));
        }
    }

    pub(super) fn dressed(&mut self, pane: Pane) {
        self.useful = true;
        self.answered(|ask| matches!(ask, Ask::Look(asked, _) if asked.is(&pane)));
        self.pressed.push(Pressed::Dressed(pane));
    }

    pub(super) fn did(&mut self, did: Did) {
        self.answered(|ask| ask.acts_in(&did.pane));
        self.pressed.push(Pressed::Did(did));
    }

    /// Процесс ответил на первую из таких просьб: отвечает он по порядку.
    fn answered(&mut self, is_it: impl Fn(&Ask) -> bool) {
        if let Some(at) = self.asked.iter().position(|(ask, _)| is_it(ask)) {
            self.asked.remove(at);
        }
    }

    /// Окно закрыто, и дел в нём уже не будет. О показанном скажут и так, а об остальных некому.
    pub(super) fn undone(&mut self, pane: &Pane) {
        let all = self.asked.len();
        self.asked.retain(|(ask, _)| !ask.acts_in(pane));
        let is_shown = self
            .find(pane)
            .is_some_and(|window| window.sight == Sight::Shown);
        if self.asked.len() < all && !is_shown {
            self.pressed.push(Pressed::Closed(pane.clone()));
        }
    }

    pub(super) fn entered(&mut self, pane: Option<Pane>) {
        self.is_inside = pane.is_some();
        self.pressed.push(Pressed::Front(pane));
    }

    /// Процесса больше нет. Успел ли он сделать, о чём просили, неизвестно, и новому этого не
    /// повторяют: второе «плюс минута» хуже честного отказа.
    pub(super) fn lose(&mut self, asked: &mut Asked) {
        if mem::take(&mut self.is_inside) {
            self.pressed.push(Pressed::Front(None));
        }
        asked.retain(|(ask, _)| {
            let Ask::Do(pane) = ask else {
                return true;
            };
            self.pressed
                .push(Pressed::Failed(Some(pane.clone()), NOT_SO));
            false
        });
    }
}
