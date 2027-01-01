//! Код входа или подтверждения среди чисел окна ошибки. Номера ошибок остаются: по ним объясняют.

use std::ops::Range;

/// На столько слов в обе стороны число относится к подписи.
const REACH: usize = 8;

/// После этих слов число это номер ошибки.
const ERROR: &[&str] = &[
    "ошибк",
    "сбо",
    "error",
    "fehler",
    "выхода",
    "exit",
    "возврат",
    "return",
    "заверш",
    "событи",
    "event",
    "stop",
    "hresult",
    "status",
    "состояни",
    "win32",
    "установщик",
    "installer",
];
/// Один раз приходит в сообщении.
const ONCE: &[&str] = &[
    "подтвержд",
    "активац",
    "activation",
    "однораз",
    "verif",
    "bestätig",
    "einmal",
    "otp",
    "sms",
    "смс",
];
/// Код назван хозяйским или его просят ввести.
const OWN: &[&str] = &[
    "ваш",
    "your",
    "ihr",
    "dein",
    "введ",
    "eingeb",
    "никому",
    "отправ",
    "gesendet",
    "вход",
    "войти",
    "аккаунт",
    "account",
    "konto",
    "confirm",
    "login",
    "безопасн",
    "security",
];
/// То же целыми словами: «enter», но не «enterprise».
const OWN_WORDS: &[&str] = &["enter", "sent", "sign"];
const CODE: &[&str] = &[
    "код",
    "кода",
    "коду",
    "кодом",
    "коде",
    "коды",
    "пин",
    "pin",
    "tan",
    "kode",
];
/// Кончаются на «code», но говорят не о нём.
const NOT_CODE: &[&str] = &["unicode", "encode", "decode", "barcode"];

/// Слово текста: буквы и цифры, внутри бывает дефис.
struct Word {
    at: Range<usize>,
    low: String,
    /// Номер фразы.
    phrase: usize,
}

/// Чем слово приходится числу рядом.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Error,
    Once,
    Code,
    Other,
}

fn starts(low: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| low.starts_with(s))
}

impl Word {
    fn kind(&self) -> Kind {
        let low = &*self.low;
        if ERROR.iter().any(|s| low.contains(s)) {
            Kind::Error
        } else if starts(low, ONCE) || low == "pin" || low.starts_with("pin-") {
            Kind::Once
        } else if CODE.contains(&low) || low.ends_with("code") && !NOT_CODE.contains(&low) {
            Kind::Code
        } else {
            Kind::Other
        }
    }

    fn own(&self) -> bool {
        starts(&self.low, OWN) || starts(&self.low, ONCE) || OWN_WORDS.contains(&&*self.low)
    }

    fn digits(&self) -> usize {
        self.low.bytes().filter(u8::is_ascii_digit).count()
    }

    /// Число: «482913», «482-913», «G-482913».
    fn number(&self) -> bool {
        let letters = self.low.chars().filter(|c| c.is_alphabetic()).count();
        self.digits() > 0 && (letters == 0 || letters <= 2 && self.low.contains('-'))
    }
}

/// Текст с точками на месте кодов.
pub(super) fn hide(text: &str) -> String {
    let words = split(text);
    let mut out = String::with_capacity(text.len());
    let (mut done, mut i) = (0, 0);
    while i < words.len() {
        let long = joined(text, &words, i);
        if secret(text, &words, i, long) {
            out.push_str(&text[done..words[i].at.start]);
            out.push_str("•••");
            done = words[i + long - 1].at.end;
        }
        i += long;
    }
    out.push_str(&text[done..]);
    out
}

fn split(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut phrase = 0;
    let mut last = 0;
    let mut from = None;
    let ends = text.char_indices().chain([(text.len(), ' ')]);
    for (i, c) in ends {
        let inner = c == '-' && from.is_some();
        match (c.is_alphanumeric() || inner, from) {
            (true, None) => from = Some(i),
            (false, Some(start)) => {
                let between = &text[last..start];
                let upper = text[start..].starts_with(char::is_uppercase);
                if between.contains(['.', '!', '?', ';']) && between.contains(char::is_whitespace)
                    || between.contains('\n') && upper
                {
                    phrase += 1;
                }
                let word = text[start..i].trim_end_matches('-');
                words.push(Word {
                    at: start..start + word.len(),
                    low: word.to_lowercase(),
                    phrase,
                });
                last = start + word.len();
                from = None;
            }
            _ => {}
        }
    }
    words
}

/// Сколько слов занимает число: «482 913» и «48 29 13» это одно.
fn joined(text: &str, words: &[Word], i: usize) -> usize {
    let size = words[i].low.len();
    let groups = match size {
        2 => 3,
        3 => 2,
        _ => return 1,
    };
    let Some(all) = words.get(i..i + groups) else {
        return 1;
    };
    let even = all
        .iter()
        .all(|w| w.low.len() == size && w.digits() == size);
    let near = |p: &[Word]| text[p[0].at.end..p[1].at.start].trim().is_empty();
    if even && all.windows(2).all(near) {
        groups
    } else {
        1
    }
}

fn secret(text: &str, words: &[Word], i: usize, long: usize) -> bool {
    let word = &words[i];
    let digits: usize = words[i..i + long].iter().map(Word::digits).sum();
    if !(4..=12).contains(&word.low.len().max(digits)) || digits == 0 || word.low.starts_with("0x")
    {
        return false;
    }
    // Часть версии или пути: «10.0.19041», «D:\2024\».
    let part = |c: char| matches!(c, '.' | '\\' | '/' | '_');
    let after = text[words[i + long - 1].at.end..].strip_prefix(part);
    if text[..word.at.start].ends_with(part)
        || after.is_some_and(|rest| rest.starts_with(char::is_alphanumeric))
    {
        return false;
    }
    let number = word.number();
    // Номер ошибки Windows без «0x»: 80070005. И дата.
    let known = digits == 8 && (word.low.starts_with("80") || word.low.contains('-'));
    if number && (!(4..=8).contains(&digits) || known) {
        return false;
    }
    let Some(label) = label(words, i, long) else {
        return false;
    };
    if words[label].kind() == Kind::Once {
        return number;
    }
    let own = words
        .iter()
        .any(|w| w.phrase == words[label].phrase && w.own());
    if number {
        // Номера ошибок Windows короче шести цифр: такой прячется, только если код хозяйский.
        digits >= 6 || own
    } else {
        // «Ваш код: 4F7K2Q»: буквы с цифрами только сразу за подписью.
        own && label < i && i - label <= 2
    }
}

/// Подпись числа: ближайшая перед ним, а без неё следующая в той же фразе. `None`: подписи нет или
/// это номер ошибки.
fn label(words: &[Word], i: usize, long: usize) -> Option<usize> {
    let kind = |j: usize| words[j].kind();
    let error =
        |j: Option<usize>| j.is_some_and(|j| words.get(j).is_some_and(|w| w.kind() == Kind::Error));
    for j in (i.saturating_sub(REACH)..i).rev() {
        match kind(j) {
            // «Ошибка входа. 482913 ваш код»: ошибка осталась в прошлой фразе.
            Kind::Error if words[j].phrase != words[i].phrase => break,
            Kind::Error => return None,
            // «Error code 1603».
            Kind::Code if error(j.checked_sub(1)) => return None,
            Kind::Code | Kind::Once => return Some(j),
            Kind::Other => {}
        }
    }
    for j in i + long..words.len().min(i + long + REACH) {
        if words[j].phrase != words[i].phrase {
            break;
        }
        match kind(j) {
            Kind::Error => return None,
            Kind::Code if error(Some(j + 1)) => return None,
            Kind::Code | Kind::Once => return Some(j),
            Kind::Other => {}
        }
    }
    None
}
