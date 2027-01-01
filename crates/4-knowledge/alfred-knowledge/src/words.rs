//! Слова для указателя: нижний регистр, `ё` как `е`, без служебных слов.

/// Слово короче этого ищется только целиком.
pub(crate) const PREFIX: usize = 4;
/// Опечатка прощается словам от этой длины.
pub(crate) const TYPO: usize = 5;
/// Две опечатки прощаются словам от этой длины.
const TWO: usize = 9;

/// Слова, по которым ничего не найти.
const STOP: &[&str] = &[
    "и", "в", "во", "на", "с", "со", "к", "по", "не", "что", "это", "а", "но", "или", "же", "мне",
    "the", "a", "an", "of", "to", "in", "on", "and", "or", "it", "der", "die", "das", "und",
];

/// Значимые слова текста по порядку, с повторами.
pub(crate) fn split(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.chars()
                .flat_map(char::to_lowercase)
                .map(|c| if c == 'ё' { 'е' } else { c })
                .collect::<String>()
        })
        .filter(|w| !STOP.contains(&w.as_str()))
}

/// Знаков в общем начале двух слов.
pub(crate) fn common(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// Сколько опечаток прощается слову такой длины.
const fn allowed(len: usize) -> usize {
    match len {
        0..TYPO => 0,
        TYPO..TWO => 1,
        _ => 2,
    }
}

/// Отличаются ли слова не больше чем на прощаемые опечатки: замена, пропуск, лишний знак или
/// перестановка соседних.
pub(crate) fn close(a: &[char], b: &[char]) -> bool {
    let limit = allowed(a.len().min(b.len()));
    if limit == 0 || a.len().abs_diff(b.len()) > limit {
        return false;
    }
    let mut older = vec![0; b.len() + 1];
    let mut old: Vec<usize> = (0..=b.len()).collect();
    let mut now = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        now[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let mut best = (old[j] + usize::from(x != y))
                .min(old[j + 1] + 1)
                .min(now[j] + 1);
            if i > 0 && j > 0 && *x == b[j - 1] && a[i - 1] == *y {
                best = best.min(older[j - 1] + 1);
            }
            now[j + 1] = best;
        }
        if now.iter().all(|d| *d > limit) {
            return false;
        }
        (older, old, now) = (old, now, older);
    }
    old[b.len()] <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos_are_forgiven_only_in_long_words() {
        let near = |a: &str, b: &str| {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            close(&a, &b)
        };
        assert!(near("таблица", "табилца"));
        assert!(near("прямоугольник", "прямугольнк"));
        assert!(!near("слой", "слон"));
        assert!(!near("таблица", "табличка"));
    }
}
