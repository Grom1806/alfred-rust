//! Глаголы команд с падежами и ошибками распознавания.

use crate::others::is_other_word;
use crate::{Matcher, phonetic_key};

/// Номер глагола команды.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerbId(pub u8);

impl VerbId {
    /// Открыть, запустить, включить.
    pub const OPEN: Self = Self(0);
    /// Закрыть, выключить, убрать.
    pub const CLOSE: Self = Self(1);
    /// Свернуть.
    pub const MINIMIZE: Self = Self(2);
    /// Развернуть.
    pub const MAXIMIZE: Self = Self(3);
    /// Переключиться, показать, перейти.
    pub const SWITCH: Self = Self(4);
    /// Стоп, хватит, стой.
    pub const STOP: Self = Self(5);
    /// Нажать, кликнуть.
    pub const PRESS: Self = Self(6);
    /// Напечатать, ввести, написать текст.
    pub const TYPE: Self = Self(7);
}

const THRESHOLD: f32 = 0.75;
const MARGIN: f32 = 0.08;

const TABLE: &[(VerbId, &[&str])] = &[
    (
        VerbId::OPEN,
        &[
            "открой",
            "открою",
            "откройте",
            "открыть",
            "открывай",
            "откройка",
            "запусти",
            "запустить",
            "запускай",
            "включи",
            "включить",
        ],
    ),
    (
        VerbId::CLOSE,
        &[
            "закрой",
            "закройте",
            "закрыть",
            "закрывай",
            "выключи",
            "выключить",
            "убери",
            "убрать",
        ],
    ),
    (VerbId::MINIMIZE, &["сверни", "свернуть", "сворачивай"]),
    (
        VerbId::MAXIMIZE,
        &["разверни", "развернуть", "разворачивай"],
    ),
    (
        VerbId::SWITCH,
        &[
            "переключись",
            "переключи",
            "покажи",
            "показать",
            "перейди",
            "перейти",
        ],
    ),
    (VerbId::STOP, &["стоп", "хватит", "стой"]),
    (
        VerbId::PRESS,
        &[
            "нажми",
            "нажмите",
            "нажать",
            "нажимай",
            "кликни",
            "кликнуть",
            "жми",
            "жмите",
            "click",
            "press",
        ],
    ),
    (
        VerbId::TYPE,
        &[
            "напечатай",
            "напечатайте",
            "напечатать",
            "введи",
            "введите",
            "ввести",
            "напиши",
            "напишите",
            "написать",
        ],
    ),
];

/// Все формы глаголов команд (для словаря горячих слов): без номеров, по порядку таблицы.
pub fn verb_words() -> impl Iterator<Item = &'static str> {
    TABLE.iter().flat_map(|(_, forms)| forms.iter().copied())
}

/// Гласный звук фонетического ключа.
const fn is_vowel(c: char) -> bool {
    matches!(c, 'а' | 'и' | 'у')
}

/// Мог ли слух так испортить слово просьбы. Плохая дикция и шум теряют и смазывают звуки, но
/// новых не придумывают: в «сохрани» есть «н», которого нет в «закрой», значит, сказано другое.
pub(crate) fn worn(heard: &[char], word: &[char]) -> bool {
    let mut left = word.iter().filter(|c| !is_vowel(**c));
    heard.len() <= word.len()
        && heard.first() == word.first()
        && heard
            .iter()
            .filter(|c| !is_vowel(**c))
            .all(|h| left.any(|w| w == h))
}

/// Распознаватель глаголов: фонетический ключ слова против таблицы форм.
#[derive(Debug)]
pub struct Verbs {
    entries: Vec<(Box<[char]>, VerbId)>,
    matcher: Matcher,
    tmp: String,
    heard: Vec<char>,
}

impl Default for Verbs {
    fn default() -> Self {
        Self::new()
    }
}

impl Verbs {
    /// Таблица глаголов по умолчанию.
    #[must_use]
    pub fn new() -> Self {
        let mut v = Self {
            entries: Vec::new(),
            matcher: Matcher::new(),
            tmp: String::new(),
            heard: Vec::new(),
        };
        for (id, forms) in TABLE {
            for f in *forms {
                v.add(f, *id);
            }
        }
        v
    }

    /// Добавляет форму глагола.
    pub fn add(&mut self, form: &str, id: VerbId) {
        let mut key = String::new();
        phonetic_key(form, &mut key);
        if !key.is_empty() {
            self.entries.push((key.chars().collect(), id));
        }
    }

    /// Глагол и уверенность, если слово похоже на одну из форм достаточно и однозначно.
    pub fn verb(&mut self, word: &str) -> Option<(VerbId, f32)> {
        if is_other_word(word) {
            return None;
        }
        self.tmp.clear();
        phonetic_key(word, &mut self.tmp);
        self.heard.clear();
        self.heard.extend(self.tmp.chars());
        if self.heard.len() < 2 {
            return None;
        }
        let mut best: Option<(VerbId, f32)> = None;
        let mut second = 0.0_f32;
        for (key, id) in &self.entries {
            if self.heard.len().min(key.len()) <= 3 && self.heard.as_slice() != &**key {
                continue;
            }
            // Глаголы без «обрезанного» начала: «закат» не должно тянуться к «закрой».
            let s = self.matcher.score(&self.heard, key, THRESHOLD);
            if s < THRESHOLD || !worn(&self.heard, key) {
                continue;
            }
            match &mut best {
                None => best = Some((*id, s)),
                Some(b) if b.0 == *id => b.1 = b.1.max(s),
                Some(b) if s > b.1 => {
                    second = second.max(b.1);
                    *b = (*id, s);
                }
                Some(_) => second = second.max(s),
            }
        }
        best.filter(|b| b.1 - second >= MARGIN)
    }
}
