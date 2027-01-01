//! Обычная просьба без мозга: фраза целиком называет одну операцию словаря. Всё остальное сюда
//! не попадает и идёт прежними путями.

use crate::ops::{App, Spec, parse_reply};

const VERBS: [&str; 10] = [
    "вставь",
    "вставьте",
    "добавь",
    "добавьте",
    "сделай",
    "сделайте",
    "создай",
    "создайте",
    "insert",
    "add",
];

/// Числа, которые распознаватель отдаёт словами.
const NUMBERS: [&str; 10] = [
    "один",
    "два",
    "три",
    "четыре",
    "пять",
    "шесть",
    "семь",
    "восемь",
    "девять",
    "десять",
];

const MAX_COLUMNS: usize = 20;
const MAX_ROWS: usize = 50;

/// Задание по фразе или `None`.
///
/// Excel здесь нет: правки через объектную модель стирают в нём отмену.
pub fn quick(app: App, phrase: &str) -> Option<Spec> {
    let low = phrase.to_lowercase();
    let mut words: Vec<&str> = low
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && *w != "пожалуйста")
        .collect();
    if !VERBS.contains(words.first()?) {
        return None;
    }
    words.remove(0);
    // «… в ворде» в конце называет ту же программу.
    if let [.., "в" | "in", named] = words.as_slice() {
        let same = match app {
            App::Word => named.starts_with("ворд") || *named == "word",
            App::PowerPoint => {
                named.starts_with("презентаци")
                    || named.starts_with("пауэрпоинт")
                    || *named == "powerpoint"
            }
            App::Excel => false,
        };
        if !same {
            return None;
        }
        words.truncate(words.len() - 2);
    }
    let op = match app {
        App::Word => table(&words)?,
        App::PowerPoint => slide(&words)?,
        App::Excel => return None,
    };
    parse_reply(app, &format!("{{\"name\":\"quick\",\"ops\":[{op}]}}")).ok()
}

/// «таблицу 3 на 4»: столбцы на строки, как подписывает свою сетку сам Word.
fn table(words: &[&str]) -> Option<String> {
    let noun = |w: &str| matches!(w, "таблицу" | "таблица" | "таблицы" | "table");
    let (columns, rows) = match words {
        [t, a, "на" | "x" | "х" | "by", b] if noun(t) => (*a, *b),
        [a, "на" | "x" | "х" | "by", b, t] if noun(t) => (*a, *b),
        [t, size] if noun(t) => size.split_once(['x', 'х', '×'])?,
        _ => return None,
    };
    let (columns, rows) = (number(columns)?, number(rows)?);
    if !(1..=MAX_COLUMNS).contains(&columns) || !(1..=MAX_ROWS).contains(&rows) {
        return None;
    }
    let row = format!("[{}]", vec!["\"\""; columns].join(","));
    Some(format!(
        "{{\"op\":\"table\",\"data\":[{}]}}",
        vec![row; rows].join(",")
    ))
}

fn slide(words: &[&str]) -> Option<String> {
    let layout = match words {
        ["слайд" | "slide"] | ["новый" | "еще" | "ещё", "слайд"] | ["new", "slide"] => {
            "title_only"
        }
        ["пустой", "слайд"] | ["blank", "slide"] => "blank",
        _ => return None,
    };
    Some(format!("{{\"op\":\"add_slide\",\"layout\":\"{layout}\"}}"))
}

fn number(word: &str) -> Option<usize> {
    word.parse().ok().or_else(|| {
        let word = match word {
            "одну" | "одна" => "один",
            "две" => "два",
            other => other,
        };
        NUMBERS.iter().position(|n| *n == word).map(|i| i + 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Layout, Op};

    #[test]
    fn only_a_whole_plain_request_becomes_an_operation() {
        let spec = quick(App::Word, "Вставь таблицу 3 на 4 в ворде.").unwrap();
        assert!(matches!(
            spec.ops.as_slice(),
            [Op::Table(t)] if t.data.len() == 4 && t.data[0].len() == 3
        ));
        let spec = quick(App::PowerPoint, "добавь новый слайд").unwrap();
        assert!(matches!(
            spec.ops.as_slice(),
            [Op::AddSlide {
                layout: Layout::TitleOnly,
                ..
            }]
        ));
        for (app, other) in [
            (App::Word, "вставь таблицу расходов 3 на 4"),
            (App::Word, "вставь таблицу 3 на 4 в экселе"),
            (App::Word, "вставь таблицу 300 на 4"),
            (App::PowerPoint, "сделай слайд про кошек"),
            (App::Excel, "вставь таблицу 3 на 4"),
        ] {
            assert!(quick(app, other).is_none(), "{other}");
        }
    }
}
