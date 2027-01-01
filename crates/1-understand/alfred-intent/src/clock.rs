//! «Который час», «какое сегодня число», «какой завтра день недели»: отвечает код по часам хозяина,
//! без модели.
//!
//! Каждое слово должно быть знакомым: «сколько времени займёт дорога» и «какое число в ячейке»
//! спрашивают о другом, их разбирает мозг.

use crate::normalize::fold;

/// О чём спросили часы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockAsk {
    /// Который час.
    Time,
    /// Число и день недели через столько дней: сегодня это 0.
    Date(u8),
}

const MAX_WORDS: usize = 9;
const LEAD: &[&str] = &[
    "альфред",
    "пожалуйста",
    "а",
    "ну",
    "слушай",
    "скажи",
    "подскажи",
    "назови",
    "мне",
    "у",
    "нас",
    "там",
    "сейчас",
    "щас",
    "на",
    "часах",
];
const DAYS: [(&str, u8); 3] = [("сегодня", 0), ("завтра", 1), ("послезавтра", 2)];

/// Вопрос о времени или числе, понятый целиком.
#[must_use]
pub fn clock_ask(phrase: &str) -> Option<ClockAsk> {
    let folded = fold(phrase);
    let mut words = [""; MAX_WORDS];
    let mut n = 0;
    let mut day = None;
    for w in folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !LEAD.contains(w))
    {
        if let Some((_, ahead)) = DAYS.iter().find(|(name, _)| *name == w) {
            if day.replace(*ahead).is_some() {
                return None;
            }
            continue;
        }
        *words.get_mut(n)? = w;
        n += 1;
    }
    match (&words[..n], day) {
        (["сколько", "времени" | "время"] | ["который", "час"] | ["какое", "время"], None) => {
            Some(ClockAsk::Time)
        }
        // Голое «время» не вопрос: просят сказать его.
        (["время"], None) if folded.contains("скажи") || folded.contains("назови") => {
            Some(ClockAsk::Time)
        }
        (
            ["какое", "число"]
            | ["какая", "дата"]
            | ["какой", "день"]
            | ["какой", "день", "недели"]
            | ["какой", "это", "день", "недели"]
            | ["что", "за", "день"],
            day,
        ) => Some(ClockAsk::Date(day.unwrap_or(0))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_answers_only_its_own_questions() {
        for said in [
            "Сколько времени?",
            "альфред, который сейчас час",
            "подскажи, сколько сейчас времени",
            "скажи время",
        ] {
            assert_eq!(clock_ask(said), Some(ClockAsk::Time), "{said}");
        }
        for (said, ahead) in [
            ("какое сегодня число", 0),
            ("какое число", 0),
            ("какой сегодня день недели", 0),
            ("что завтра за день", 1),
            ("какая послезавтра дата", 2),
        ] {
            assert_eq!(clock_ask(said), Some(ClockAsk::Date(ahead)), "{said}");
        }
        for said in [
            "время",
            "сколько времени осталось",
            "сколько времени займёт дорога",
            "сколько времени в Москве",
            "какое число в ячейке",
            "какой сегодня праздник",
            "поставь время",
            "",
        ] {
            assert_eq!(clock_ask(said), None, "{said}");
        }
    }
}
