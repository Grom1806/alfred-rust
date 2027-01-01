//! Числа словами. Цифры голос читает на языке, который угадал сам: немецкое «14:30 Uhr» звучало
//! по-русски, а модель `Flash v2.5` чисел вовсе не разбирает и просит слать слова.
//!
//! Время, даты, проценты, деньги и счёт пишутся словами того языка, на котором фраза. Чего код не
//! узнал (телефон, версия, «5 класс»), остаётся цифрами: такое голос читает сам, как и раньше.

use std::borrow::Cow;

use figure::{Word, run, words};

pub(crate) use de::opens_date;

mod de;
mod figure;
mod ru;
#[cfg(test)]
mod tests;

/// Язык фразы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tongue {
    /// Русский.
    #[default]
    Russian,
    /// Немецкий.
    German,
    /// Любой другой: его чисел словами не пишем.
    Other,
}

/// Буквы, которых в русском нет: украинские, белорусские, таджикские, казахские и другие.
const NOT_RUSSIAN: &str = "іїєґўқғҳҷӣӯәңөүұһ";
const GERMAN: [&str; 62] = [
    "der", "die", "das", "den", "dem", "ein", "eine", "einen", "einem", "einer", "und", "oder",
    "ist", "sind", "haben", "wird", "werden", "nicht", "kein", "keine", "auf", "aus", "bei", "bis",
    "um", "am", "im", "zum", "zur", "vom", "von", "mit", "nach", "ab", "seit", "ihr", "ihre",
    "ihren", "sie", "wir", "ich", "uhr", "prozent", "tag", "tage", "tagen", "stunden", "minuten",
    "woche", "wochen", "monat", "jahr", "jahre", "jahren", "termin", "heute", "morgen", "gestern",
    "mai", "dezember", "herr", "frau",
];
const ENGLISH: [&str; 20] = [
    "the", "of", "and", "is", "are", "at", "on", "to", "for", "with", "you", "your", "it", "this",
    "that", "from", "was", "will", "be", "by",
];

fn is_cyrillic(word: &Word<'_>) -> bool {
    word.core
        .chars()
        .any(|c| ('\u{400}'..='\u{4ff}').contains(&c))
}

fn is_latin(word: &Word<'_>) -> bool {
    word.core.chars().any(char::is_alphabetic) && !is_cyrillic(word)
}

/// На каком языке латинские слова. `None`: по ним не видно.
fn latin<'a>(words: impl Iterator<Item = &'a Word<'a>>) -> Option<Tongue> {
    let (mut german, mut english) = (0, 0);
    for word in words {
        let low = word.core.to_lowercase();
        german += i32::from(GERMAN.contains(&&*low) || low.contains(['ä', 'ö', 'ü', 'ß']));
        english += i32::from(ENGLISH.contains(&&*low));
    }
    match german.cmp(&english) {
        std::cmp::Ordering::Greater => Some(Tongue::German),
        std::cmp::Ordering::Less => Some(Tongue::Other),
        std::cmp::Ordering::Equal => None,
    }
}

/// Язык всей фразы. Без букв он тот же, что у прошлой, `before`.
fn whole(words: &[Word<'_>], before: Tongue) -> Tongue {
    if words.iter().any(is_cyrillic) {
        let foreign = |c: char| c.to_lowercase().any(|c| NOT_RUSSIAN.contains(c));
        let is_foreign = words.iter().any(|w| w.core.chars().any(foreign));
        return if is_foreign {
            Tongue::Other
        } else {
            Tongue::Russian
        };
    }
    if !words.iter().any(is_latin) {
        return before;
    }
    latin(words.iter()).unwrap_or(match before {
        Tongue::German => Tongue::German,
        _ => Tongue::Other,
    })
}

/// Язык места `at` во фразе на языке `phrase`: в русскую бывает вставлена немецкая, а имя латиницей
/// («Windows 11») языка не меняет.
fn there(words: &[Word<'_>], at: usize, phrase: Tongue) -> Tongue {
    if phrase != Tongue::Russian || !words.iter().any(is_latin) {
        return phrase;
    }
    let joined = |i: usize| words[i].after.is_empty();
    let is_beside = at > 0 && joined(at - 1) && is_cyrillic(&words[at - 1])
        || joined(at) && words.get(at + 1).is_some_and(is_cyrillic);
    let start = words[..at]
        .iter()
        .rposition(is_cyrillic)
        .map_or(0, |i| i + 1);
    let end = words[at..].iter().position(is_cyrillic);
    let near = &words[start..end.map_or(words.len(), |n| at + n)];
    match latin(near.iter()) {
        Some(Tongue::German) if !is_beside => Tongue::German,
        _ => phrase,
    }
}

/// Язык фразы, в том числе уже без цифр: им голос выбирают.
#[must_use]
pub fn tongue(text: &str, before: Tongue) -> Tongue {
    whole(&words(text), before)
}

/// Фраза для голоса и её язык. `before`: язык прошлой фразы, он решает, когда букв в этой нет.
#[must_use]
pub fn aloud(text: &str, before: Tongue) -> (Cow<'_, str>, Tongue) {
    let words = words(text);
    let phrase = whole(&words, before);
    if !text.contains(figure::is_digit) {
        return (Cow::Borrowed(text), phrase);
    }
    let mut out = String::with_capacity(text.len() * 2);
    let (mut told, mut at) = (0, 0);
    while let Some(word) = words.get(at) {
        let said = match there(&words, at, phrase) {
            Tongue::Russian => ru::say(&words, at),
            Tongue::German => de::say(&words, at),
            Tongue::Other => None,
        };
        let Some(said) = said else {
            // Телефон и код остаются цифрами целиком.
            at += if word
                .core
                .starts_with(|c: char| c.is_ascii_digit() || c == '+')
            {
                run(&words, at)
            } else {
                1
            };
            continue;
        };
        out.push_str(&text[told..word.start]);
        out.push_str(&said.text);
        at += said.used;
        told = words[at - 1].end;
        told += usize::from(said.dot);
    }
    out.push_str(&text[told..]);
    (Cow::Owned(out), phrase)
}
