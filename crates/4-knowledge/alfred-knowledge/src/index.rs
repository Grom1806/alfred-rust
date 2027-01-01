//! Указатель слов в памяти: слово → знания. Точное слово находится по дереву, форма слова по
//! общему началу, опечатка только среди слов с той же первой буквой.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;

use crate::words::{PREFIX, TYPO, close, common, split};

/// Номер знания в банке.
pub(crate) type Slot = u32;

/// Насколько слово запроса совпало со словом карточки.
const EXACT: f32 = 1.0;
const FORM: f32 = 0.8;
const NEAR: f32 = 0.5;

/// Указатель слов.
#[derive(Debug, Default)]
pub(crate) struct Index {
    terms: BTreeMap<Box<str>, Vec<Slot>>,
    docs: usize,
}

impl Index {
    /// Добавить знание со словами карточки.
    pub(crate) fn add(&mut self, slot: Slot, words: &str) {
        let mut any = false;
        for w in split(words) {
            any = true;
            let list = self.terms.entry(w.into()).or_default();
            // Повтор слова в карточке веса не прибавляет.
            if list.last() != Some(&slot) && !list.contains(&slot) {
                list.push(slot);
            }
        }
        self.docs += usize::from(any);
    }

    /// Убрать знание; `words` те же, с которыми добавляли.
    pub(crate) fn remove(&mut self, slot: Slot, words: &str) {
        let mut any = false;
        for w in split(words) {
            any = true;
            if let Some(list) = self.terms.get_mut(w.as_str()) {
                list.retain(|s| *s != slot);
                if list.is_empty() {
                    self.terms.remove(w.as_str());
                }
            }
        }
        self.docs -= usize::from(any && self.docs > 0);
    }

    /// Разных слов.
    pub(crate) fn len(&self) -> usize {
        self.terms.len()
    }

    /// Оценки знаний, где нашлось хоть одно слово запроса. `keep` отсеивает чужие знания до счёта.
    pub(crate) fn score(&self, text: &str, keep: impl Fn(Slot) -> bool) -> HashMap<Slot, f32> {
        let mut total: HashMap<Slot, f32> = HashMap::new();
        let mut seen: Vec<String> = Vec::new();
        for word in split(text) {
            if seen.contains(&word) {
                continue;
            }
            // Лучшее совпадение слова на знание: «фигура» и «фигуры» в одной карточке не вдвое.
            let mut best: HashMap<Slot, f32> = HashMap::new();
            for (quality, slots) in self.matches(&word, &keep) {
                let gain = quality * self.rarity(slots.len());
                for slot in slots.iter().filter(|s| keep(**s)) {
                    let was = best.entry(*slot).or_default();
                    *was = was.max(gain);
                }
            }
            for (slot, gain) in best {
                *total.entry(slot).or_default() += gain;
            }
            seen.push(word);
        }
        total
    }

    /// Слова указателя, подходящие слову запроса. Опечатки ищутся, только если среди нужных знаний
    /// нет ничего лучше: слово чужой программы своего не заслоняет.
    fn matches<'a>(&'a self, word: &str, keep: &impl Fn(Slot) -> bool) -> Vec<(f32, &'a [Slot])> {
        let mut found: Vec<(f32, &[Slot])> = Vec::new();
        if let Some(list) = self.terms.get(word) {
            found.push((EXACT, list));
        }
        let chars: Vec<char> = word.chars().collect();
        // У слова с цифрой форм нет: «слайд12» и «слайд13» это разное.
        if chars.len() < PREFIX || chars.iter().any(char::is_ascii_digit) {
            return found;
        }
        let start = |n: usize| {
            word.char_indices()
                .nth(n)
                .map_or(word, |(at, _)| &word[..at])
        };
        let forms = self.from(start(PREFIX)).filter(|(term, _)| {
            // Окончания разные, начало общее: «жирный» и основа «жирн».
            let shared = common(term, word);
            let (short, long) = (
                term.chars().count().min(chars.len()),
                term.chars().count().max(chars.len()),
            );
            *term != word && shared + 2 >= short && shared * 3 >= long * 2
        });
        found.extend(forms.map(|(_, list)| (FORM, list)));
        let own = found.iter().any(|(_, list)| list.iter().any(|s| keep(*s)));
        if own || chars.len() < TYPO {
            return found;
        }
        let near = self
            .from(start(1))
            .filter(|(term, _)| close(&chars, &term.chars().collect::<Vec<_>>()));
        found.extend(near.map(|(_, list)| (NEAR, list)));
        found
    }

    /// Слова, начинающиеся с `start`.
    fn from<'a, 'b>(
        &'a self,
        start: &'b str,
    ) -> impl Iterator<Item = (&'a str, &'a [Slot])> + use<'a, 'b> {
        self.terms
            .range::<str, _>((Bound::Included(start), Bound::Unbounded))
            .take_while(move |(t, _)| t.starts_with(start))
            .map(|(t, list)| (&**t, list.as_slice()))
    }

    /// Редкое слово говорит о знании больше частого.
    #[allow(clippy::cast_precision_loss)]
    fn rarity(&self, found: usize) -> f32 {
        (1.0 + self.docs as f32 / found.max(1) as f32).ln()
    }
}
