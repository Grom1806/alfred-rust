//! Дела в окнах Альфреда по слову: нажать, отметить, дописать, пустить таймер, подвинуть само окно. Что
//! из этого можно и что вышло, говорит само окно.

use std::time::Duration;

use alfred_domain::Pane as Named;
use alfred_turn::{InWindow, Shown, Unclear};

use super::Panes;
use super::line::{Deeds, Did, Pane};
use super::news::{Hearing, Pressed};
use super::room::Order;
use super::secret::Secret;

impl Panes {
    /// Сделать дела и вернуть, что сменилось. Закрытое окно сначала показываем: иначе хозяин не увидит,
    /// что вышло.
    pub(super) fn act(&self, named: &Named, deeds: &str, within: Duration) -> Shown {
        let deeds = match Deeds::read(deeds) {
            Ok(deeds) => deeds,
            Err(at) => return Shown::Unclear(Unclear::Form(at)),
        };
        let Some(pane) = self.named(named) else {
            return Shown::NotFound;
        };
        let Some(line) = deeds.line(&pane) else {
            return Shown::NotFound;
        };
        let was_open = self.is_open(&pane);
        let mut answers = self.hear(Some(pane.clone()), within);
        if !was_open && let Err(why) = self.show_first(&pane, &mut answers) {
            return why;
        }
        self.ask(Order::Do(pane, line));
        for answer in answers {
            match answer {
                Pressed::Did(did) => return Shown::Did(self.told(did, was_open)),
                // Закрыли, пока просили, или процесс упал: сделано ли что-нибудь, неизвестно.
                Pressed::Closed(_) | Pressed::Failed(..) => return Shown::Failed,
                _ => {}
            }
        }
        Shown::Silent
    }

    fn show_first(&self, pane: &Pane, answers: &mut Hearing<'_>) -> Result<(), Shown> {
        if !self.ask_to_show(pane) {
            return Err(Shown::Failed);
        }
        let shown = answers.find_map(|answer| match answer {
            Pressed::Opened(_) => Some(Ok(())),
            Pressed::Failed(..) => Some(Err(Shown::Failed)),
            _ => None,
        });
        shown.unwrap_or(Err(Shown::Silent))
    }

    fn told(&self, did: Did, was_open: bool) -> InWindow {
        let words = |all: Vec<Secret>| all.iter().map(|word| word.text().into()).collect();
        InWindow {
            name: did.pane.own_name(),
            // Закрытое окно сменилось уже тем, что появилось на экране.
            changed: did.changed || !was_open && did.missed.is_empty(),
            now: self.heard.news().own.brief(&did.pane).into(),
            missed: words(did.missed),
            asks: words(did.asks),
            handed: false,
        }
    }
}
