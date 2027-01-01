//! «Повтори», «что ты сказал», «не расслышал»: последний ответ звучит ещё раз слово в слово, без
//! мозга и сразу.

use std::cell::Cell;

/// Сказанное вслух последними ходами. Живёт только в памяти.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// Последний ход.
    turn: String,
    /// Последний ход до него, который что-то сказал.
    before: String,
    /// В последнем ходе что-то сделано: «повтори» тогда может быть и о деле.
    did: Cell<bool>,
}

/// Спрашивают о словах, и только о них.
const WORDS: [&str; 24] = [
    "повтори ответ",
    "повтори вопрос",
    "повтори что ты сказал",
    "повтори что сказал",
    "повтори что ты говорил",
    "повтори последнее",
    "повтори свои слова",
    "что ты сказал",
    "что ты сейчас сказал",
    "что ты только что сказал",
    "что ты спросил",
    "как ты сказал",
    "скажи еще раз",
    "еще раз скажи",
    "не расслышал",
    "я не расслышал",
    "я тебя не расслышал",
    "не расслышал повтори",
    "я не расслышал повтори",
    "не услышал",
    "я не услышал",
    "я тебя не услышал",
    "не услышал повтори",
    "я не услышал повтори",
];

/// Может быть и о словах, и о деле.
const EITHER: [&str; 3] = ["повтори", "повторить", "повтори еще раз"];

/// Слова вокруг просьбы, которые её не меняют.
const AROUND: [&str; 9] = [
    "альфред",
    "alfred",
    "а",
    "ну",
    "эй",
    "прости",
    "извини",
    "пожалуйста",
    "можешь",
];

impl Said {
    /// Начался новый ход.
    pub(crate) fn next(&mut self) {
        if !self.turn.is_empty() {
            self.before = std::mem::take(&mut self.turn);
        }
        self.did.set(false);
    }

    /// Прозвучало в этом ходе.
    pub(crate) fn add(&mut self, text: &str) {
        if !self.turn.is_empty() {
            self.turn.push('\n');
        }
        self.turn.push_str(text);
    }

    /// Прозвучало продолжение той же фразы.
    #[cfg(feature = "brain")]
    pub(crate) fn join(&mut self, text: &str) {
        self.turn.push_str(text);
    }

    /// Сколько уже прозвучало и как вернуться сюда: служебную реплику повторять не просят.
    pub(crate) const fn len(&self) -> usize {
        self.turn.len()
    }

    pub(crate) fn cut(&mut self, len: usize) {
        self.turn.truncate(len);
    }

    /// В этом ходе сделано дело.
    pub(crate) fn acted(&self) {
        self.did.set(true);
    }

    /// Последнее, что прозвучало.
    pub(crate) fn last(&self) -> Option<&str> {
        let last = if self.turn.is_empty() {
            &self.before
        } else {
            &self.turn
        };
        (!last.is_empty()).then_some(last.as_str())
    }

    /// Что сказать ещё раз. `None`: просят о другом или повторять нечего.
    pub(crate) fn again(&self, text: &str) -> Option<&str> {
        let text = text.to_lowercase().replace('ё', "е");
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !AROUND.contains(w))
            .collect();
        let asks = words.join(" ");
        let words = WORDS.contains(&asks.as_str());
        if !words && (self.did.get() || !EITHER.contains(&asks.as_str())) {
            return None;
        }
        // Последний ход промолчал: о словах спрашивают те, что были до него, а о деле ничего.
        self.last().filter(|_| words || !self.turn.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::Said;

    #[test]
    fn the_last_answer_is_said_again_and_a_deed_is_not() {
        let mut said = Said::default();
        assert_eq!(said.again("повтори"), None);
        said.next();
        said.add("Сейчас 14:35.");
        for asks in [
            "Повтори, пожалуйста.",
            "Альфред, а что ты сказал?",
            "прости, не расслышал",
        ] {
            assert_eq!(said.again(asks), Some("Сейчас 14:35."), "{asks}");
        }
        for other in ["повтори рассказ про китов", "что сказал учитель", "не то"]
        {
            assert_eq!(said.again(other), None, "{other}");
        }
        // «Повтори» после дела может значить «сделай ещё раз», а слова «что ты сказал» нет.
        said.next();
        said.acted();
        assert_eq!(said.again("повтори"), None);
        assert_eq!(said.again("что ты сказал"), Some("Сейчас 14:35."));
        said.add("Громкость 40.");
        assert_eq!(said.again("повтори"), None);
        assert_eq!(said.again("что ты сказал"), Some("Громкость 40."));
    }
}
