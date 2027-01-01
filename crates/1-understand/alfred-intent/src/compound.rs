//! Составная команда: делит остаток на цель и продолжение («… и потом напиши привет»).
//!
//! Поддерживается одна цель. «открой блокнот и калькулятор» продолжением не считается
//! («калькулятор» не глагол), цель целиком не находится в каталоге, и разбор вернёт `None`:
//! несколько целей решает мозг.
//!
//! Поиск идёт по исходной строке посимвольно с той же свёрткой, что и в `normalize`
//! (один символ в один), поэтому байтовые индексы пригодны для срезов исходного текста.

use crate::normalize::{fold_char, split_word, trim_edges};

/// Сильные связки (свёрнутые; пробел в образце совпадает с любым пробельным символом).
const CONNECTORS: &[&str] = &[
    ", потом",
    ", затем",
    " потом ",
    " затем ",
    " а потом ",
    " и потом ",
    " после этого ",
    " а также ",
];

/// Связка « и »: продолжение, только если дальше похоже на глагол.
const AND: &str = " и ";

/// Глаголы, которые не опознать по окончанию.
const VERBS: &[&str] = &[
    "напиши",
    "набери",
    "закрой",
    "сверни",
    "найди",
    "покажи",
    "вставь",
    "сохрани",
    "запомни",
    "забудь",
    "вспомни",
    "напомни",
    "напоминай",
    "прочитай",
    "пролистай",
    "прокрути",
    "удали",
    "скопируй",
    "перенеси",
    "переименуй",
    "поставь",
];

/// Эти глаголы списком.
pub(crate) fn verbs() -> impl Iterator<Item = &'static str> {
    VERBS.iter().copied()
}

/// Окончания повелительного наклонения.
const ENDINGS: &[&str] = &["ите", "ьте", "й", "и", "ь"];

/// Сколько байт `hay` занимает образец `needle` в его начале (посимвольно, без учёта регистра).
fn match_prefix(hay: &str, needle: &str) -> Option<usize> {
    let mut chars = hay.char_indices();
    let mut end = 0;
    for n in needle.chars() {
        let (i, h) = chars.next()?;
        let ok = if n == ' ' {
            h.is_whitespace()
        } else {
            fold_char(h) == n
        };
        if !ok {
            return None;
        }
        end = i + h.len_utf8();
    }
    Some(end)
}

/// Образец найден в начале `hay` и (если не кончается пробелом) заканчивается на границе слова.
fn match_connector(hay: &str, needle: &str) -> Option<usize> {
    let end = match_prefix(hay, needle)?;
    let boundary = needle.ends_with(' ')
        || hay[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
    boundary.then_some(end)
}

/// Слово с виду повелительное: из списка или с типичным окончанием.
pub(crate) fn looks_imperative(word: &str) -> bool {
    let word = trim_edges(word);
    if word.chars().count() < 3 {
        return false;
    }
    VERBS
        .iter()
        .any(|v| word.chars().map(fold_char).eq(v.chars()))
        || ENDINGS.iter().any(|e| ends_with_fold(word, e))
}

/// Оканчивается ли слово на свёрнутый суффикс.
fn ends_with_fold(word: &str, suffix: &str) -> bool {
    let mut w = word.chars().rev().map(fold_char);
    suffix.chars().rev().all(|s| w.next() == Some(s))
}

/// Делит остаток на цель и продолжение; оба — срезы исходной строки.
#[must_use]
pub(crate) fn split(rest: &str) -> (&str, Option<&str>) {
    split_with(rest, true, &mut looks_imperative)
}

/// Известное слово команды (свёрнутое сравнение): глагол из каталога действий над окнами и
/// руками, а также слова из списка продолжений.
pub(crate) fn is_known_verb(word: &str) -> bool {
    let word = trim_edges(word);
    VERBS
        .iter()
        .any(|v| word.chars().map(fold_char).eq(v.chars()))
        || crate::command::is_verb_word(word)
}

/// То же, что [`split`], но связку « и » признаёт по `and_ok` (следующее слово — начало
/// нового действия), а сильные связки («потом», «затем») — только если `strong`.
///
/// Нужно рукам: в тексте «напечатай …» и в имени кнопки «Сохранить и закрыть» окончание
/// «-ь/-и» ещё не признак нового действия, а «потом» в пути меню — просто разделитель.
#[must_use]
pub(crate) fn split_with<'a>(
    rest: &'a str,
    strong: bool,
    and_ok: &mut dyn FnMut(&str) -> bool,
) -> (&'a str, Option<&'a str>) {
    for (i, _) in rest.char_indices() {
        let here = &rest[i..];
        if strong && let Some(end) = CONNECTORS.iter().find_map(|c| match_connector(here, c)) {
            return cut(rest, i, i + end);
        }
        if let Some(end) = match_prefix(here, AND)
            && and_ok(split_word(&here[end..]).0)
        {
            return cut(rest, i, i + end);
        }
    }
    (trim_edges(rest), None)
}

/// Собирает пару (цель, продолжение) по индексам связки.
fn cut(rest: &str, from: usize, to: usize) -> (&str, Option<&str>) {
    let tail = trim_edges(&rest[to..]);
    (
        trim_edges(&rest[..from]),
        (!tail.is_empty()).then_some(tail),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_strong_connectors() {
        assert_eq!(
            split("блокнот и потом напиши привет"),
            ("блокнот", Some("напиши привет"))
        );
        assert_eq!(
            split("блокнот, потом сверни всё"),
            ("блокнот", Some("сверни всё"))
        );
        assert_eq!(split("блокнот затем найди"), ("блокнот", Some("найди")));
        assert_eq!(split("блокнот а потом закрой"), ("блокнот", Some("закрой")));
    }

    #[test]
    fn and_needs_a_verb_after() {
        assert_eq!(
            split("блокнот и напиши привет"),
            ("блокнот", Some("напиши привет"))
        );
        assert_eq!(
            split("блокнот и калькулятор"),
            ("блокнот и калькулятор", None)
        );
        assert_eq!(
            split("блокнот и сверните окно"),
            ("блокнот", Some("сверните окно"))
        );
    }

    #[test]
    fn indices_stay_valid_with_yo_and_uppercase() {
        assert_eq!(
            split("Ёлка И ПОТОМ Ёлку нарисуй"),
            ("Ёлка", Some("Ёлку нарисуй"))
        );
    }

    #[test]
    fn potomok_is_not_a_connector() {
        assert_eq!(split("блокнот, потомок"), ("блокнот, потомок", None));
    }
}
