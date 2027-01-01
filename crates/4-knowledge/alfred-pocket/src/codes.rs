//! Коды входа в чужом тексте: спрятать от мозга и найти для кармана. Правило одно на оба дела.

use std::borrow::Cow;

/// Слова о коде входа или пароле: где угодно в слове, «Bestätigungscode» и «passcode» тоже.
const CODE_PARTS: &[&str] = &["code", "парол", "passwor", "kennwor", "token", "einmalpass"];
/// То же целыми словами.
const CODE_WORDS: &[&str] = &[
    "код",
    "кода",
    "коду",
    "кодом",
    "коде",
    "коды",
    "кодов",
    "pin",
    "tan",
    "mtan",
    "pushtan",
    "smstan",
    "otp",
    "пин",
    "вход",
    "входа",
    "логин",
    "login",
    "anmeldung",
];
/// На столько знаков в обе стороны от слова тянется число, похожее и на год или цену.
const NEAR: usize = 80;
/// И на столько похожее больше на код. Шесть цифр подряд прячутся на любом расстоянии.
const FAR: usize = 400;
/// Не дальше этого от слова стоит «:» или «=», за которым сам пароль.
const SIGN: usize = 40;

/// Заменить точками коды и пароли, если в тексте о них говорится: числа, слова из букв с цифрами
/// и то, что стоит после «пароль:». Пароль словом без знака перед ним узнать нельзя.
#[must_use]
pub fn hide_codes(text: &str) -> Cow<'_, str> {
    let chars: Vec<char> = text.chars().collect();
    let marks = code_marks(&chars);
    if marks.is_empty() {
        return Cow::Borrowed(text);
    }
    let near = |from: usize, to: usize, reach: usize| {
        marks
            .iter()
            .any(|&(a, b)| b.saturating_add(reach) >= from && to.saturating_add(reach) >= a)
    };
    let mut out = chars.clone();
    let mut hide = |from: usize, to: usize| {
        for c in out.get_mut(from..to).unwrap_or_default() {
            *c = '•';
        }
    };
    for (from, to, digits) in numbers(&chars) {
        let reach = match digits {
            6 => usize::MAX,
            5 | 7 | 8 => FAR,
            4 | 9 | 10 => NEAR,
            _ => continue,
        };
        if near(from, to, reach) {
            hide(from, to);
        }
    }
    for (from, to) in runs(&chars, char::is_whitespace) {
        let word = chars.get(from..to).unwrap_or_default();
        let mixed = word.iter().any(char::is_ascii_digit) && word.iter().any(|c| c.is_alphabetic());
        if (4..=40).contains(&word.len()) && mixed && near(from, to, FAR) {
            hide(from, to);
        }
    }
    for &(_, end) in &marks {
        if let Some((from, to)) = after_sign(&chars, end) {
            hide(from, to);
        }
    }
    Cow::Owned(out.into_iter().collect())
}

/// Куски текста между знаками `gap`: начало и конец.
fn runs(chars: &[char], gap: impl Fn(char) -> bool) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = None;
    for (i, c) in chars.iter().enumerate() {
        match (gap(*c), from) {
            (true, Some(start)) => {
                found.push((start, i));
                from = None;
            }
            (false, None) => from = Some(i),
            _ => {}
        }
    }
    found.extend(from.map(|start| (start, chars.len())));
    found
}

/// Говорится ли в тексте о коде входа или пароле.
#[must_use]
pub fn speaks_of_code(text: &str) -> bool {
    !code_marks(&text.chars().collect::<Vec<_>>()).is_empty()
}

/// Места слов о коде и пароле.
fn code_marks(chars: &[char]) -> Vec<(usize, usize)> {
    runs(chars, |c| !c.is_alphanumeric())
        .into_iter()
        .filter(|&(from, to)| {
            let word: String = chars.get(from..to).unwrap_or_default().iter().collect();
            let low = word.to_lowercase();
            CODE_WORDS.contains(&low.as_str()) || CODE_PARTS.iter().any(|p| low.contains(p))
        })
        .collect()
}

/// Числа и сколько в них цифр: «123 456» и «123-456» одно число.
fn numbers(chars: &[char]) -> Vec<(usize, usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let mut end = at;
        let mut digits = 0;
        while let Some(c) = chars.get(end) {
            let next = chars.get(end + 1).is_some_and(char::is_ascii_digit);
            if c.is_ascii_digit() {
                digits += 1;
            } else if digits == 0 || !matches!(c, ' ' | '-' | '\u{a0}') || !next {
                break;
            }
            end += 1;
        }
        if digits > 0 {
            found.push((at, end, digits));
        }
        at = end.max(at + 1);
    }
    found
}

/// Слово после «пароль:», «пароль от сети: », `token=`: до пробела или следующей части адреса.
fn after_sign(chars: &[char], end: usize) -> Option<(usize, usize)> {
    let tail = chars.get(end..)?;
    let sign = tail
        .iter()
        .take(SIGN)
        .take_while(|c| !matches!(c, '.' | '!' | '?' | '\n'))
        .position(|c| matches!(c, ':' | '=' | '—' | '–'))?;
    let from = sign
        + 1
        + tail
            .get(sign + 1..)?
            .iter()
            .position(|c| c.is_alphanumeric())?;
    let len = tail
        .get(from..)?
        .iter()
        .position(|c| c.is_whitespace() || matches!(c, '&' | '»' | '"'))
        .unwrap_or(tail.len() - from);
    Some((end + from, end + from + len))
}

/// Слова рядом с кодом, которым подтверждают деньги.
const MONEY: &[&str] = &["tan", "mtan", "pushtan", "smstan", "chiptan", "3d"];
/// То же по началу слова.
const MONEY_STARTS: &[&str] = &[
    "оплат",
    "платеж",
    "платёж",
    "перевод",
    "списан",
    "zahlung",
    "überweis",
    "payment",
    "purchase",
    "transaction",
    "покупк",
    "betrag",
];
/// Настолько ближе к слову «код» должно стоять число, чтобы второе не спутать с ним.
const CLEARLY: usize = 15;

/// Что нашлось в письме.
pub(crate) enum Found {
    One(String),
    /// Похожих на код несколько: угадывать нельзя.
    Unsure,
    /// Этим кодом подтверждают деньги.
    Money,
    None,
}

/// Найти в письме код входа.
pub(crate) fn find_code(text: &str) -> Found {
    let chars: Vec<char> = text.chars().collect();
    let word = |&(from, to): &(usize, usize)| -> String {
        let word: String = chars.get(from..to).unwrap_or_default().iter().collect();
        word.to_lowercase()
    };
    let mut marks: Vec<_> = code_marks(&chars)
        .into_iter()
        .filter(|m| {
            !["парол", "passwor", "kennwor"]
                .iter()
                .any(|p| word(m).contains(p))
        })
        .collect();
    // «Вход из Берлина» говорит о коде слабее, чем само слово «код».
    let weak = |w: &str| ["вход", "входа", "логин", "login", "anmeldung"].contains(&w);
    if marks.iter().any(|m| !weak(&word(m))) {
        marks.retain(|m| !weak(&word(m)));
    }
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    for (from, to, value) in candidates(&chars) {
        let gap = |&(a, b): &(usize, usize)| from.saturating_sub(b).max(a.saturating_sub(to));
        let Some(far) = marks.iter().map(gap).min() else {
            continue;
        };
        let reach = if value.len() < 6 { NEAR } else { FAR };
        if far > reach {
            continue;
        }
        match found.iter_mut().find(|(.., v)| *v == value) {
            Some(same) if same.0 > far => *same = (far, from, value),
            Some(_) => {}
            None => found.push((far, from, value)),
        }
    }
    found.sort_by_key(|(far, ..)| *far);
    let mut found = found.into_iter();
    let Some((far, at, value)) = found.next() else {
        return Found::None;
    };
    if found.next().is_some_and(|next| next.0 < far + CLEARLY) {
        return Found::Unsure;
    }
    let money = runs(&chars, |c| !c.is_alphanumeric())
        .iter()
        .filter(|(a, b)| b + NEAR >= at && at + value.len() + NEAR >= *a)
        .map(word)
        .any(|w| MONEY.contains(&w.as_str()) || MONEY_STARTS.iter().any(|s| w.starts_with(s)));
    if money {
        Found::Money
    } else {
        Found::One(value)
    }
}

/// Всё, что по виду может быть кодом: 4-8 цифр или заглавные буквы с цифрами. Адреса ссылок, годы,
/// номера с «#» и цены не в счёт.
fn candidates(chars: &[char]) -> Vec<(usize, usize, String)> {
    let mut found = Vec::new();
    let links: Vec<_> = runs(chars, char::is_whitespace)
        .into_iter()
        .filter(|&(from, to)| {
            let word: String = chars.get(from..to).unwrap_or_default().iter().collect();
            word.contains("://") || word.contains("www.") || word.contains('@')
        })
        .collect();
    let in_link = |at: usize| links.iter().any(|&(a, b)| (a..b).contains(&at));
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied().unwrap_or(' ');
    for (from, to, digits) in numbers(chars) {
        let value: String = chars[from..to]
            .iter()
            .filter(|c| c.is_ascii_digit())
            .collect();
        let before = at(from.checked_sub(1));
        let (after, then) = (at(Some(to)), at(Some(to + 1)));
        let part = before.is_alphanumeric()
            || after.is_alphanumeric()
            || matches!(before, '#' | '€' | '$' | '№' | '+')
            || matches!(after, '€' | '$' | '%')
            || (matches!(before, '.' | ',' | ':') && at(from.checked_sub(2)).is_ascii_digit())
            || (matches!(after, '.' | ',' | ':') && then.is_ascii_digit());
        let year = digits == 4 && (value.starts_with("19") || value.starts_with("20"));
        if (4..=8).contains(&digits) && !part && !year && !in_link(from) {
            found.push((from, to, value));
        }
    }
    for (from, to) in runs(chars, |c| !c.is_alphanumeric()) {
        let word = &chars[from..to];
        let mixed =
            word.iter().any(char::is_ascii_digit) && word.iter().any(char::is_ascii_uppercase);
        let plain = word
            .iter()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
        if (5..=10).contains(&word.len()) && mixed && plain && !in_link(from) {
            found.push((from, to, word.iter().collect()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{Found, find_code};

    #[test]
    fn finds_the_login_code_and_never_guesses() {
        for (text, want) in [
            (
                "Your GitHub launch code\n\n482913\n\n© 2026 GitHub, 94107 San Francisco",
                "482913",
            ),
            ("G-482913 is your Google verification code.", "482913"),
            (
                "Ihr Bestätigungscode: 48 29 13. Er gilt 10 Minuten",
                "482913",
            ),
            ("Код для входа 7KQ4F, никому его не говорите", "7KQ4F"),
            ("Подтверждение входа: 4829", "4829"),
            ("Код 482913. https://a.example/482914 Код 482913", "482913"),
            ("Пароль 482913", "нет"),
            ("Ваш заказ 482913 в пути", "нет"),
            ("Код 482913 или 555777", "не ясно"),
            ("Ihre pushTAN: 482913", "деньги"),
            ("Код 482913 для оплаты 20 €", "деньги"),
            ("Betrag: 20 EUR. Ihr Code: 482913", "деньги"),
            ("Your code is 482913. Keep your account secure.", "482913"),
        ] {
            let got = match find_code(text) {
                Found::One(code) => code,
                Found::Unsure => "не ясно".into(),
                Found::Money => "деньги".into(),
                Found::None => "нет".into(),
            };
            assert_eq!(got, want, "{text}");
        }
    }
}
