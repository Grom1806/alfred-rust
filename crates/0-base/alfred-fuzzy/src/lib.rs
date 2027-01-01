//! Нечёткий слух Альфреда: распознаватель русской речи пишет «блакнот», «тилиграм», «откой» -
//! здесь такие слова сводятся к команде за микросекунды, без модели и без внешних зависимостей.
//!
//! Путь: слово -> [`phonetic_key`] -> [`Matcher`] (Дамерау-Левенштейн) -> [`Lexicon`] / [`Verbs`].

mod hotwords;
mod key;
mod learned;
mod lexicon;
mod matcher;
mod names;
mod others;
mod spoken;
mod text;
mod verbs;

pub use hotwords::{AMBIGUITY_GAP, Ambiguity, CORRECT_THRESHOLD, Corrected, HotKind, Hotwords};
pub use key::phonetic_key;
pub use learned::Learned;
pub use lexicon::{DEFAULT_MARGIN, DEFAULT_THRESHOLD, Group, Lexicon, Lookup, Match};
pub use matcher::Matcher;
pub use names::{
    begins_with_name, fullest, holds_name, leads_with, same_name, says, telling_words,
};
pub use spoken::spoken;
pub use text::{edge_fold, lower_yo, same_word, tidy};
pub use verbs::{VerbId, Verbs, verb_words};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hot_tests;
