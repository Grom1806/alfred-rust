//! Числа, набранные текстом: «1 850 руб.», «1.234,50», «15%». Чего не понять наверняка, не число.

/// Набранное число и что стояло рядом с ним.
#[derive(Debug, PartialEq)]
pub(crate) struct Typed {
    pub(crate) value: f64,
    pub(crate) percent: bool,
    pub(crate) currency: Option<&'static str>,
}

/// Концы и начала с деньгами; длинные раньше коротких.
const MONEY: [(&str, &str); 10] = [
    ("рублей", "₽"),
    ("рубля", "₽"),
    ("рубль", "₽"),
    ("руб.", "₽"),
    ("руб", "₽"),
    ("р.", "₽"),
    ("р", "₽"),
    ("₽", "₽"),
    ("€", "€"),
    ("$", "$"),
];

/// Валюта в виде ячейки: «#,##0 "₽"», «[$€-407] 0». Метка языка «[$-419]» не доллар.
pub(crate) fn money_of(format: &str) -> Option<&'static str> {
    let format = format.to_lowercase().replace("[$", "");
    [
        ("₽", "₽"),
        ("руб", "₽"),
        ("р.", "₽"),
        ("€", "€"),
        ("$", "$"),
    ]
    .into_iter()
    .find_map(|(mark, sign)| format.contains(mark).then_some(sign))
}

/// Число без денег и процента; пробелы ещё на месте.
fn bare(text: &str) -> (String, bool, Option<&'static str>) {
    let text = text.trim().to_lowercase().replace('−', "-");
    let percent = text.ends_with('%');
    let mut rest = text.trim_end_matches('%').trim();
    let mut currency = None;
    for (word, sign) in MONEY {
        let cut = rest
            .strip_suffix(word)
            .or_else(|| rest.strip_prefix(word).filter(|_| word == sign));
        if let Some(cut) = cut {
            (rest, currency) = (cut.trim(), Some(sign));
            break;
        }
    }
    (rest.to_owned(), percent, currency)
}

/// Целая часть: цифры подряд или тысячи по три через `by`. Код с нулём впереди не число.
fn whole(text: &str, by: impl Fn(char) -> bool) -> Option<String> {
    let groups: Vec<&str> = text.split(by).collect();
    let digits = |g: &&str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    let sized = groups.len() == 1
        || (groups[0].len() <= 3 && groups[1..].iter().all(|group| group.len() == 3));
    let joined = groups.concat();
    let coded = joined.len() > 1 && joined.starts_with('0');
    (groups.iter().all(digits) && sized && !coded).then_some(joined)
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{a0}' || c == '\''
}

/// Знак дробной части, если по этому тексту он ясен: «1 200,50» запятая, «1.200» неясно.
pub(crate) fn decimal_sign(text: &str) -> Option<char> {
    let (text, ..) = bare(text);
    let (comma, dot) = (text.rfind(','), text.rfind('.'));
    let (sign, at) = match (comma, dot) {
        (Some(c), Some(d)) if c > d => (',', c),
        (Some(_) | None, Some(d)) => ('.', d),
        (Some(c), None) => (',', c),
        (None, None) => return None,
    };
    let other = if sign == ',' { '.' } else { ',' };
    if text.matches(sign).count() > 1 {
        // Повторённый знак делит тысячи.
        return (!text.contains(other)).then_some(other);
    }
    let zero = matches!(text[..at].trim_start_matches('-'), "0");
    let sure = text.contains(other) || text[at + 1..].len() != 3 || zero;
    sure.then_some(sign)
}

/// Число из текста; `sign` это знак дробной части, ясный по остальному столбцу.
pub(crate) fn number(text: &str, sign: Option<char>) -> Option<Typed> {
    let (plain, percent, currency) = bare(text);
    let (minus, plain) = match plain.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, plain.as_str()),
    };
    let signed = plain.contains([',', '.']);
    let sign = match decimal_sign(plain).or(sign) {
        Some(sign) => sign,
        None if signed => return None,
        None => ',',
    };
    let other = if sign == ',' { '.' } else { ',' };
    let (left, fraction) = match plain.split_once(sign) {
        Some((left, fraction)) => (left, fraction),
        None => (plain, ""),
    };
    if !fraction.bytes().all(|b| b.is_ascii_digit()) || plain.ends_with(sign) {
        return None;
    }
    let left = if left.contains(other) {
        whole(left, |c| c == other)?
    } else {
        whole(left, is_space)?
    };
    // Больше пятнадцати цифр Excel не хранит: это номер счёта, а не число.
    if left.len() + fraction.len() > 15 {
        return None;
    }
    let value: f64 = format!("{left}.{fraction}0").parse().ok()?;
    let value = if minus { -value } else { value };
    Some(Typed {
        value: if percent { value / 100.0 } else { value },
        percent,
        currency,
    })
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn typed_numbers_are_read_and_codes_and_doubtful_ones_are_not() {
        for (text, value) in [
            ("1 850 руб.", 1850.0),
            ("1.234,50", 1234.5),
            ("1,234,567.5", 1_234_567.5),
            ("1.234.567", 1_234_567.0),
            ("990", 990.0),
            ("-12,5 ₽", -12.5),
            ("$1200", 1200.0),
            ("0,125", 0.125),
            ("15%", 0.15),
        ] {
            assert_eq!(number(text, None).map(|n| n.value), Some(value), "{text}");
        }
        for not in [
            "12 шт",
            "нет",
            "",
            "К-149",
            "1-2",
            "00123",
            "1.200",
            "1,200",
            "01.03.2026",
            "1.2.3",
            "12 5",
            "40817810099910004313",
            "12.",
            "р",
        ] {
            assert_eq!(number(not, None), None, "{not}");
        }
        // Что значит точка, подсказывает остальной столбец.
        let read = |sign| number("1.200", Some(sign)).map(|n| n.value);
        assert_eq!((read(','), read('.')), (Some(1200.0), Some(1.2)));
    }
}
