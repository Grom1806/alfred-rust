//! Ярусы мозга: короткая простая фраза идёт быстрой модели, сложная многошаговая главной.
//!
//! Слово хозяина 14.12: «Haiku можно для простого внутри хода». Выбор делается кодом по тексту
//! фразы, без модели и за микросекунды. Ошибка выбора не страшна: быстрая модель сама пишет
//! `escalate`, а ход без годной строки плана за срок автоматически уходит главной модели
//! (см. [`crate::TieredBrain`]).

/// Какой модели отдать ход.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tier {
    /// Короткое одно действие или неясное слово: хватит быстрой модели.
    Fast,
    /// Сложное, многошаговое или с рассуждением: главная модель.
    #[default]
    Main,
}

/// Фраза длиннее этого числа слов уже не «простая».
const MAX_FAST_WORDS: usize = 7;
/// И длиннее этого числа символов тоже.
const MAX_FAST_CHARS: usize = 64;

/// Признаки нескольких шагов: после них фраза уходит главной модели.
const MULTI_STEP: &[&str] = &[
    " и потом ",
    " а потом ",
    " потом ",
    " затем ",
    " после этого ",
    " после того ",
    "сначала ",
    " then ",
    " and then ",
    " after that ",
    " step by step ",
    "по очереди",
];

/// Слова, за которыми нужно рассуждение или текст, а не одно действие.
const THINKING: &[&str] = &[
    "объясни",
    "расскажи",
    "почему",
    "посоветуй",
    "придумай",
    "сравни",
    "проанализируй",
    "перескажи",
    "составь",
    "сочини",
    "переведи",
    "explain",
    "why ",
    "compare",
    "analyze",
    "summarize",
    "write a ",
    "draft ",
];

/// Префикс фразы, которую слух записал вариантами (`услышано: A / B / C`).
const HEARD_PREFIX: &str = "услышано:";

impl Tier {
    /// Ярус для фразы хозяина (так, как её услышали или набрали).
    ///
    /// Для вариантов распознавания берётся самый длинный: если и он прост, проста вся фраза.
    #[must_use]
    pub fn for_phrase(phrase: &str) -> Self {
        let lower = phrase.trim().to_lowercase();
        let body = lower.strip_prefix(HEARD_PREFIX).unwrap_or(&lower);
        let mut any = false;
        for variant in body.split(" / ") {
            any = true;
            if !is_simple(variant.trim()) {
                return Self::Main;
            }
        }
        if any { Self::Fast } else { Self::Main }
    }
}

fn is_simple(v: &str) -> bool {
    if v.is_empty() || v.chars().count() > MAX_FAST_CHARS {
        return false;
    }
    if v.split_whitespace().count() > MAX_FAST_WORDS {
        return false;
    }
    if v.contains([';', '\n']) || v.matches(',').count() > 0 {
        return false;
    }
    // Пробелы по краям нужны признакам вида « потом »: фраза «потом» в конце тоже ловится.
    let padded = format!(" {v} ");
    !MULTI_STEP.iter().any(|m| padded.contains(m)) && !THINKING.iter().any(|t| padded.contains(t))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn short_single_actions_are_fast() {
        for p in [
            "открой блокнот",
            "громкость на тридцать",
            "сверни хром",
            "Тёмная тема",
            "ээ открой это самое",
        ] {
            assert_eq!(Tier::for_phrase(p), Tier::Fast, "{p}");
        }
    }

    #[test]
    fn multi_step_and_thinking_go_to_main() {
        for p in [
            "открой блокнот и потом напиши привет",
            "сначала открой хром",
            "открой блокнот, напиши привет",
            "объясни почему небо синее",
            "открой блокнот затем сверни",
            "open chrome and then search cats",
        ] {
            assert_eq!(Tier::for_phrase(p), Tier::Main, "{p}");
        }
    }

    #[test]
    fn long_phrases_and_empty_go_to_main() {
        assert_eq!(
            Tier::for_phrase("пожалуйста открой мне вон ту программу для заметок на компьютере"),
            Tier::Main
        );
        assert_eq!(Tier::for_phrase(""), Tier::Main);
        assert_eq!(Tier::for_phrase("   "), Tier::Main);
    }

    #[test]
    fn heard_variants_must_all_be_simple() {
        assert_eq!(
            Tier::for_phrase("услышано: открой блокнот / открой блок нот"),
            Tier::Fast
        );
        assert_eq!(
            Tier::for_phrase("услышано: открой блокнот / открой блокнот и потом закрой"),
            Tier::Main
        );
    }
}
