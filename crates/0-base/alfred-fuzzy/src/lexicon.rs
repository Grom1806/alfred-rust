//! Словарь алиасов: слова из потока распознавания -> значение (программа, действие).

use crate::others::is_other_word;
use crate::verbs::worn;
use crate::{Matcher, phonetic_key};

/// Порог похожести по умолчанию.
pub const DEFAULT_THRESHOLD: f32 = 0.72;
/// Запас лучшего над ближайшим соперником с другим значением.
pub const DEFAULT_MARGIN: f32 = 0.08;
/// Наибольшее число слов, склеиваемых в одно окно.
const MAX_WINDOW: usize = 3;
/// Ключи не длиннее этого сравниваются только на точное совпадение: иначе «тг» совпадёт с чем угодно.
const EXACT_ONLY_LEN: usize = 3;

/// Группа алиасов одного значения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group(u32);

/// Найденное значение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match<T> {
    /// Значение, найденное в словаре.
    pub value: T,
    /// Похожесть `0..=1`.
    pub score: f32,
    /// Сколько слов фразы съедено (1..=3).
    pub words_used: usize,
    /// Индекс первого съеденного слова.
    pub start: usize,
}

/// Итог поиска с причиной отказа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lookup<T> {
    /// Подходящего алиаса нет.
    None,
    /// Два разных значения почти одинаково похожи: лучше переспросить.
    Ambiguous,
    /// Уверенное совпадение.
    Found(Match<T>),
}

#[derive(Debug)]
struct Entry {
    key: Box<[char]>,
    group: u32,
}

/// Словарь алиасов со значениями типа `T`.
#[derive(Debug)]
pub struct Lexicon<T: Copy> {
    values: Vec<T>,
    entries: Vec<Entry>,
    threshold: f32,
    margin: f32,
    /// Слова просьб: придуманных слухом звуков в них не бывает.
    requests: bool,
    matcher: Matcher,
    tmp: String,
    keys: Vec<char>,
    spans: Vec<(usize, usize)>,
    joined: Vec<char>,
}

impl<T: Copy> Default for Lexicon<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy> Lexicon<T> {
    /// Пустой словарь с порогом по умолчанию.
    #[must_use]
    pub fn new() -> Self {
        Self {
            values: Vec::new(),
            entries: Vec::new(),
            threshold: DEFAULT_THRESHOLD,
            margin: DEFAULT_MARGIN,
            requests: false,
            matcher: Matcher::new(),
            tmp: String::new(),
            keys: Vec::new(),
            spans: Vec::new(),
            joined: Vec::new(),
        }
    }

    /// Меняет порог похожести (0..=1).
    #[must_use]
    pub const fn with_threshold(mut self, threshold: f32) -> Self {
        self.threshold = threshold;
        self
    }

    /// Меняет требуемый запас над соперником.
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// Словарь слов просьб: «удали», «отмени». Они обычные слова языка, и похожее на них слово
    /// чаще всего другое, поэтому прощаются только потерянные звуки. Названиям программ и
    /// сайтов, которых слух не знает, это не подходит.
    #[must_use]
    pub const fn of_requests(mut self) -> Self {
        self.requests = true;
        self
    }

    /// Число алиасов.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пуст ли словарь.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Новое значение с первым алиасом.
    pub fn add(&mut self, phrase: &str, value: T) -> Group {
        let g = Group(u32::try_from(self.values.len()).unwrap_or(u32::MAX));
        self.values.push(value);
        self.add_alias(g, phrase);
        g
    }

    /// Ещё один алиас того же значения. Многословный алиас хранится склеенным.
    pub fn add_alias(&mut self, group: Group, phrase: &str) {
        let mut key = String::new();
        for w in phrase.split_whitespace() {
            phonetic_key(w, &mut key);
        }
        if !key.is_empty() {
            self.entries.push(Entry {
                key: key.chars().collect(),
                group: group.0,
            });
        }
    }

    /// Значение сразу с набором алиасов.
    pub fn add_all(&mut self, aliases: &[&str], value: T) -> Group {
        let g = Group(u32::try_from(self.values.len()).unwrap_or(u32::MAX));
        self.values.push(value);
        for a in aliases {
            self.add_alias(g, a);
        }
        g
    }

    /// Лучшее уверенное совпадение или `None` (нет совпадения либо неоднозначно).
    pub fn best(&mut self, words: &[&str]) -> Option<Match<T>> {
        match self.lookup(words) {
            Lookup::Found(m) => Some(m),
            Lookup::None | Lookup::Ambiguous => None,
        }
    }

    /// Поиск по окнам в 1..=3 слова (склейка «блок нот», «гугл хром»); при равных
    /// оценках берётся окно длиннее. Склеенное слово («гуглхром») находится как есть.
    pub fn lookup(&mut self, words: &[&str]) -> Lookup<T> {
        self.keys.clear();
        self.spans.clear();
        for w in words {
            let from = self.keys.len();
            self.tmp.clear();
            phonetic_key(w, &mut self.tmp);
            self.keys.extend(self.tmp.chars());
            self.spans.push((from, self.keys.len()));
        }
        let mut best: Option<(f32, u32, usize, usize)> = None; // оценка, группа, слов, старт
        let mut second = 0.0_f32;
        for start in 0..self.spans.len() {
            self.joined.clear();
            for used in 1..=MAX_WINDOW.min(self.spans.len() - start) {
                let (from, to) = self.spans[start + used - 1];
                self.joined.extend_from_slice(&self.keys[from..to]);
                let q = self.joined.as_slice();
                if q.is_empty() || (self.requests && used == 1 && is_other_word(words[start])) {
                    continue;
                }
                for e in &self.entries {
                    let r = &*e.key;
                    if q.len().min(r.len()) <= EXACT_ONLY_LEN && q != r {
                        continue;
                    }
                    let s = self.matcher.score(q, r, self.threshold);
                    if s < self.threshold || (self.requests && !worn(q, r)) {
                        continue;
                    }
                    match &mut best {
                        None => best = Some((s, e.group, used, start)),
                        Some(b) if b.1 == e.group => {
                            if s > b.0 || (s - b.0).abs() < f32::EPSILON && used > b.2 {
                                *b = (s, e.group, used, start);
                            }
                        }
                        Some(b) => {
                            if s > b.0 {
                                second = second.max(b.0);
                                *b = (s, e.group, used, start);
                            } else {
                                second = second.max(s);
                            }
                        }
                    }
                }
            }
        }
        let Some((score, group, words_used, start)) = best else {
            return Lookup::None;
        };
        if score - second < self.margin {
            return Lookup::Ambiguous;
        }
        match self.values.get(group as usize) {
            Some(&value) => Lookup::Found(Match {
                value,
                score,
                words_used,
                start,
            }),
            None => Lookup::None,
        }
    }
}
