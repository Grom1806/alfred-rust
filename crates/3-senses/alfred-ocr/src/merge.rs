//! Один лист, несколько движков: лучшее по каждому слову.
//!
//! Замер на ПК 22.12: русский движок читает русский целиком и английский на 15 слов из 20,
//! английский на русском даёт мусор. Поэтому основа — русский: слово из кириллицы берётся
//! как есть, латинское заменяется чтением латинского движка с того же места.

use crate::types::{OcrLine, OcrResult, OcrWord, Rect};

/// Кириллические буквы, неотличимые на картинке от латинских, и их латинские двойники.
const TWINS: [(char, char); 22] = [
    ('А', 'A'),
    ('В', 'B'),
    ('Е', 'E'),
    ('К', 'K'),
    ('М', 'M'),
    ('Н', 'H'),
    ('О', 'O'),
    ('Р', 'P'),
    ('С', 'C'),
    ('Т', 'T'),
    ('У', 'Y'),
    ('Х', 'X'),
    ('а', 'a'),
    ('е', 'e'),
    ('о', 'o'),
    ('р', 'p'),
    ('с', 'c'),
    ('у', 'y'),
    ('х', 'x'),
    ('к', 'k'),
    ('З', '3'),
    ('б', '6'),
];

/// Что за слово прочитал русский движок.
#[derive(PartialEq)]
enum Script {
    /// Точно русское: есть буквы, которых в латинице нет.
    Cyrillic,
    /// Кириллица из одних двойников («ТЕХТ»): решает соседство.
    Twins,
    /// Латиница, цифры или смесь.
    Other,
}

fn script(word: &str) -> Script {
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    let cyr = word.chars().filter(|&c| is_cyrillic(c)).count();
    if letters == 0 || cyr * 5 < letters * 3 {
        Script::Other
    } else if word
        .chars()
        .filter(|&c| is_cyrillic(c))
        .all(|c| TWINS.iter().any(|&(t, _)| t == c))
    {
        Script::Twins
    } else {
        Script::Cyrillic
    }
}

fn is_cyrillic(c: char) -> bool {
    matches!(c, '\u{400}'..='\u{4ff}')
}

/// Доля площади меньшей рамки, накрытая пересечением, не меньше половины.
fn same_place(a: Rect, b: Rect) -> bool {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    w > 0.0 && h > 0.0 && w * h * 2.0 >= (a.w * a.h).min(b.w * b.h)
}

/// Латинское чтение того же места. Немецкий берётся, только если увидел умлаут или ß.
fn latin(others: &[OcrResult], at: Rect) -> Option<&OcrWord> {
    let found = |german: bool| {
        others
            .iter()
            .filter(|r| r.language.starts_with("de") == german)
            .flat_map(|r| &r.lines)
            .flat_map(|l| &l.words)
            .find(|w| same_place(w.rect, at))
    };
    match found(true) {
        Some(de) if de.text.chars().any(|c| "äöüÄÖÜß".contains(c)) => Some(de),
        de => found(false).or(de),
    }
}

/// Слить чтения разных языков. Строки только латинского движка добавляются, если там пусто.
#[must_use]
pub fn merge(results: Vec<OcrResult>) -> Vec<OcrLine> {
    let (ru, others): (Vec<_>, Vec<_>) = results
        .into_iter()
        .partition(|r| r.language.starts_with("ru"));
    let mut lines: Vec<OcrLine> = Vec::new();
    for line in ru.into_iter().flat_map(|r| r.lines) {
        let russian = line
            .words
            .iter()
            .any(|w| script(&w.text) == Script::Cyrillic);
        let words = line
            .words
            .into_iter()
            .map(|w| match script(&w.text) {
                Script::Cyrillic => w,
                Script::Twins if russian => w,
                _ => latin(&others, w.rect).cloned().unwrap_or(w),
            })
            .collect();
        lines.extend(OcrLine::from_words(words));
    }
    for line in others.into_iter().flat_map(|r| r.lines) {
        if !lines.iter().any(|l| same_place(l.rect, line.rect)) {
            lines.push(line);
        }
    }
    lines.sort_by(|a, b| {
        a.rect
            .y
            .total_cmp(&b.rect.y)
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(language: &str, words: &[(&str, f64, f64)]) -> OcrResult {
        let words = words
            .iter()
            .map(|&(text, x, y)| OcrWord {
                text: text.into(),
                rect: Rect {
                    x,
                    y,
                    w: 40.0,
                    h: 10.0,
                },
            })
            .collect();
        OcrResult {
            language: language.into(),
            lines: OcrLine::from_words(words).into_iter().collect(),
        }
    }

    fn texts(lines: &[OcrLine]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn russian_word_stays_latin_word_replaced() {
        let got = merge(vec![
            read("ru", &[("Слой", 0.0, 0.0), ("Ьауег", 50.0, 0.0)]),
            read("en-US", &[("Cnow", 0.0, 0.0), ("Layer", 50.0, 0.0)]),
        ]);
        // «Ьауег» — не двойники (Ь, г), поэтому остаётся русским чтением.
        assert_eq!(texts(&got), ["Слой Ьауег"]);
        let got = merge(vec![
            read("ru", &[("Слой", 0.0, 0.0), ("Ldyer", 50.0, 0.0)]),
            read("en-US", &[("Cnow", 0.0, 0.0), ("Layer", 50.0, 0.0)]),
        ]);
        assert_eq!(texts(&got), ["Слой Layer"]);
    }

    #[test]
    fn twins_follow_the_line() {
        let got = merge(vec![
            read("ru", &[("ТЕХТ", 0.0, 0.0)]),
            read("en-US", &[("TEXT", 0.0, 0.0)]),
        ]);
        assert_eq!(texts(&got), ["TEXT"]);
        let got = merge(vec![
            read("ru", &[("цвет", 0.0, 0.0), ("сор", 50.0, 0.0)]),
            read("en-US", &[("uBeT", 0.0, 0.0), ("cop", 50.0, 0.0)]),
        ]);
        assert_eq!(texts(&got), ["цвет сор"]);
    }

    #[test]
    fn german_only_with_umlaut_and_missed_lines_added() {
        let got = merge(vec![
            read("ru", &[("Gr6sse", 0.0, 0.0)]),
            read("en-US", &[("Grosse", 0.0, 0.0)]),
            read("de-DE", &[("Größe", 0.0, 0.0)]),
            read("en-US", &[("Extra", 0.0, 100.0)]),
        ]);
        assert_eq!(texts(&got)[0], "Größe");
        assert!(texts(&got).contains(&"Extra"));
    }
}
