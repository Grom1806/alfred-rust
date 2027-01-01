//! Что стало в документе после дела: сравнение карт до и после. Это ответ мозгу: он видит то, что
//! легло на самом деле, а не то, что собирался записать.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::ops::App;

/// Столько знаков одной строки карты попадает в ответ.
const LINE: usize = 500;
/// Место под перечисление убранного, чтобы оно не вытеснило записанное.
const GONE: usize = 400;

/// Строка карты без номера: вставка сдвигает номера всех строк ниже, а сами они те же.
fn bare(app: App, line: &str) -> String {
    let unnumbered = |part: &str| {
        let rest = part
            .trim_start()
            .trim_start_matches(|c: char| c.is_ascii_digit());
        rest.trim_start_matches(':').trim_start().to_owned()
    };
    match app {
        // У ячеек документа номер стоит перед каждой, в кавычках сам текст.
        App::Word => line
            .split(" | ")
            .map(unnumbered)
            .collect::<Vec<_>>()
            .join(" | "),
        // `B2` и `SHEET` начинаются с буквы, номер бывает только у строки листа.
        App::Excel | App::PowerPoint => unnumbered(line),
    }
}

fn clip(line: &str) -> String {
    match line.char_indices().nth(LINE) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

/// Строки по порядку, пока хватает места; сколько не вошло, сказано.
fn list(out: &mut String, lines: &[&str], limit: usize) {
    let mut room = limit;
    for (n, line) in lines.iter().enumerate() {
        let line = clip(line);
        let long = line.chars().count() + 1;
        if long > room {
            let _ = write!(out, "\n(ещё строк: {})", lines.len() - n);
            return;
        }
        room -= long;
        let _ = write!(out, "\n{line}");
    }
}

/// Показано не всё: у большого листа верх и последняя строка, у документа первые абзацы.
fn partial(app: App, map: &str) -> bool {
    if app == App::Word {
        return map.contains(" are not listed)");
    }
    let mut numbers = map.lines().filter_map(|line| {
        let (number, _) = line.split_once(": ")?;
        number.parse::<u32>().ok()
    });
    let Some(mut last) = numbers.next() else {
        return false;
    };
    numbers.any(|n| std::mem::replace(&mut last, n).checked_add(1) != Some(n))
}

/// Чего в `lines` больше, чем в `other`.
fn extra<'a>(app: App, lines: &[&'a str], other: &[&str]) -> Vec<&'a str> {
    let mut known: HashMap<String, usize> = HashMap::new();
    for line in other {
        *known.entry(bare(app, line)).or_default() += 1;
    }
    lines
        .iter()
        .copied()
        .filter(|line| {
            let left = known.get_mut(&bare(app, line)).filter(|left| **left > 0);
            left.map(|left| *left -= 1).is_none()
        })
        .collect()
}

/// Начало карты: из чего выбирать, когда названного не нашлось.
#[must_use]
pub fn contents(map: &str, limit: usize) -> String {
    let mut out = "в документе сейчас:".to_owned();
    list(&mut out, &map.lines().collect::<Vec<_>>(), limit);
    out
}

/// Чем карта `now` отличается от `before`. Без `before` документ новый: показан он сам.
#[must_use]
pub fn changed(app: App, before: Option<&str>, now: &str, limit: usize) -> String {
    let Some(before) = before else {
        return contents(now, limit);
    };
    // Первая строка о документе целиком: её мозг видит всегда. Выделение не итог дела.
    let split = |map| -> (String, Vec<&str>) {
        let mut lines = str::lines(map).filter(|l| !l.starts_with("Selected:") && !l.is_empty());
        (lines.next().unwrap_or("").to_owned(), lines.collect())
    };
    let ((_, old), (head, new)) = (split(before), split(now));
    let (added, gone) = (extra(app, &new, &old), extra(app, &old, &new));
    let mut out = format!("документ перечитан: {}", clip(&head));
    if added.is_empty() && gone.is_empty() {
        out.push_str("\nотличий от прежнего в прочитанном не видно");
        return out;
    }
    // Показано не всё: новая последняя строка вытесняет прежнюю, а удалённая открывает соседнюю.
    let partial = partial(app, before) || partial(app, now);
    if !added.is_empty() {
        out.push_str(if partial {
            "\nстало или теперь попало в показанную часть:"
        } else {
            "\nстало:"
        });
        list(&mut out, &added, limit.saturating_sub(GONE));
    }
    if !gone.is_empty() {
        out.push_str(if partial {
            "\nраньше показывалось, теперь в показанную часть не попало (могло остаться):"
        } else {
            "\nбыло и больше нет:"
        });
        list(&mut out, &gone, GONE);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_really_changed_is_told_and_shifted_rows_are_not() {
        let before =
            "OPEN SHEET \"Лист1\", used A1:B3.\nRows:\n2: Анна | 100\n3: Борис | 200\nSelected: A1";
        let now = "OPEN SHEET \"Лист1\", used A1:B4.\nRows:\n2: Вера | 50\n3: Анна | 100\n4: Борис | 250\nSelected: A2";
        let told = changed(App::Excel, Some(before), now, 2000);
        assert!(
            told.contains("A1:B4") && told.contains("2: Вера | 50"),
            "{told}"
        );
        assert!(told.contains("4: Борис | 250") && told.contains("3: Борис | 200"));
        assert!(
            !told.contains("Анна") && !told.contains("Selected"),
            "{told}"
        );

        let same = changed(App::Excel, Some(before), before, 2000);
        assert!(same.contains("отличий от прежнего"), "{same}");

        // Вид абзаца тоже итог, а числа в тексте не номера.
        let before = "Document: 2 paragraphs, 4 words.\n1 [Обычный] \"Шапка\"\n2-5 TABLE 1\n  2 \"10\" | 3 \"20\"";
        let now = "Document: 3 paragraphs, 5 words.\n1 empty\n2 [Обычный] right \"Шапка\"\n3-6 TABLE 1\n  3 \"10\" | 4 \"25\"";
        let told = changed(App::Word, Some(before), now, 2000);
        assert!(told.contains("2 [Обычный] right \"Шапка\""), "{told}");
        assert!(
            told.contains("4 \"25\"") && told.contains("3 \"20\""),
            "{told}"
        );
    }

    #[test]
    fn a_long_document_is_cut_and_says_so() {
        let map = (0..500).fold("Document".to_owned(), |all, n| format!("{all}\n{n} абзац"));
        for told in [
            contents(&map, 2000),
            changed(App::Word, Some("Document"), &map, 2000),
        ] {
            assert!(told.chars().count() < 2100 && told.contains("(ещё строк:"));
        }
    }
}
