//! Значение рядом с подписью: «Итого: 1 234,50 €» по подписи «Итого».
//!
//! Подпись ищется дословно, без догадок. Текст документа отсюда уходит только в ячейку таблицы.

use crate::Paper;
use crate::xml::CELL;

/// Длиннее этого значение уже не значение, а абзац.
const MAX_VALUE: usize = 200;
/// Строки, которые в текст книги дописали мы сами.
const OURS: [&str; 2] = ["Столбцы: ", "Суммы по столбцам"];

/// Что нашлось у подписи.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pulled {
    /// Значение; пусто, если подписи нет.
    pub value: String,
    /// Таких подписей несколько, и значения у них разные: взято первое.
    pub several: bool,
}

/// Для сравнения: без регистра и «ё». Число знаков то же, иначе место в строке съехало бы.
fn plain(text: &str) -> Vec<char> {
    let low = |c: char| {
        let mut all = c.to_lowercase();
        match (all.next(), all.next()) {
            (Some('ё'), None) => 'е',
            (Some(one), None) => one,
            _ => c,
        }
    };
    text.chars().map(low).collect()
}

/// Конец подписи в строке и стоит ли за ней сразу значение («Сумма: 5», а не «Сумма НДС: 5»).
fn after(line: &[char], label: &[char]) -> Option<(usize, bool)> {
    let mut loose = None;
    for at in 0..(line.len() + 1).saturating_sub(label.len()) {
        let end = at + label.len();
        let edge = |i: Option<usize>| {
            i.and_then(|i| line.get(i))
                .is_none_or(|c| !c.is_alphanumeric())
        };
        if line[at..end] != *label || !edge(at.checked_sub(1)) || !edge(Some(end)) {
            continue;
        }
        let next = line[end..].iter().find(|c| !c.is_whitespace());
        if next.is_none_or(|c| matches!(c, ':' | '=' | '|') || c.is_ascii_digit()) {
            return Some((end, true));
        }
        loose = loose.or(Some((end, false)));
    }
    loose
}

fn value(rest: &str) -> String {
    // Снимается один разделитель: «Кому: =А1» это значение «=А1».
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix([':', '=', '|'])
        .unwrap_or(rest)
        .trim_start();
    let rest = rest.split(CELL).next().unwrap_or(rest);
    let rest = rest.split('\t').next().unwrap_or(rest).trim();
    rest.chars().take(MAX_VALUE).collect()
}

/// Значение подписи `label` в документе.
#[must_use]
pub fn pull(paper: &Paper, label: &str) -> Pulled {
    let label = plain(label.trim().trim_end_matches(':').trim());
    let mut found: Vec<(bool, String)> = Vec::new();
    if label.is_empty() {
        return Pulled::default();
    }
    for part in &paper.parts {
        let mut lines = part
            .lines()
            .filter(|l| !l.trim().is_empty() && !OURS.iter().any(|o| l.starts_with(o)))
            .peekable();
        while let Some(line) = lines.next() {
            let Some((end, sure)) = after(&plain(line), &label) else {
                continue;
            };
            let rest: String = line.chars().skip(end).collect();
            let mut told = value(&rest);
            // Подпись одна в строке: значение под ней.
            if told.is_empty()
                && let Some(next) = lines.peek()
            {
                told = value(next);
            }
            if !told.is_empty() {
                found.push((sure, told));
            }
        }
    }
    let sure = found.iter().any(|(s, _)| *s);
    let mut best = found.into_iter().filter(|(s, _)| *s == sure);
    let Some((_, value)) = best.next() else {
        return Pulled::default();
    };
    let several = best.any(|(_, other)| other != value);
    Pulled { value, several }
}
