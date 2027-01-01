//! Чего готовый способ не повторит: дела, которое мозг не довёл до конца, и ответа словами.
//!
//! Проба 23.12: «замени второе дело», а дел в документе не оказалось. Мозг открыл окно замены и
//! спросил хозяина, добавить ли их. Запомнилось «нажми „Найти и заменить“», и на следующий день
//! та же просьба этим нажатием и кончилась, уже без мозга.

use crate::plan::admits;

/// Мозг оставил дело хозяину: признался, что не вышло, или кончил вопросом.
pub(crate) fn left_open(said: &str) -> bool {
    let end = said.trim_end_matches(|c: char| c.is_whitespace() || "»\"')".contains(c));
    end.ends_with('?') || admits(said)
}

/// Просят ответить словами: нажатия без мозга повторятся, а ответа уже не будет.
pub(crate) fn wants_words(wish: &str) -> bool {
    /// Взглянуть просят и ради дела: «посмотри, что сдавать, и запиши это в файл».
    const LOOKS: [&str; 3] = ["посмотри", "проверь", "узнай"];
    wants_answer(wish) || words(wish).any(|w| LOOKS.contains(&w.as_str()))
}

/// Ответ словами назван прямо: дело, сделанное по прочитанному, его не заменит.
pub(crate) fn wants_answer(wish: &str) -> bool {
    const ASKS: [&str; 23] = [
        "скажи",
        "расскажи",
        "подскажи",
        "назови",
        "перечисли",
        "прочитай",
        "прочти",
        "объясни",
        "сколько",
        "почему",
        "зачем",
        "кто",
        "когда",
        "ли",
        "how",
        "what",
        "which",
        "why",
        "who",
        "when",
        "where",
        "tell",
        "read",
    ];
    // «Какой», «какая», «какие»; в «найди, где …» и «сделай, как …» ответа не ждут.
    wish.contains('?')
        || words(wish)
            .any(|w| ASKS.contains(&w.as_str()) || w.starts_with("как") && w.chars().count() > 3)
}

fn words(wish: &str) -> impl Iterator<Item = String> {
    let wish = wish.to_lowercase();
    let words: Vec<String> = wish
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_owned)
        .collect();
    words.into_iter()
}

#[cfg(test)]
mod tests {
    use super::{left_open, wants_words};

    #[test]
    fn a_question_or_an_admission_leaves_the_deed_open() {
        for open in [
            "Нажал «Найти и заменить…». Второго дела нет. Добавить три дела, где второе — «Позвонить маме»?",
            "Записал. Сохранить как «Отчёт?»",
            "Шрифт сменил, по центру не вышло.",
        ] {
            assert!(left_open(open), "{open}");
        }
        for closed in ["", "Нажал «Жирный».", "Готово: три дела списком."]
        {
            assert!(!left_open(closed), "{closed}");
        }
    }

    #[test]
    fn an_answer_is_told_from_a_deed() {
        for words in [
            "скажи, какая видеокарта и сколько у неё памяти",
            "Есть ли в документе ошибки",
            "какой тут шрифт",
            "это последняя страница?",
        ] {
            assert!(wants_words(words), "{words}");
        }
        for deed in [
            "сделай холст 800 на 600 пикселей",
            "верни как было",
            "напиши заголовок по центру",
            "найди в таблице символов знак номера",
        ] {
            assert!(!wants_words(deed), "{deed}");
        }
    }
}
