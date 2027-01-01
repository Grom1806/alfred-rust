//! Правки текста плана: напечатанные слова, другие числа, сдвиг примера.

use std::fmt::Write as _;

pub(super) const fn yes(b: bool) -> &'static str {
    if b { "да" } else { "нет" }
}

/// Слова, которые план печатает на листе. Записанное в поля (`set`) не след: его не отменить.
pub(super) fn typed(plan: &str) -> Vec<String> {
    let mut words: Vec<String> = plan
        .lines()
        .filter_map(|l| l.strip_prefix("type "))
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    words.sort_unstable();
    words.dedup();
    words
}

/// Набирает ли план само это значение.
pub(super) fn types(plan: &str, value: &str) -> bool {
    typed(plan)
        .iter()
        .any(|t| t.trim_start_matches(['=', '+', '\'']).trim() == value)
}

/// Тот же способ с другими значениями; подписи и клавиши не меняются.
pub(super) fn swapped(plan: &str, swap: &[(&str, &str)]) -> String {
    let line = |l: &str| {
        let (head, value) = if let Some(text) = l.strip_prefix("type ") {
            ("type ".to_owned(), text)
        } else if let Some((field, value)) =
            l.split_once(" = ").filter(|(f, _)| f.starts_with("set "))
        {
            (format!("{field} = "), value)
        } else {
            return l.to_owned();
        };
        let value = value.trim();
        // Единицы остаются: «20 cm» становится «15 cm», а «200» и «2,5» это другие числа.
        let digits = value
            .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
            .unwrap_or(value.len());
        let (number, unit) = value.split_at(digits);
        swap.iter()
            .find(|(from, _)| *from == number)
            .map_or_else(|| l.to_owned(), |(_, to)| head + to + unit)
    };
    plan.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// Тот же способ в другом месте таблицы: на столбец правее и на две строки ниже, ссылки формул
/// сдвинуты туда же. Без «в начало листа» неизвестно, где способ стоял, и он остаётся как есть.
pub(super) fn moved(plan: &str) -> String {
    const HOME: &str = "key ctrl+home";
    let formula = |l: &str| l.starts_with("type =");
    if !plan.lines().any(|l| l == HOME) || !plan.lines().any(formula) {
        return plan.to_owned();
    }
    let line = |l: &str| match l {
        HOME => format!("{HOME}\nkey down\nkey down\nkey right"),
        _ if formula(l) => shifted(l),
        _ => l.to_owned(),
    };
    plan.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// Сдвинуть ссылки вида `B7` в строке формулы. Имена функций и всё прочее не меняются.
pub(super) fn shifted(line: &str) -> String {
    let is_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.');
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let end = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        // `$` держит ссылку при копировании; здесь переезжает весь пример, и он не нужен.
        let plain = word.replace('$', "");
        let mut letters = plain.chars();
        // Дальше столбца Y одной буквой не сдвинуть: на уроке до него не доходят.
        match (letters.next(), letters.as_str().parse::<u32>()) {
            (Some(col @ 'A'..='Y'), Ok(row)) => {
                out.push(char::from_u32(u32::from(col) + 1).unwrap_or(col));
                let _ = write!(out, "{}", row.saturating_add(2));
            }
            _ => out.push_str(word),
        }
        let mut next = tail.chars();
        out.extend(next.next());
        rest = next.as_str();
    }
    out
}
