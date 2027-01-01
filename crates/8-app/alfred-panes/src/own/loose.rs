//! Описание окна пишет ИИ, и пишет по-разному: число строкой, одну вещь вместо списка, поле рядом с
//! частью, а не внутри. Здесь из такого достаются слова, числа и время.

use serde_json::{Map, Value};

/// Слова: строка, число, несколько строк столбиком.
pub(crate) fn words(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.replace("**", "").trim().to_owned(),
        Value::Number(number) => number.to_string().replace('.', ","),
        Value::Array(rows) => {
            let rows: Vec<_> = rows.iter().filter_map(words).collect();
            rows.join("\n")
        }
        Value::Null | Value::Bool(_) | Value::Object(_) => return None,
    };
    Some(text).filter(|text| !text.is_empty())
}

/// Число: само или строкой, с пробелами между разрядами и с единицей на конце.
pub(crate) fn number(value: &Value) -> Option<f64> {
    let made = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let mut made = String::new();
            for sign in text.chars() {
                match sign {
                    '0'..='9' => made.push(sign),
                    '-' | '−' if made.is_empty() => made.push('-'),
                    '.' | ',' if !made.is_empty() && !made.contains('.') => made.push('.'),
                    sign if sign.is_whitespace() => {}
                    // «около 40»: до числа могут стоять слова, после него только единица.
                    _ if made.trim_start_matches('-').is_empty() => made.clear(),
                    _ => break,
                }
            }
            made.trim_end_matches('.').parse().ok()
        }
        _ => None,
    };
    made.filter(|made| made.is_finite())
}

/// Секунды: число, «10:00», «1:30:00», «10 мин», «1 ч 30 мин».
pub(crate) fn secs(value: &Value) -> Option<f64> {
    let Value::String(text) = value else {
        return number(value);
    };
    if text.contains(':') {
        let mut parts = text.split(':');
        return parts.try_fold(0.0, |all, part| {
            part.trim().parse::<f64>().ok().map(|n| all * 60.0 + n)
        });
    }
    let mut rest = text.as_str();
    let mut all = None;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        rest = &rest[at..];
        let part = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
        let end = rest.find(|c: char| !part(c)).unwrap_or(rest.len());
        let count: f64 = rest[..end].replace(',', ".").parse().ok()?;
        rest = rest[end..].trim_start();
        let unit = match rest.chars().next() {
            Some('ч' | 'Ч' | 'h') => 3_600.0,
            Some('м' | 'М' | 'm') => 60.0,
            _ => 1.0,
        };
        all = Some(all.unwrap_or(0.0) + count * unit);
    }
    all
}

/// Насколько сдвинуть время: «60», «-1 мин».
pub(crate) fn shift(value: &Value) -> Option<f64> {
    let is_less = value
        .as_str()
        .is_some_and(|text| text.trim_start().starts_with(['-', '−']));
    let by = secs(value)?;
    Some(if is_less { -by.abs() } else { by })
}

/// Названо ли время, а не просто число: «5 мин», «1:30».
pub(crate) fn is_time(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        let unit = |word: &str| {
            let word = word
                .trim_start_matches(|c: char| !c.is_alphabetic())
                .to_lowercase();
            let units = ["мин", "сек", "час", "min", "sec", "hour"];
            units.iter().any(|unit| word.starts_with(unit))
                || matches!(&*word, "ч" | "м" | "с" | "h" | "m" | "s")
        };
        text.contains(':') || text.split_whitespace().any(unit)
    })
}

/// Да или нет: само, словом или числом.
pub(crate) fn yes(value: &Value) -> bool {
    match value {
        Value::Bool(yes) => *yes,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => matches!(&*text.to_lowercase(), "true" | "да" | "yes" | "1"),
        _ => false,
    }
}

/// Всё, что перечислено; одна вещь это список из неё одной.
pub(crate) fn many(value: &Value) -> &[Value] {
    match value {
        Value::Array(all) => all,
        Value::Null => &[],
        one => std::slice::from_ref(one),
    }
}

/// Часть, как её прислали: главное значение и поля. Поля лежат внутри него или рядом с ним.
#[derive(Clone, Copy)]
pub(super) struct Raw<'a> {
    pub(super) main: &'a Value,
    pub(super) beside: &'a Map<String, Value>,
}

impl<'a> Raw<'a> {
    /// Главное значение, если это не набор полей.
    pub(super) fn plain(self) -> Option<&'a Value> {
        (!self.main.is_object() && !self.main.is_null()).then_some(self.main)
    }

    /// Поле под любым из этих имён.
    pub(super) fn get(self, names: &[&str]) -> Option<&'a Value> {
        let own = self.main.as_object();
        let known = names.iter().find_map(|name| {
            let own = own.and_then(|own| own.get(*name));
            own.or_else(|| self.beside.get(*name))
        });
        known.filter(|value| !value.is_null())
    }

    /// Главное значение или поле.
    pub(super) fn any(self, names: &[&str]) -> Option<&'a Value> {
        self.plain().or_else(|| self.get(names))
    }

    pub(super) fn words(self, names: &[&str]) -> Option<String> {
        self.get(names).and_then(words)
    }

    pub(super) fn number(self, names: &[&str]) -> Option<f64> {
        self.get(names).and_then(number)
    }

    /// Как часть называется.
    pub(super) fn name(self) -> String {
        self.words(&["name", "title", "label"]).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_and_times_are_read_however_they_are_written() {
        let numbers = [
            (json!(40), 40.0),
            (json!("40%"), 40.0),
            (json!("8 432"), 8_432.0),
            (json!("3,5 кг"), 3.5),
            (json!("около 12 из 40"), 12.0),
            (json!("−7"), -7.0),
        ];
        for (from, to) in numbers {
            assert_eq!(number(&from), Some(to), "{from}");
        }
        let times = [
            (json!(600), 600.0),
            (json!("600"), 600.0),
            (json!("10:00"), 600.0),
            (json!("1:30:00"), 5_400.0),
            (json!("10 мин"), 600.0),
            (json!("1 ч 30 мин"), 5_400.0),
            (json!("45 секунд"), 45.0),
        ];
        for (from, to) in times {
            assert_eq!(secs(&from), Some(to), "{from}");
        }
        for odd in [json!("скоро"), json!(null), json!([1])] {
            assert_eq!((number(&odd), secs(&odd)), (None, None), "{odd}");
        }
    }
}
