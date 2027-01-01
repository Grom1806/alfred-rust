//! Токенизация и простое отбрасывание русских окончаний, плюс «документ» для поиска.

/// Окончания, длинные раньше коротких; основа после отсечения не короче трёх букв.
const SUFFIXES: [&str; 19] = [
    "ами", "ями", "ого", "ему", "ой", "ей", "ах", "ях", "ов", "ев", "ом", "ем", "ы", "и", "а", "я",
    "е", "у", "ю",
];

/// Минимальная длина основы после отсечения окончания.
const MIN_STEM: usize = 3;

/// Служебные слова, которые не помогают поиску.
const STOP: [&str; 24] = [
    "и", "в", "во", "на", "с", "со", "к", "по", "не", "что", "это", "я", "мы", "ты", "он", "она",
    "а", "но", "или", "же", "бы", "мой", "моя", "мое",
];

fn is_cyrillic(c: char) -> bool {
    ('а'..='я').contains(&c) || c == 'ё'
}

/// Нормализация слова: нижний регистр, `ё → е`.
use alfred_fuzzy::lower_yo as normalize;

/// Основа русского слова (латиница и числа остаются как есть).
#[must_use]
pub fn stem(word: &str) -> String {
    let mut w = normalize(word);
    if !w.chars().any(is_cyrillic) {
        return w;
    }
    let len = w.chars().count();
    for suf in SUFFIXES {
        if w.ends_with(suf) && len - suf.chars().count() >= MIN_STEM {
            w.truncate(w.len() - suf.len());
            break;
        }
    }
    w
}

/// Основы всех значимых слов текста в порядке появления.
#[must_use]
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter_map(|w| {
            let n = normalize(w);
            if STOP.contains(&n.as_str())
                || (n.chars().count() < 2 && !n.chars().any(char::is_numeric))
            {
                None
            } else {
                Some(stem(&n))
            }
        })
        .collect()
}

/// Есть ли в `text` все значимые слова `query`: по этому же правилу забываются факты.
#[must_use]
pub fn mentions(text: &str, query: &str) -> bool {
    Doc::new(text).contains_all(&Doc::new(query))
}

/// Меньше этого слов в факте («код», «любит чай») бывает в любой просьбе.
const FACT_WORDS: usize = 3;

/// Повторяет ли `text` весь факт `fact`, а не одно общее с ним слово.
#[must_use]
pub fn restates(text: &str, fact: &str) -> bool {
    let fact = Doc::new(fact);
    fact.term_count() >= FACT_WORDS && Doc::new(text).contains_all(&fact)
}

/// Проиндексированный текст: отсортированные основы с частотой и общая длина.
#[derive(Clone, Default)]
pub(crate) struct Doc {
    terms: Vec<(Box<str>, u16)>,
    len: u32,
}

impl Doc {
    pub(crate) fn new(text: &str) -> Self {
        let mut all = tokens(text);
        all.sort_unstable();
        let mut terms: Vec<(Box<str>, u16)> = Vec::with_capacity(all.len());
        let mut len = 0u32;
        for t in all {
            len += 1;
            match terms.last_mut() {
                Some((last, n)) if **last == *t => *n = n.saturating_add(1),
                _ => terms.push((t.into_boxed_str(), 1)),
            }
        }
        Self { terms, len }
    }

    /// Сколько раз основа встречается в тексте.
    pub(crate) fn tf(&self, term: &str) -> u16 {
        self.terms
            .binary_search_by(|(t, _)| (**t).cmp(term))
            .map_or(0, |i| self.terms[i].1)
    }

    pub(crate) fn len(&self) -> u32 {
        self.len
    }

    pub(crate) fn terms(&self) -> impl Iterator<Item = &str> {
        self.terms.iter().map(|(t, _)| &**t)
    }

    pub(crate) fn term_count(&self) -> usize {
        self.terms.len()
    }

    /// Есть ли в тексте все основы `other`.
    pub(crate) fn contains_all(&self, other: &Doc) -> bool {
        other.term_count() > 0 && other.terms().all(|t| self.tf(t) > 0)
    }

    /// Число общих основ.
    pub(crate) fn common(&self, other: &Doc) -> usize {
        self.terms().filter(|t| other.tf(t) > 0).count()
    }

    /// Жаккар по основам.
    pub(crate) fn jaccard(&self, other: &Doc) -> f32 {
        let inter = self.common(other);
        let union = self.term_count() + other.term_count() - inter;
        ratio(inter, union)
    }
}

/// Входят ли значимые слова одного текста в другой по порядку.
pub(crate) fn extends(a: &str, b: &str) -> bool {
    let (a, b) = (tokens(a), tokens(b));
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut rest = long.iter();
    short.iter().all(|w| rest.any(|x| x == w))
}

/// Сказано ли «не»: поиску это слово не помогает, а смысл факта меняет.
pub(crate) fn negated(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(normalize(w).as_str(), "не" | "not"))
}

#[allow(clippy::cast_precision_loss)]
fn ratio(a: usize, b: usize) -> f32 {
    if b == 0 { 0.0 } else { a as f32 / b as f32 }
}
