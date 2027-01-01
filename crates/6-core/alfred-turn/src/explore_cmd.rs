//! «Изучи блокнот»: хозяин просит выучить интерфейс программы. Меню раскрываются в фоне, ответ
//! сразу; сам обход и его правила — в `alfred-app-maps` и `alfred-desktop`.

use alfred_desktop::Desktop;
use alfred_domain::TurnEvent;
use alfred_exec::{Clock, ExploreStart, IntentLog};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};

/// Слова после «изучи»: `изучи программу блокнот` -> `блокнот`.
fn words_after_study(text: &str) -> Option<String> {
    let low = text.trim().trim_end_matches(['?', '.', '!']).to_lowercase();
    let rest = ["изучи ", "изучай ", "изучи-ка "]
        .iter()
        .find_map(|p| low.strip_prefix(p))?
        .trim();
    let rest = ["программу ", "приложение ", "интерфейс "]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
        .unwrap_or(rest)
        .trim();
    (!rest.is_empty()).then(|| rest.to_owned())
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// «Изучи <программа>»: начать изучение в фоне и ответить сразу. `None` — это не она.
    pub(crate) fn explore_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        if !input.origin.speaks_for_owner() {
            return None;
        }
        let words = words_after_study(input.text)?;
        // «Изучи тему» это не программа: такую просьбу понимает мозг.
        let app = self.app_by_words(&words)?;
        let text = match self.exec.start_explore(&app) {
            ExploreStart::Started => format!(
                "Изучаю {words}: до десяти секунд, не трогайте мышь и клавиатуру. \
                     Потом буду находить любой пункт сразу."
            ),
            ExploreStart::Busy => "Уже изучаю другую программу, подождите.".to_owned(),
            ExploreStart::NotRunning => format!("{words} не открыта: откройте и повторите."),
            ExploreStart::Ambiguous => {
                "Окон несколько: выведите нужное вперёд и повторите.".to_owned()
            }
            ExploreStart::Closed => format!(
                "{words} открыта с правами администратора, её окно мне не прочитать. \
                     Откройте её обычным образом и повторите."
            ),
            ExploreStart::Unavailable => "Изучение программ здесь не подключено.".to_owned(),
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

#[cfg(test)]
mod tests {
    use super::words_after_study;

    #[test]
    fn only_the_imperative_study_phrase_counts() {
        assert_eq!(
            words_after_study("Изучи блокнот").as_deref(),
            Some("блокнот")
        );
        assert_eq!(
            words_after_study("изучи программу фотошоп!").as_deref(),
            Some("фотошоп")
        );
        assert_eq!(words_after_study("изучи"), None);
        assert_eq!(words_after_study("я изучил блокнот"), None);
        assert_eq!(words_after_study("открой блокнот"), None);
    }
}
