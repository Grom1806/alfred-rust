//! Слово «стоп»: отмена всего без обращения к мозгу.

use crate::addressing::{mentions_name, without_name};

/// Слова остановки.
const STOP_WORDS: [&str; 9] = [
    "стоп",
    "хватит",
    "стой",
    "остановись",
    "замолчи",
    "прекрати",
    "stop",
    "stopp",
    "halt",
];

/// Вся фраза это слова остановки, хоть и повторённые, без регистра, знаков и имени: «Альфред, стоп»,
/// «стоп, стоп», «стой, хватит». Поверх речи Альфреда другие слова без имени отбрасываются как чужие,
/// и «остановись» раньше пропадало; лишняя остановка почти ничего не стоит.
pub fn is_stop_phrase(text: &str) -> bool {
    let only_stops = |said: &str| {
        let mut words = said
            .split(|c: char| c.is_whitespace() || c == ',' || c == '.' || c == '!')
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .peekable();
        words.peek().is_some()
            && words.all(|w| {
                STOP_WORDS
                    .iter()
                    .any(|stop| w.chars().flat_map(char::to_lowercase).eq(stop.chars()))
            })
    };
    only_stops(text) || mentions_name(text) && only_stops(&without_name(text))
}

#[cfg(test)]
mod tests {
    use super::is_stop_phrase;

    #[test]
    fn matches_normalized() {
        assert!(is_stop_phrase("Стоп!"));
        assert!(is_stop_phrase("  хватит. "));
        assert!(is_stop_phrase("STOP"));
        assert!(is_stop_phrase("Альфред, стоп!"));
        assert!(is_stop_phrase("Стоп, стоп, стоп."));
        assert!(is_stop_phrase("Стой! Хватит"));
        assert!(is_stop_phrase("Альфред, остановись"));
        assert!(!is_stop_phrase("Альфред"));
        assert!(!is_stop_phrase("останови таймер"));
        assert!(!is_stop_phrase("стой, открой блокнот"));
        assert!(!is_stop_phrase("стоп-кран"));
        assert!(!is_stop_phrase("открой блокнот"));
        assert!(!is_stop_phrase(""));
    }
}
