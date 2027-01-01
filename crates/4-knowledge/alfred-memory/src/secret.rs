//! Что в память не пишется никогда: пароли, коды, ключи, номера карт и счетов.

/// Начала слов, с которыми секретна вся фраза.
const NAMES: &[&str] = &[
    "password",
    "passwd",
    "passwort",
    "passcode",
    "kennwort",
    "geheimzahl",
    "token",
    "парол",
    "токен",
    "пинкод",
    "pincode",
];
/// За словом «код» этих начал не бывает у обычного кода программы.
const GATES: &[&str] = &[
    "подтвержд",
    "доступ",
    "домофон",
    "подъезд",
    "сейф",
    "карт",
    "смс",
    "sms",
    "безопасн",
    "двухфакторн",
    "входа",
    "разблокир",
];
/// «Код ошибки 404», «почтовый код 10115», «код программы».
const PLAIN: &[&str] = &["ошибк", "error", "почтов", "индекс", "товар", "программ"];
/// Цифр в номере карты и счёта.
const LONG_NUMBER: usize = 15;
/// Знаков в ключе вида `sk-…`.
const KEY: usize = 24;

/// Похож ли текст на секрет: пароль, пин, cvv/cvc, токен (по словам, чтобы «spin» и «пинг» не
/// попадали), код доступа, ключ, номер карты или счёта. Такое в память не пишется.
#[must_use]
pub fn is_sensitive(text: &str) -> bool {
    let low = text.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let starts = |list: &[&str]| words.iter().any(|w| list.iter().any(|p| w.starts_with(p)));
    let named = starts(NAMES)
        || words
            .iter()
            .any(|w| matches!(*w, "pin" | "пин" | "cvv" | "cvc" | "cvv2" | "iban"));
    let code = words.iter().any(|w| {
        matches!(
            *w,
            "код" | "кода" | "коду" | "кодом" | "коды" | "code" | "шифр"
        )
    });
    let digits = |w: &&str| w.chars().filter(char::is_ascii_digit).count();
    let number = words.iter().map(digits).sum::<usize>() >= 3;
    let key = starts(&["ключ", "key"]) && starts(&["api", "апи", "секретн", "secret", "доступ"]);
    named
        || (code && !starts(PLAIN) && (number || starts(GATES)))
        || key
        || long_number(&low)
        || low.split_whitespace().any(looks_like_key)
}

/// Номер карты, счёта: длинный ряд цифр, пусть и с пробелами или дефисами.
fn long_number(text: &str) -> bool {
    let mut run = 0;
    for c in text.chars() {
        match c {
            '0'..='9' => run += 1,
            ' ' | '-' | '\u{a0}' => {}
            _ => run = 0,
        }
        if run >= LONG_NUMBER {
            return true;
        }
    }
    false
}

/// Длинная латиница вперемешку с цифрами. Адреса страниц такими бывают, они не в счёт.
fn looks_like_key(word: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '=');
    word.len() >= KEY
        && word.chars().all(plain)
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}
