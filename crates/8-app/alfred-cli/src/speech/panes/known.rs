//! «Мои данные»: что в этом окне видно сейчас. Процесс окон может упасть, и новый должен показать
//! то же самое, а не то, с чем окно открыли.

use super::line;
use super::secret::Secret;

/// Чем кончилось «запомни» или «забудь».
pub(super) enum Answer {
    Kept(String),
    Gone(String),
    Refused(String, String),
}

/// Что видно в «Моих данных».
#[derive(Default)]
pub(super) struct Known {
    kept: Vec<(String, Secret)>,
    unread: Vec<String>,
    /// Вписано хозяином и ещё не записано.
    typed: Vec<(String, Secret)>,
}

impl Known {
    pub(super) const fn new(kept: Vec<(String, Secret)>, unread: Vec<String>) -> Self {
        Self {
            kept,
            unread,
            typed: Vec::new(),
        }
    }

    pub(super) fn line(&self) -> Secret {
        line::mine(&self.kept, &self.unread)
    }

    pub(super) fn typed(&mut self, part: &str, text: &Secret) {
        self.typed.retain(|(other, _)| other != part);
        self.typed.push((part.to_owned(), Secret::new(text.text())));
    }

    pub(super) fn answered(&mut self, answer: &Answer) {
        let (Answer::Kept(part) | Answer::Gone(part) | Answer::Refused(part, _)) = answer;
        let typed = self.typed.extract_if(.., |(other, _)| other == part).last();
        if matches!(answer, Answer::Refused(..)) {
            return;
        }
        self.unread.retain(|other| other != part);
        if matches!(answer, Answer::Gone(_)) || typed.is_some() {
            self.kept.retain(|(other, _)| other != part);
        }
        if matches!(answer, Answer::Kept(_)) {
            self.kept.extend(typed);
        }
    }
}
