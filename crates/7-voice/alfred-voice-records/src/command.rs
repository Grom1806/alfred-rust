//! Голосовые команды банка и слова «отмена»: разбор без модели, на сравнении слов.

use crate::store::Stats;

/// Команда хозяина про свой банк.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// «Сколько записей голоса?»
    Count,
    /// «Удали мои записи голоса».
    Delete,
    /// «Не записывай мой голос».
    Pause,
    /// «Записывай снова».
    Resume,
}

/// «Не записывай мой голос» и «записывай снова». Лишнее слово («не записывай экран», «записывай
/// встречу») значит, что просят о другом: такая фраза идёт обычным путём.
fn recording(w: &[String], text: &str) -> Option<Command> {
    const KNOWN: &[&str] = &[
        "альфред",
        "пожалуйста",
        "больше",
        "снова",
        "опять",
        "дальше",
        "мой",
        "моего",
        "голос",
        "голоса",
        "меня",
        "мои",
        "фразы",
        "не",
        "хватит",
        "перестань",
        "прекрати",
        "записывай",
        "записывайте",
        "записывать",
    ];
    if text.contains('?') || !w.iter().all(|x| KNOWN.contains(&x.as_str())) {
        return None;
    }
    let is = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    let order = is(&["записывай", "записывайте"]);
    let no = w
        .windows(2)
        .any(|p| p[0] == "не" && p[1].starts_with("записывай"));
    if no || is(&["хватит", "перестань", "прекрати"]) && is(&["записывать"])
    {
        Some(Command::Pause)
    } else if order && !is(&["не"]) && is(&["снова", "опять", "дальше", "голос", "фразы"])
    {
        Some(Command::Resume)
    } else {
        None
    }
}

/// Слова фразы в свёрнутом виде (нижний регистр, `ё` → `е`, без знаков).
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.chars()
                .flat_map(char::to_lowercase)
                .map(|c| if c == 'ё' { 'е' } else { c })
                .collect()
        })
        .collect()
}

/// Разобрать фразу как команду банка. Нужны оба слова: про записи и про голос; слух мог
/// исказить окончания, поэтому сверяются начала слов.
#[must_use]
pub fn parse_command(text: &str) -> Option<Command> {
    let w = words(text);
    if let Some(c) = recording(&w, text) {
        return Some(c);
    }
    let has = |stem: &str| w.iter().any(|x| x.starts_with(stem));
    if !(has("запис") && has("голос")) {
        return None;
    }
    let is = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    // Удаляет только ясное повеление: без отрицания и не вопрос. Прошедшее время и прочие
    // формы («удалил», «удаляешь») в список повелений не входят.
    let order = is(&["удали", "удалите", "сотри", "сотрите", "очисти", "очистите"]);
    let denied = is(&["не", "ни", "нельзя"]);
    let question = text.contains('?')
        || is(&[
            "ли",
            "сколько",
            "когда",
            "зачем",
            "почему",
            "как",
            "что",
            "где",
            "кто",
        ]);
    if order && !denied && !question {
        Some(Command::Delete)
    } else if has("сколько") || has("колич") {
        Some(Command::Count)
    } else {
        None
    }
}

/// Вопрос перед удалением записей: без ясного «да» ничего не удаляется.
#[must_use]
pub const fn confirm_delete_phrase() -> &'static str {
    "Удалить все записи голоса? Скажите «да»."
}

/// Фраза отменяет только что сделанное («отмени», «верни как было», «не то»).
#[must_use]
pub fn is_undo_phrase(text: &str) -> bool {
    let w = words(text);
    let first = |s: &str| w.first().is_some_and(|x| x == s);
    ["отмени", "отменить", "отмена", "верни", "вернуть", "назад"]
        .iter()
        .any(|s| first(s))
        || (first("не") && w.get(1).is_some_and(|x| x == "то" || x == "надо"))
        || (first("нет") && w.len() == 1)
}

fn plural(n: u64, forms: [&str; 3]) -> &str {
    let (a, b) = (n % 10, n % 100);
    if (11..=14).contains(&b) {
        forms[2]
    } else if a == 1 {
        forms[0]
    } else if (2..=4).contains(&a) {
        forms[1]
    } else {
        forms[2]
    }
}

/// Ответ на «сколько записей голоса».
#[must_use]
pub fn count_phrase(s: &Stats) -> String {
    let n = s.total();
    if n == 0 {
        return "Записей голоса пока нет.".to_owned();
    }
    let mins = s.labeled_ms / 60_000;
    let size = if s.labeled == 0 {
        "размеченных нет".to_owned()
    } else if mins == 0 {
        format!("размечено {}, меньше минуты", s.labeled)
    } else {
        format!(
            "размечено {}, это {} {}",
            s.labeled,
            mins,
            plural(mins, ["минута", "минуты", "минут"])
        )
    };
    format!("Записей голоса {n}, {size}.")
}

/// Ответ после удаления; `n` — сколько записей было.
#[must_use]
pub fn deleted_phrase(n: usize) -> String {
    if n == 0 {
        "Записей голоса не было.".to_owned()
    } else {
        format!("Удалил записи голоса: {n}.")
    }
}

/// Ответ на «не записывай» и «записывай снова»; `saved`: выбор переживёт перезапуск.
#[must_use]
pub fn recording_phrase(paused: bool, saved: bool) -> String {
    let what = if paused {
        "Больше не записываю ваш голос."
    } else {
        "Снова записываю ваш голос, только на этом компьютере."
    };
    if saved {
        what.to_owned()
    } else {
        format!("{what} Запомнить это не получилось, после перезапуска скажите ещё раз.")
    }
}

/// Ответ, когда банк выключен.
#[must_use]
pub const fn disabled_phrase() -> &'static str {
    "Запись голоса выключена."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_need_both_topic_words() {
        assert_eq!(
            parse_command("Удали мои записи голоса"),
            Some(Command::Delete)
        );
        assert_eq!(parse_command("сотри записи голоса"), Some(Command::Delete));
        assert_eq!(
            parse_command("сколько записей голоса?"),
            Some(Command::Count)
        );
        assert_eq!(
            parse_command("Сколько у меня голосовых записей"),
            Some(Command::Count)
        );
        assert_eq!(parse_command("удали записи"), None);
        assert_eq!(parse_command("удали мой голос"), None);
        assert_eq!(parse_command("открой блокнот"), None);
        assert_eq!(
            parse_command("запиши мой голос"),
            None,
            "ни «удали», ни «сколько»"
        );
    }

    #[test]
    fn recording_is_switched_only_by_its_own_words() {
        for (t, want) in [
            ("Не записывай мой голос", Some(Command::Pause)),
            ("Альфред, больше не записывай меня.", Some(Command::Pause)),
            ("перестань записывать мой голос", Some(Command::Pause)),
            ("Записывай снова", Some(Command::Resume)),
            ("снова записывай мой голос", Some(Command::Resume)),
            ("не записывай экран", None),
            ("записывай снова встречу", None),
            ("записывай", None),
            ("ты записываешь мой голос?", None),
        ] {
            assert_eq!(parse_command(t), want, "{t}");
        }
    }

    #[test]
    fn only_a_plain_order_deletes() {
        for t in [
            "удали мои записи голоса",
            "Удалите, пожалуйста, все записи голоса.",
            "сотрите записи моего голоса",
            "очисти записи голоса",
        ] {
            assert_eq!(parse_command(t), Some(Command::Delete), "{t}");
        }
        for t in [
            "не удаляй записи голоса",
            "не удали записи голоса",
            "ни в коем случае не стирай записи голоса",
            "нельзя удалить записи голоса",
            "ты удалил записи голоса",
            "записи голоса удалены?",
            "удали записи голоса?",
            "как удалить записи голоса",
            "почему ты стер записи голоса",
            "удалил ли ты записи голоса",
        ] {
            assert_ne!(parse_command(t), Some(Command::Delete), "{t}");
        }
    }

    #[test]
    fn undo_words_start_the_phrase() {
        for t in [
            "отмени",
            "Верни как было",
            "назад",
            "не то",
            "не надо",
            "нет",
        ] {
            assert!(is_undo_phrase(t), "{t}");
        }
        for t in ["открой блокнот", "нет такого файла", "верно", ""]
        {
            assert!(!is_undo_phrase(t), "{t}");
        }
    }

    #[test]
    fn count_phrase_handles_plurals_and_empty() {
        assert_eq!(count_phrase(&Stats::default()), "Записей голоса пока нет.");
        let s = Stats {
            labeled: 3,
            unlabeled: 2,
            labeled_ms: 22 * 60_000 + 5000,
            bytes: 0,
        };
        assert_eq!(
            count_phrase(&s),
            "Записей голоса 5, размечено 3, это 22 минуты."
        );
        let s = Stats {
            labeled_ms: 11 * 60_000,
            ..s
        };
        assert!(count_phrase(&s).ends_with("11 минут."));
        let s = Stats {
            labeled_ms: 1000,
            ..s
        };
        assert!(count_phrase(&s).contains("меньше минуты"));
        let s = Stats {
            labeled: 0,
            labeled_ms: 0,
            ..s
        };
        assert!(count_phrase(&s).contains("размеченных нет"));
    }

    #[test]
    fn deleted_phrase_names_the_count() {
        assert_eq!(deleted_phrase(0), "Записей голоса не было.");
        assert_eq!(deleted_phrase(7), "Удалил записи голоса: 7.");
    }
}

#[test]
fn audit_negative_voice_instruction() {
    assert_ne!(
        parse_command("Не удаляй мои записи голоса"),
        Some(Command::Delete)
    );
}
#[test]
fn audit_question_about_voice_deletion() {
    assert_ne!(
        parse_command("Сколько записей голоса ты удалил?"),
        Some(Command::Delete)
    );
}
