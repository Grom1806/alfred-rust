//! Порядковое число, которое распознаватель записал наполовину: «20 первого марта», «в 2000
//! семнадцатом». Напоминание на двадцать первое вставало на первое марта, а мозгу, который понял
//! верно, код отвечал «не понял, на какой день» (чужие голоса, 25.12).

use std::borrow::Cow;

/// Основы порядковых от первого до девятнадцатого, по порядку.
const STEMS: [&str; 19] = [
    "перв",
    "втор",
    "трет",
    "четверт",
    "пят",
    "шест",
    "седьм",
    "восьм",
    "девят",
    "десят",
    "одиннадцат",
    "двенадцат",
    "тринадцат",
    "четырнадцат",
    "пятнадцат",
    "шестнадцат",
    "семнадцат",
    "восемнадцат",
    "девятнадцат",
];
/// Окончания единственного числа: «20 первых мест» это двадцать мест, а не двадцать одно.
const ENDINGS: [&str; 18] = [
    "ый", "ой", "ий", "ого", "ому", "ым", "ом", "ая", "ую", "ое", "ьего", "ьему", "ьим", "ьем",
    "ья", "ьей", "ью", "ье",
];

/// Слово фразы: число, которое ещё можно продолжить порядковым, или просто слово.
enum Piece<'a> {
    Word(&'a str),
    /// Собранное порядковое число.
    Joined(u32),
}

/// «20 первого марта» → «21 марта», «в 2000 семнадцатом» → «в 2017». Остальное как было.
pub(crate) fn whole_numbers(text: &str) -> Cow<'_, str> {
    // Почти во всех фразах числа перед порядковым нет: им копия не нужна.
    let words: Vec<&str> = text.split_whitespace().collect();
    if !words
        .windows(2)
        .any(|p| round(p[0]).is_some() && ordinal(p[1]).is_some())
    {
        return Cow::Borrowed(text);
    }
    let mut out: Vec<Piece<'_>> = Vec::with_capacity(words.len());
    // С конца: в «2000 20 шестом» сначала складывается двадцать шесть.
    for (i, &word) in words.iter().enumerate().rev() {
        let small = match out.last() {
            Some(Piece::Joined(n)) => Some(*n),
            // «В 20 первый урок», «в 20 первого января»: час, а за ним урок или число.
            Some(Piece::Word(next)) if !(apart(next) && i > 0 && is_at(words[i - 1])) => {
                ordinal(next)
            }
            _ => None,
        };
        let joined = round(word)
            .zip(small)
            .filter(|((_, step), small)| small < step)
            .map(|((big, _), small)| big + small);
        if let Some(n) = joined {
            out.pop();
            out.push(Piece::Joined(n));
        } else {
            out.push(Piece::Word(word));
        }
    }
    let said: Vec<Cow<'_, str>> = out
        .iter()
        .rev()
        .map(|p| match p {
            Piece::Word(w) => Cow::Borrowed(*w),
            Piece::Joined(n) => Cow::Owned(n.to_string()),
        })
        .collect();
    Cow::Owned(said.join(" "))
}

/// Круглое число цифрами и сколько к нему можно прибавить: к двадцати до девяти, к двум тысячам до
/// девяноста девяти.
fn round(word: &str) -> Option<(u32, u32)> {
    if word.len() > 4 || !word.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match word.parse().ok()? {
        n @ 20..=90 if n % 10 == 0 => Some((n, 10)),
        n @ 1000..=2900 if n % 100 == 0 => Some((n, 100)),
        _ => None,
    }
}

/// «Первого» → 1. Знак после слова остаётся за словом, и такое слово не складывается.
fn ordinal(word: &str) -> Option<u32> {
    let folded = word.to_lowercase().replace('ё', "е");
    (1..).zip(STEMS).find_map(|(n, stem)| {
        let end = folded.strip_prefix(stem)?;
        ENDINGS.contains(&end).then_some(n)
    })
}

/// «Первый», «третьего»: после часа так называют отдельную вещь или число месяца.
fn apart(word: &str) -> bool {
    ["ый", "ий", "ого", "его"].iter().any(|e| word.ends_with(e))
}

fn is_at(word: &str) -> bool {
    matches!(word, "в" | "В" | "к" | "К")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_written_ordinal_becomes_one_number() {
        for (heard, meant) in [
            ("встреча 20 первого марта в 10", "встреча 21 марта в 10"),
            ("напомни 20 третьего января", "напомни 23 января"),
            ("в 2000 семнадцатом году", "в 2017 году"),
            ("в 2000 20 шестом году", "в 2026 году"),
            ("открой 30 вторую страницу", "открой 32 страницу"),
            // Это уже два разных числа.
            ("покажи 20 первых мест", "покажи 20 первых мест"),
            ("в 20 первый урок", "в 20 первый урок"),
            ("напомни в 20 первого января", "напомни в 20 первого января"),
            ("в 10 первого января", "в 10 первого января"),
            ("на 20 десятого числа", "на 20 десятого числа"),
            ("напомни первого марта", "напомни первого марта"),
            ("поставь 20", "поставь 20"),
        ] {
            assert_eq!(whole_numbers(heard), meant, "{heard}");
        }
    }
}
