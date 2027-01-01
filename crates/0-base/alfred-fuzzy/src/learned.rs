//! Выученные исправления слуха: «как Альфред это услышал» → «что хозяин имел в виду».
//!
//! Хранится только фонетический ключ услышанного и каноническое слово словаря: целые фразы
//! хозяина и его сырой текст сюда не попадают. Ключ считается так же, как везде в слухе
//! ([`phonetic_key`]), поэтому одно исправление покрывает все похожие написания.

use std::collections::HashMap;

use crate::{phonetic_key, verb_words};

/// Наибольшее окно в словах.
const MAX_WINDOW: usize = 3;

/// Таблица исправлений в памяти.
#[derive(Debug, Default)]
pub struct Learned {
    map: HashMap<Box<str>, Box<str>>,
    tmp: String,
}

impl Learned {
    /// Пустая таблица.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Сколько исправлений.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Пуста ли таблица.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Ключ окна слов (склейка ключей слов).
    #[must_use]
    pub fn key_of(words: &[&str]) -> String {
        let mut k = String::new();
        for w in words {
            phonetic_key(w, &mut k);
        }
        k
    }

    /// Запомнить исправление (ключ уже посчитан). Возвращает `true`, если запись новая или изменилась.
    ///
    /// Глагол просьбы не запоминается: «сохрани», однажды принятое за «закрой», закрывало бы всегда.
    pub fn insert(&mut self, key: &str, intended: &str) -> bool {
        if key.is_empty() || intended.is_empty() || verb_words().any(|v| v == intended) {
            return false;
        }
        match self.map.get(key) {
            Some(v) if **v == *intended => false,
            _ => {
                self.map.insert(key.into(), intended.into());
                true
            }
        }
    }

    /// Убрать исправление.
    pub fn remove(&mut self, key: &str) {
        self.map.remove(key);
    }

    /// Применить исправления к фразе: окна 3, 2, 1 слова слева направо. `None`, если менять нечего.
    pub fn apply(&mut self, text: &str) -> Option<String> {
        if self.map.is_empty() {
            return None;
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out = String::new();
        let mut changed = false;
        let mut i = 0;
        while i < words.len() {
            let mut hit: Option<(usize, &str)> = None;
            for used in (1..=MAX_WINDOW.min(words.len() - i)).rev() {
                self.tmp.clear();
                for w in &words[i..i + used] {
                    phonetic_key(w, &mut self.tmp);
                }
                if let Some(to) = self.map.get(self.tmp.as_str()) {
                    hit = Some((used, to));
                    break;
                }
            }
            if !out.is_empty() {
                out.push(' ');
            }
            if let Some((used, to)) = hit {
                out.push_str(to);
                i += used;
                changed = true;
            } else {
                out.push_str(words[i]);
                i += 1;
            }
        }
        changed.then_some(out)
    }
}
