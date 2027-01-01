//! Что хозяин назвал в просьбе и должно быть в готовой работе: числа и перечисленные строки.
//! Только разбор слов; мозг не спрашивается.

/// Число из просьбы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    /// Значение с учётом «тыс.» и «млн».
    pub value: f64,
    /// Названо процентом: на листе может лежать долей.
    pub percent: bool,
}

/// Что должно быть в работе.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// Числа-данные (не «5 строк», не «3 слайда», не год).
    pub numbers: Vec<Number>,
    /// Названия из перечисления «аренда 500, еда 300»: основы слов.
    pub labels: Vec<String>,
}

/// После числа: это счёт, а не данные.
const COUNTED: [&str; 16] = [
    "строк",
    "слайд",
    "столб",
    "колон",
    "месяц",
    "дней",
    "день",
    "дня",
    "год",
    "лет",
    "человек",
    "штук",
    "шт",
    "пункт",
    "лист",
    "раз",
];

/// После числа: это дата.
const MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

/// Перед числом: не название строки.
const NOT_LABEL: [&str; 24] = [
    "на",
    "по",
    "за",
    "в",
    "до",
    "от",
    "и",
    "с",
    "к",
    "из",
    "не",
    "топ",
    "сумма",
    "сумму",
    "бюджет",
    "всего",
    "итого",
    "около",
    "примерно",
    "это",
    "по-",
    "номер",
    "версия",
    "глава",
];

/// Слова и числа просьбы: «50 000» и «1,5» — одно число, «%» — отдельно.
fn words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.to_lowercase().replace('ё', "е").chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let numeric = word.starts_with(|c: char| c.is_ascii_digit());
        if c.is_alphanumeric() {
            // «50к»: буквы после цифр начинают новое слово.
            if numeric && !c.is_ascii_digit() {
                words.push(std::mem::take(&mut word));
            }
            word.push(c);
        } else if numeric && matches!(c, ',' | '.') && digit(i + 1) {
            word.push('.');
        } else if numeric
            && matches!(c, ' ' | '\u{a0}')
            && (1..=3).all(|n| digit(i + n))
            && !digit(i + 4)
        {
            // Разряды: «50 000».
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if matches!(c, '%' | ',' | ';' | ':') {
                words.push(c.to_string());
            }
        }
        i += 1;
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn multiplier(word: &str) -> Option<f64> {
    match word {
        "к" | "k" | "тыс" => Some(1e3),
        "млн" | "m" => Some(1e6),
        "млрд" => Some(1e9),
        w if w.starts_with("тысяч") => Some(1e3),
        w if w.starts_with("миллион") => Some(1e6),
        _ => None,
    }
}

/// Основа названия: окончания в просьбе и на листе расходятся.
fn stem(word: &str) -> String {
    let count = word.chars().count();
    word.chars().take(count.saturating_sub(2).max(3)).collect()
}

/// Разобрать просьбу.
#[must_use]
pub fn asked(request: &str) -> Asked {
    let words = words(request);
    let mut out = Asked::default();
    let mut labels = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let Ok(mut value) = word.parse::<f64>() else {
            continue;
        };
        let next = words.get(i + 1).map_or("", String::as_str);
        let scale = multiplier(next);
        value *= scale.unwrap_or(1.0);
        let percent = next == "%" || next.starts_with("процент");
        let prev = i.checked_sub(1).map_or("", |p| words[p].as_str());
        let counted = COUNTED.iter().any(|c| next.starts_with(c));
        let clock = |w: Option<&String>| w.is_some_and(|w| w.parse::<u32>().is_ok());
        // «15 декабря», «14:30», «топ 10» — не данные.
        let time = (next == ":" && clock(words.get(i + 2)))
            || (prev == ":" && clock(i.checked_sub(2).map(|p| &words[p])));
        let not_data = counted || time || prev == "топ" || MONTHS.contains(&next);
        let year = scale.is_none() && (1900.0..=2100.0).contains(&value) && value.fract() == 0.0;
        if not_data || year || (value < 10.0 && !percent) {
            continue;
        }
        out.numbers.push(Number { value, percent });
        // «аренда: 500» — название перед двоеточием.
        let named = if prev == ":" {
            i.checked_sub(2)
        } else {
            i.checked_sub(1)
        };
        if let Some(label) = named.map(|p| words[p].as_str())
            && label.chars().count() >= 2
            && label.chars().all(char::is_alphabetic)
            && !NOT_LABEL.contains(&label)
        {
            labels.push(stem(label));
        }
    }
    // Одна пара «слово число» — ещё не перечисление.
    if labels.len() >= 2 {
        out.labels = labels;
    }
    out
}

/// Есть ли названное число среди найденных (проценты — и долей, «тыс.» в шапке — и без тысяч).
#[must_use]
pub fn has_number(found: &[f64], wanted: Number, thousands: bool) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.abs().max(1.0);
    found.iter().any(|&f| {
        near(f, wanted.value)
            || (wanted.percent && near(f, wanted.value / 100.0))
            || (thousands && near(f * 1e3, wanted.value))
    })
}

/// Все числа текста: для заголовков и ячеек со словами.
#[must_use]
pub fn numbers_in(text: &str) -> Vec<f64> {
    let words = words(text);
    words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let next = words.get(i + 1).map_or("", String::as_str);
            w.parse::<f64>()
                .ok()
                .map(|v| v * multiplier(next).unwrap_or(1.0))
        })
        .collect()
}

/// Три числа подряд («занеси 12, 15 и 18») это данные и без названий. Номера («слайды 12, 15 и
/// 18»), даты и счёт («12, 15 и 18 декабря») нет.
fn lists_numbers(request: &str) -> bool {
    let words = words(request);
    let number = |w: &String| w.parse::<f64>().is_ok();
    let between = |w: &String| matches!(w.as_str(), "," | ";" | "и");
    let Some(first) = words.windows(5).position(|w| {
        number(&w[0]) && between(&w[1]) && number(&w[2]) && between(&w[3]) && number(&w[4])
    }) else {
        return false;
    };
    let mut last = first + 4;
    while words.get(last + 1).is_some_and(between) && words.get(last + 2).is_some_and(number) {
        last += 2;
    }
    let before = first.checked_sub(1).map_or("", |i| words[i].as_str());
    let after = words.get(last + 1).map_or("", String::as_str);
    let counts = |w: &str| COUNTED.iter().any(|c| w.starts_with(c));
    !(counts(before)
        || before.starts_with("страниц")
        || counts(after)
        || after == "числа"
        || MONTHS.contains(&after))
}

/// Чего из названного в просьбе нет в готовой работе. `texts` — всё написанное: тексты фигур и
/// слайдов, ячейки таблиц, подписи и значения диаграмм (числом или строкой, как есть).
#[must_use]
pub fn missing_from(request: &str, texts: &[&str]) -> Vec<String> {
    let want = asked(request);
    let found: Vec<f64> = texts.iter().flat_map(|t| numbers_in(t)).collect();
    let lower: Vec<String> = texts
        .iter()
        .map(|t| t.to_lowercase().replace('ё', "е"))
        .collect();
    let thousands = lower.iter().any(|t| t.contains("тыс"));
    let listed = !want.labels.is_empty() || lists_numbers(request);
    let numbers = want
        .numbers
        .iter()
        // Одинокое небольшое число чаще количество («на 15 учеников»), а не данные.
        .filter(|n| listed || n.percent || n.value >= 1000.0)
        .filter(|n| !has_number(&found, **n, thousands))
        .map(|n| format!("нет числа {}{}", n.value, if n.percent { "%" } else { "" }));
    let labels = want
        .labels
        .iter()
        .filter(|l| !lower.iter().any(|t| t.contains(l.as_str())))
        .map(|l| format!("нет строки «{l}…»"));
    numbers.chain(labels).collect()
}

#[cfg(test)]
mod tests {
    use super::{asked, missing_from};

    #[test]
    fn data_is_taken_from_the_request_and_counts_are_not() {
        let got =
            asked("Сделай бюджет на 2027 год: аренда 50 000, еда 30к, связь 1,5 тыс, 3 слайда");
        let values: Vec<f64> = got.numbers.iter().map(|n| n.value).collect();
        assert_eq!(values, [50_000.0, 30_000.0, 1_500.0]);
        assert_eq!(got.labels, ["арен", "еда", "свя"]);
        assert_eq!(asked("таблица на 12 месяцев, 5 строк").numbers, []);
        assert_eq!(asked("топ 10 стран на 15 декабря к 14:30").numbers, []);
        assert_eq!(asked("аренда: 500, еда: 300").labels, ["арен", "еда"]);
        let gone = missing_from("еда 300, такси 70", &["Расходы, тыс.", "Еда", "0.3"]);
        assert_eq!(gone, ["нет числа 70", "нет строки «так…»"]);
        // Количество не данные: иначе мозг вписал бы «15» в готовую таблицу.
        assert_eq!(missing_from("таблица на 15 учеников", &["Имя"]).len(), 0);
        assert_eq!(
            missing_from("занеси 12, 15 и 18", &["12", "18"]),
            ["нет числа 15"]
        );
        for not_data in [
            "поправь слайды 12, 15 и 18",
            "встречи 12, 15 и 18 декабря",
            "встречи 12, 15 и 18 числа",
        ] {
            assert_eq!(missing_from(not_data, &["Имя"]).len(), 0, "{not_data}");
        }
    }
}
