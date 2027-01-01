//! Заменить метками значения, которые уже стоят на экране: после вставки форма показывает их сама.

use std::borrow::Cow;

use crate::{Label, Mine, Part};

/// Столько знаков, не букв и не цифр, может стоять внутри значения: `+49 (0) 151`.
const GAP: usize = 4;
/// По стольким последним цифрам узнаётся телефон, записанный с кодом страны или без него.
const PHONE_TAIL: usize = 8;
/// Длинную подпись экран обрезает. Столько первых знаков значения перед «…» его уже выдают.
const CUT: usize = 5;

/// Что искать в тексте: только буквы и цифры, строчными.
pub(crate) struct Needle {
    chars: Vec<char>,
    label: Label,
    /// Спереди может стоять ещё кусок того же номера.
    tail: bool,
}

impl Needle {
    pub(crate) fn new(value: &str, label: Label) -> Self {
        Self {
            chars: plain(value),
            label,
            tail: false,
        }
    }

    /// В каком виде это данное может стоять на странице.
    pub(crate) fn of_part(part: Part, value: &str) -> Vec<Self> {
        let label = || Label::Mine(Mine::One(part));
        let mut all = vec![Self::new(value, label())];
        match part {
            Part::Phone => {
                let digits = plain(value);
                if let Some(from) = digits.len().checked_sub(PHONE_TAIL) {
                    all.push(Self {
                        chars: digits[from..].to_vec(),
                        label: label(),
                        tail: true,
                    });
                }
            }
            // Так почта стоит в адресе страницы.
            Part::Email => all.push(Self::new(&value.replace('@', "%40"), label())),
            Part::BirthDate => {
                let mut turned: Vec<&str> = value
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|p| !p.is_empty())
                    .collect();
                turned.reverse();
                all.push(Self::new(&turned.join(" "), label()));
            }
            _ => {}
        }
        all
    }

    /// Где кончается совпадение, начатое на `from`.
    fn end(&self, text: &[char], from: usize) -> Option<usize> {
        let mut at = from;
        for (i, want) in self.chars.iter().enumerate() {
            let after = at;
            while i > 0 && at < after + GAP && text.get(at).is_some_and(|c| !c.is_alphanumeric()) {
                at += 1;
            }
            if text.get(at).copied().map(low) != Some(*want) {
                let cut = text.get(after..at)?.iter().position(|c| *c == '…')?;
                return (i >= CUT).then_some(after + cut);
            }
            at += 1;
        }
        let ends = !text.get(at).is_some_and(|c| c.is_alphanumeric());
        (!self.chars.is_empty() && ends).then_some(at)
    }

    /// Где начинается: у телефона вместе с тем, что стоит перед последними цифрами.
    fn start(&self, text: &[char], from: usize) -> Option<usize> {
        if !self.tail {
            let inside = from
                .checked_sub(1)
                .is_some_and(|i| text[i].is_alphanumeric());
            return (!inside).then_some(from);
        }
        let mut start = from;
        for i in (0..from).rev() {
            if text[i].is_ascii_digit() || text[i] == '+' {
                start = i;
            } else if !matches!(text[i], ' ' | '\u{a0}' | '-' | '(' | ')' | '/') || start > i + 3 {
                break;
            }
        }
        Some(start)
    }
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn plain(value: &str) -> Vec<char> {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(low)
        .collect()
}

/// Текст с метками вместо значений. `Cow::Borrowed`: ничего из кармана в нём нет.
pub(crate) fn mask<'a>(text: &'a str, needles: &[Needle]) -> Cow<'a, str> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<(usize, usize, &Label)> = Vec::new();
    for needle in needles {
        for from in 0..chars.len() {
            if let Some(end) = needle.end(&chars, from)
                && let Some(start) = needle.start(&chars, from)
            {
                spans.push((start, end, &needle.label));
            }
        }
    }
    if spans.is_empty() {
        return Cow::Borrowed(text);
    }
    spans.sort_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, label) in spans {
        if start >= at {
            out.extend(&chars[at..start]);
            out.push_str(&label.to_string());
        }
        // Нахлёст двух значений: хвост второго тоже не показывать.
        at = at.max(end);
    }
    out.extend(&chars[at..]);
    Cow::Owned(out)
}
