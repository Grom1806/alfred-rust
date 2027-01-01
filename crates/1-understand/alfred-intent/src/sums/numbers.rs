//! Числа фразы: цифрами, словами в любом падеже и по порядку.

use super::{MAX_SCALE, MAX_UNITS, ONE};
use crate::normalize::fold;
use crate::parser::number_token;

/// «Двойка», «на тройку» — оценка; «без пропусков» в ячейке это ноль.
pub(super) fn mark(word: &str) -> Option<u32> {
    const MARKS: [(&str, u32); 4] = [("двойк", 2), ("тройк", 3), ("четверк", 4), ("пятерк", 5)];
    if word == "без" {
        return Some(0);
    }
    MARKS
        .iter()
        .find_map(|(stem, n)| word.starts_with(stem).then_some(*n))
}

/// «Второй», «третьего», «пятую»: номер по порядку.
pub(crate) fn ordinal(word: &str) -> Option<u32> {
    const ORDERS: [(&str, u32); 27] = [
        ("перв", 1),
        ("втор", 2),
        ("трет", 3),
        ("четверт", 4),
        ("пят", 5),
        ("шест", 6),
        ("седьм", 7),
        ("восьм", 8),
        ("девят", 9),
        ("десят", 10),
        ("одиннадцат", 11),
        ("двенадцат", 12),
        ("тринадцат", 13),
        ("четырнадцат", 14),
        ("пятнадцат", 15),
        ("шестнадцат", 16),
        ("семнадцат", 17),
        ("восемнадцат", 18),
        ("девятнадцат", 19),
        ("двадцат", 20),
        ("тридцат", 30),
        ("сороков", 40),
        ("пятидесят", 50),
        ("шестидесят", 60),
        ("семидесят", 70),
        ("восьмидесят", 80),
        ("девяност", 90),
    ];
    const ENDS: [&str; 16] = [
        "ый", "ой", "ий", "ого", "его", "ому", "ему", "ым", "им", "ом", "ем", "ая", "ую", "ое",
        "ые", "ей",
    ];
    ORDERS.iter().find_map(|(stem, n)| {
        let end = word.strip_prefix(stem)?;
        let end = end.strip_prefix('ь').unwrap_or(end);
        (ENDS.contains(&end) || matches!(end, "я" | "ю" | "е" | "и")).then_some(*n)
    })
}

/// Слово без знаков по краям; одинокий знак действия остаётся собой.
pub(super) fn token(raw: &str) -> String {
    if raw.chars().count() == 1 {
        fold(raw)
            .chars()
            .next()
            .map_or_else(|| raw.to_owned(), String::from)
    } else {
        fold(raw)
    }
}

/// Число в начале слов, в долях [`ONE`], и сколько слов занято: «3,5», «сто двадцать пять»,
/// «две тысячи триста».
pub(super) fn number(words: &[&str]) -> Option<(i128, usize)> {
    let first = words.first()?;
    if first.starts_with(|c: char| c.is_ascii_digit()) {
        let (value, mut used) = (digits(first)?, 1);
        // «1 250 000»: тройки цифр через пробел.
        let mut value = value;
        while value % ONE == 0
            && (used > 1 || first.len() <= 3)
            && let Some(next) = words.get(used)
            && next.len() == 3
            && next.bytes().all(|b| b.is_ascii_digit())
        {
            value = value.checked_mul(1000)? + digits(next)?;
            used += 1;
        }
        return grown(words, value, used);
    }
    let (mut total, mut group, mut used) = (0_i128, 0_i128, 0);
    // «Миллион двести тысяч», но не «тысяча тысяч»: степень каждый раз меньше и со своим числом.
    let mut above = i128::MAX;
    // Каждое следующее слово младше прежнего: «двадцать пять», но не «пять двадцать».
    let mut floor = 1000;
    while let Some(word) = words.get(used) {
        if let Some(times) = power(word) {
            if times >= above || (group == 0 && used > 0) {
                return None;
            }
            above = times;
            total += group.max(1) * times;
            (group, floor) = (0, 1000);
        } else if let Some(n) = spoken(word) {
            let size = if n >= 100 {
                100
            } else if n >= 20 {
                10
            } else {
                1
            };
            // Десять…девятнадцать занимают и десятки, и единицы.
            let room = if (10..20).contains(&n) { 10 } else { size };
            if room >= floor {
                return None;
            }
            group += i128::from(n);
            floor = size;
        } else {
            break;
        }
        used += 1;
    }
    let value = (total + group) * ONE;
    (used > 0 && value <= MAX_UNITS).then_some((value, used))
}

/// «5 тысяч», «2 миллиона» после цифр.
fn grown(words: &[&str], value: i128, used: usize) -> Option<(i128, usize)> {
    let (value, used) = match words.get(used).and_then(|w| power(w)) {
        Some(times) => (value.checked_mul(times)?, used + 1),
        None => (value, used),
    };
    (value <= MAX_UNITS).then_some((value, used))
}

fn power(word: &str) -> Option<i128> {
    match word {
        "тысяча" | "тысячу" | "тысячи" | "тысяч" => Some(1_000),
        "миллион" | "миллиона" | "миллионов" => Some(1_000_000),
        _ => None,
    }
}

/// Слово-число до девятисот в любом падеже: «от двухсот», «больше восьмидесяти», «с тремя».
pub(crate) fn spoken(word: &str) -> Option<u32> {
    let known = match word {
        "одного" | "одной" | "одному" | "одним" => 1,
        "двух" | "двум" | "двумя" => 2,
        "трех" | "трем" | "тремя" => 3,
        "четырех" | "четырем" | "четырьмя" => 4,
        "пяти" | "пятью" => 5,
        "шести" | "шестью" => 6,
        "семи" => 7,
        "восьми" | "восемью" | "восьмью" => 8,
        "девяти" | "девятью" => 9,
        "десяти" | "десятью" => 10,
        "двадцати" | "двадцатью" => 20,
        "тридцати" | "тридцатью" => 30,
        "сорока" => 40,
        "пятидесяти" | "пятьюдесятью" => 50,
        "шестидесяти" | "шестьюдесятью" => 60,
        "семидесяти" | "семьюдесятью" => 70,
        "восьмидесяти" | "восемьюдесятью" => 80,
        "девяноста" => 90,
        "ста" => 100,
        "двухсот" | "двести" => 200,
        "трехсот" | "триста" => 300,
        "четырехсот" | "четыреста" => 400,
        "пятисот" | "пятьсот" => 500,
        "шестисот" | "шестьсот" => 600,
        "семисот" | "семьсот" => 700,
        "восьмисот" | "восемьсот" => 800,
        "девятисот" | "девятьсот" => 900,
        _ => 0,
    };
    if known > 0 {
        return Some(known);
    }
    // «Пятнадцати», «пятнадцатью».
    if let Some(stem) = word
        .strip_suffix("надцати")
        .or(word.strip_suffix("надцатью"))
    {
        return number_token(&format!("{stem}надцать"));
    }
    // Ноль и цифры здесь не складываются: «сто 5» услышано с ошибкой.
    number_token(word)
        .filter(|n| (1..=900).contains(n) && !word.starts_with(|c: char| c.is_ascii_digit()))
}

/// «125», «3,5», «1.25» в долях [`ONE`].
fn digits(word: &str) -> Option<i128> {
    let (whole, part) = word.split_once([',', '.']).unwrap_or((word, ""));
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let scale = u32::try_from(part.len()).ok()?;
    if whole.is_empty()
        || whole.len() > 12
        || scale > MAX_SCALE
        || !plain(whole)
        || !plain(part)
        || (part.is_empty() && word.len() != whole.len())
    {
        return None;
    }
    // «1.250» для одних дробь, для других тысяча двести пятьдесят: пусть решает мозг.
    if part.len() == 3 && !whole.trim_start_matches('0').is_empty() {
        return None;
    }
    let cents: i128 = if part.is_empty() {
        0
    } else {
        part.parse().ok()?
    };
    Some(whole.parse::<i128>().ok()? * ONE + cents * 10_i128.pow(MAX_SCALE - scale))
}
