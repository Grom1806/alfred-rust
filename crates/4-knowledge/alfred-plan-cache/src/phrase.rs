//! Фраза хозяина как шаблон: параметры вынуты, остальное сведено к фонетическому ключу.

use std::fmt::Write as _;

use alfred_fuzzy::phonetic_key;

/// Знак параметра в шаблоне фразы.
pub(crate) const SLOT: char = '\u{1}';

/// Фраза после разбора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Читаемый шаблон: слова в нижнем регистре, параметры как `{0}`, `{1}`.
    pub text: String,
    /// Фонетический ключ шаблона: по нему идёт сравнение.
    pub key: String,
    /// Значения параметров в порядке появления: слова в кавычках и числа.
    pub values: Vec<String>,
}

/// Закрывающая кавычка для открывающей.
const fn closing(open: char) -> Option<char> {
    match open {
        '«' => Some('»'),
        '“' | '„' => Some('”'),
        '"' => Some('"'),
        _ => None,
    }
}

/// Разобрать фразу: вынуть числа и тексты в кавычках, привести остальное к ключу.
#[must_use]
pub fn template(phrase: &str) -> Template {
    let mut words: Vec<String> = Vec::new();
    let mut values: Vec<String> = Vec::new();
    let mut cur = String::new();
    // Минус это знак, только если перед ним ничего нет: в «7-11» он разделяет.
    let mut apart = true;
    let mut chars = phrase.chars().peekable();
    let flush = |cur: &mut String, words: &mut Vec<String>| {
        if !cur.is_empty() {
            words.push(cur.to_lowercase());
            cur.clear();
        }
    };
    while let Some(c) = chars.next() {
        let alone = std::mem::replace(&mut apart, c.is_whitespace());
        if let Some(close) = closing(c) {
            flush(&mut cur, &mut words);
            let mut inner = String::new();
            let mut closed = false;
            for n in chars.by_ref() {
                if n == close {
                    closed = true;
                    break;
                }
                inner.push(n);
            }
            let inner = inner.trim();
            if closed && !inner.is_empty() {
                values.push(inner.to_owned());
                words.push(SLOT.to_string());
            }
            continue;
        }
        let minus =
            matches!(c, '-' | '−') && alone && chars.peek().is_some_and(char::is_ascii_digit);
        if minus || c.is_ascii_digit() && cur.is_empty() {
            let mut num = String::from(if minus { '-' } else { c });
            // «12,5», «10:30» и «23.12» это одно значение, а не два соседних.
            while let Some(d) = chars.next_if(char::is_ascii_digit).or_else(|| {
                let mut ahead = chars.clone();
                let joins = matches!(ahead.next(), Some('.' | ',' | ':'))
                    && ahead.next().is_some_and(|n| n.is_ascii_digit());
                joins.then(|| chars.next()).flatten()
            }) {
                num.push(d);
            }
            // Число, прилипшее к буквам («3д»), не параметр.
            if chars.peek().is_some_and(|n| n.is_alphabetic()) {
                cur.push_str(&num);
            } else {
                values.push(num);
                words.push(SLOT.to_string());
            }
            continue;
        }
        if c.is_alphanumeric() {
            cur.push(c);
        } else {
            flush(&mut cur, &mut words);
        }
    }
    flush(&mut cur, &mut words);
    let mut key = String::with_capacity(phrase.len());
    let mut text = String::with_capacity(phrase.len() + 8);
    let mut slot = 0;
    for w in &words {
        if !key.is_empty() {
            key.push(' ');
            text.push(' ');
        }
        if w.starts_with(SLOT) {
            key.push('#');
            let _ = write!(text, "{{{slot}}}");
            slot += 1;
        } else {
            phonetic_key(w, &mut key);
            text.push_str(w);
        }
    }
    Template { text, key, values }
}

/// Подставить значения в строку плана: `{0}` → первое значение и так далее.
/// `None`, если значения нет или в нём управляющий символ (перевод строки дал бы лишнюю команду).
pub(crate) fn fill(line: &str, values: &[String]) -> Option<String> {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find('}')?;
        let n: usize = tail[..end].parse().ok()?;
        let v = values.get(n)?;
        if v.chars().any(char::is_control) {
            return None;
        }
        out.push_str(v);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Кончается ли строка знаком минус, а не чертой промежутка, как в «7-11».
pub(crate) fn minus_at_end(line: &str) -> bool {
    let mut back = line.chars().rev();
    matches!(back.next(), Some('-' | '−')) && !back.next().is_some_and(char::is_alphanumeric)
}

/// Заменить значение `value` в строке на `{n}` там, где оно стоит отдельным словом.
pub(crate) fn parametrize(line: &str, value: &str, n: usize) -> String {
    if value.is_empty() {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut from = 0;
    while let Some(pos) = line[from..].find(value) {
        let start = from + pos;
        let end = start + value.len();
        let before = line[..start].chars().next_back();
        let after = line[end..].chars().next();
        out.push_str(&line[from..start]);
        // «12» внутри «12,5» это часть другого числа.
        let part = |edge: Option<char>, next: Option<char>| {
            matches!(edge, Some('.' | ',' | ':')) && next.is_some_and(|c| c.is_ascii_digit())
        };
        let number = value.ends_with(|c: char| c.is_ascii_digit());
        let signed =
            value.starts_with(|c: char| c.is_ascii_digit()) && minus_at_end(&line[..start]);
        if before.is_some_and(char::is_alphanumeric)
            || after.is_some_and(char::is_alphanumeric)
            || signed
            || number
                && (part(before, line[..start].chars().rev().nth(1))
                    || part(after, line[end..].chars().nth(1)))
        {
            out.push_str(value);
        } else {
            let _ = write!(out, "{{{n}}}");
        }
        from = end;
    }
    out.push_str(&line[from..]);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::assert_is_empty)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_quotes_become_slots() {
        let t = template("Поставь громкость 30");
        assert_eq!(t.text, "поставь громкость {0}");
        assert_eq!(t.values, ["30"]);
        let t = template("напиши «Привет, мир» и 2 раза");
        assert_eq!(t.text, "напиши {0} и {1} раза");
        assert_eq!(t.values, ["Привет, мир", "2"]);
    }

    #[test]
    fn same_phrase_with_other_value_has_same_key() {
        assert_eq!(
            template("поставь громкость 30").key,
            template("Поставь громкость 70!").key
        );
        assert_ne!(
            template("поставь громкость 30").key,
            template("поставь яркость 30").key
        );
    }

    #[test]
    fn phonetic_key_survives_misheard_words() {
        assert_eq!(
            template("открой блокнот").key,
            template("открой блакнот").key
        );
    }

    #[test]
    fn digits_glued_to_letters_stay_words() {
        let t = template("открой 3д макс");
        assert!(t.values.is_empty());
    }

    #[test]
    fn a_number_is_taken_whole() {
        for (phrase, value) in [
            ("поставь отступ -5", "-5"),
            ("поставь размер 12,5", "12,5"),
            ("напомни в 10:30", "10:30"),
        ] {
            assert_eq!(template(phrase).values, [value], "{phrase}");
        }
        assert_eq!(template("строки 7-11.").values, ["7", "11"]);
        assert_eq!(
            parametrize("set Размер = 12,5", "12", 0),
            "set Размер = 12,5"
        );
        // «-5» это другое число, а в «7-11» черта не знак.
        assert_eq!(parametrize("set X = -5", "5", 0), "set X = -5");
        assert_eq!(parametrize("type 7-11", "11", 1), "type 7-{1}");
        assert_eq!(
            parametrize("set Размер = 12, 5", "12", 0),
            "set Размер = {0}, 5"
        );
    }

    #[test]
    fn unclosed_quote_is_dropped_not_a_value() {
        let t = template("напиши «привет");
        assert!(t.values.is_empty());
    }

    #[test]
    fn fill_and_parametrize_round_trip() {
        let line = parametrize("set volume 30", "30", 0);
        assert_eq!(line, "set volume {0}");
        assert_eq!(
            fill(&line, &["55".into()]).as_deref(),
            Some("set volume 55")
        );
        // Часть другого числа не параметр.
        assert_eq!(parametrize("set volume 300", "30", 0), "set volume 300");
        assert_eq!(parametrize("type 30 30", "30", 1), "type {1} {1}");
    }

    #[test]
    fn fill_refuses_control_chars_and_missing_values() {
        assert!(fill("type {0}", &["a\nopen notepad".into()]).is_none());
        assert!(fill("type {1}", &["a".into()]).is_none());
        assert_eq!(fill("say привет", &[]).as_deref(), Some("say привет"));
    }
}
