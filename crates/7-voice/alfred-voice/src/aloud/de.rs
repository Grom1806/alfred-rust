//! Немецкие числа словами: «14:30 Uhr», «am 24. Dezember», «12,50 €».

use super::figure::{Figure, Found, Said, Word, find, own_dot};

const LOW: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];
const TENS: [&str; 10] = [
    "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];
const MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// Что значит знак или сокращение за числом. Множественное у этих слов то же.
fn unit(sign: &str) -> Option<&'static str> {
    Some(match sign {
        "%" => "Prozent",
        "°" | "°C" => "Grad",
        "€" | "EUR" | "Euro" => "Euro",
        "$" | "USD" => "Dollar",
        "£" => "Pfund",
        "km/h" => "Kilometer pro Stunde",
        "km" => "Kilometer",
        "m" => "Meter",
        "cm" => "Zentimeter",
        "mm" => "Millimeter",
        "kg" => "Kilogramm",
        "g" => "Gramm",
        "l" => "Liter",
        "GB" => "Gigabyte",
        "MB" => "Megabyte",
        "kW" => "Kilowatt",
        _ => return None,
    })
}

fn at<'a>(list: &[&'a str], n: u64) -> &'a str {
    usize::try_from(n)
        .ok()
        .and_then(|n| list.get(n))
        .unwrap_or(&"")
}

/// Целое словами. `ein`: дальше слово или другое число, «eins» стоит только в конце.
fn cardinal(n: u64, ein: bool) -> String {
    match n {
        1 if ein => "ein".to_owned(),
        0..20 => at(&LOW, n).to_owned(),
        20..100 if n.is_multiple_of(10) => at(&TENS, n / 10).to_owned(),
        20..100 => format!("{}und{}", cardinal(n % 10, true), at(&TENS, n / 10)),
        100..1000 => joined(n / 100, "hundert", n % 100, ein),
        1000..1_000_000 => joined(n / 1000, "tausend", n % 1000, ein),
        _ => {
            let (many, rest) = (n / 1_000_000, n % 1_000_000);
            let head = match many {
                1 => "eine Million".to_owned(),
                _ => cardinal(many, true) + " Millionen",
            };
            match rest {
                0 => head,
                _ => format!("{head} {}", cardinal(rest, ein)),
            }
        }
    }
}

fn joined(many: u64, size: &str, rest: u64, ein: bool) -> String {
    let rest = if rest == 0 {
        String::new()
    } else {
        cardinal(rest, ein)
    };
    cardinal(many, true) + size + &rest
}

/// Год: «neunzehnhundertachtundneunzig».
fn year(n: u64) -> String {
    match n {
        1100..2000 => joined(n / 100, "hundert", n % 100, false),
        _ => cardinal(n, false),
    }
}

/// «vierundzwanzigsten»: окончание решает слово перед числом.
fn ordinal(n: u64, end: &str) -> Option<String> {
    let stem = match n {
        1 => "erst".to_owned(),
        3 => "dritt".to_owned(),
        7 => "siebt".to_owned(),
        8 => "acht".to_owned(),
        2..20 => cardinal(n, false) + "t",
        20..100 => cardinal(n, false) + "st",
        _ => return None,
    };
    Some(stem + end)
}

/// Окончание порядкового за артиклем. `None`: это слово порядкового не ждёт.
fn ending(before: &str) -> Option<&'static str> {
    match before {
        "der" | "die" | "das" => Some("e"),
        "am" | "den" | "dem" | "des" | "im" | "zum" | "zur" | "vom" | "beim" => Some("en"),
        _ => None,
    }
}

/// То же для дня перед месяцем: «bis 5. Mai», а сам по себе «Heute ist 5. Mai».
fn day_ending(before: &str) -> &'static str {
    match before {
        "bis" | "ab" | "seit" | "und" | "nach" | "vor" => "en",
        _ => ending(before).unwrap_or("er"),
    }
}

/// Месяц словом, в том числе сокращённый: «Dez.».
fn month(word: &str) -> Option<&'static str> {
    let is_short = |full: &str| word.chars().count() >= 3 && full.starts_with(word);
    match word {
        "Jänner" => Some("Jänner"),
        "Sept" => Some("September"),
        _ => MONTHS.into_iter().find(|full| is_short(full)),
    }
}

/// Точка после `before` стоит за числом порядка: «am 24. Dezember», «der 1. Preis». `next`: текст за
/// ней. `None`: слово ещё не пришло.
pub(crate) fn opens_date(before: &str, next: &str) -> Option<bool> {
    let mut back = before.split_whitespace().rev();
    let is_number = |w: &str| w.len() <= 2 && w.bytes().all(|b| b.is_ascii_digit());
    let is_latin = |w: &&str| w.chars().any(|c| c.is_ascii_alphabetic());
    let Some(word) = back.next().filter(|w| is_number(w)).and(back.next()) else {
        return Some(false);
    };
    if !is_latin(&word) {
        return Some(false);
    }
    if next.is_empty() {
        return None;
    }
    let name = next.split(|c: char| !c.is_alphabetic()).next()?;
    let is_cut = name.len() == next.len();
    let is_month = month(name).is_some() || is_cut && MONTHS.iter().any(|m| m.starts_with(name));
    Some(is_month || ending(&word.to_lowercase()).is_some())
}

/// Слово сразу перед числом `at`; через «Donnerstag, » смотрим дальше: «am Donnerstag, 24.».
fn word_before<'a>(words: &[Word<'a>], at: usize) -> &'a str {
    let near = at.checked_sub(1).map(|i| &words[i]);
    match near {
        Some(w) if w.after.is_empty() => w.core,
        Some(w) if w.after == "," && w.core.ends_with("tag") && at > 1 => words[at - 2].core,
        _ => "",
    }
}

/// Число словами. `None`: код его не узнал, пусть читает голос.
pub(super) fn say(words: &[Word<'_>], at: usize) -> Option<Said> {
    let found = find(words, at, true)?;
    let next = at + found.used;
    let after = words[next - 1].after;
    let beside = words
        .get(next)
        .filter(|_| after.is_empty())
        .map_or("", |w| w.core);
    let before = word_before(words, at).to_lowercase();
    let is_hour = beside == "Uhr";
    let said = |text: String, more: usize, dot: bool| {
        let sign = match found.lead {
            "-" | "−" | "–" => "minus ",
            "+" => "plus ",
            "№" | "#" => "Nummer ",
            _ => "",
        };
        Some(Said {
            text: sign.to_owned() + &text,
            used: found.used + more,
            dot,
        })
    };
    if let Some(until) = found.until {
        let (from, to) = (edge(found.figure)?, edge(until)?);
        return found
            .rest
            .is_empty()
            .then(|| said(format!("{from} bis {to}"), 0, false))?;
    }
    match found.figure {
        Figure::Date(hour, minute, None) if is_hour => {
            said(clock(hour, u64::try_from(minute).ok()?), 1, false)
        }
        Figure::Clock(hour, minute) if found.rest.is_empty() => {
            said(clock(hour, minute), usize::from(is_hour), false)
        }
        Figure::Date(day, number, year_said) if found.rest.is_empty() => {
            let day = ordinal(day, day_ending(&before))?;
            let year = year_said.map_or_else(String::new, |y| format!(" {}", year(y)));
            let month = MONTHS.get(number - 1)?;
            let dot = year_said.is_none() && own_dot(words, next - 1);
            said(format!("{day} {month}{year}"), 0, dot)
        }
        Figure::Count(day, "") if after == "." && found.rest.is_empty() && next < words.len() => {
            let word = words[next].core;
            if let Some(name) = month(word) {
                let day = ordinal(day, day_ending(&before))?;
                // «24. Dez. um neun».
                return said(format!("{day} {name}"), 1, own_dot(words, next));
            }
            let is_named = word.starts_with(char::is_uppercase) || word == "bis";
            let end = ending(&before).filter(|_| is_named)?;
            said(ordinal(day, end)?, 0, true)
        }
        Figure::Count(count, part) => {
            let (text, more) = counting(&found, beside, count, part)?;
            said(text, more, false)
        }
        _ => None,
    }
}

/// Край отрезка: «9–17 Uhr», «10:00–18:00».
fn edge(figure: Figure<'_>) -> Option<String> {
    match figure {
        Figure::Count(n, "") => Some(cardinal(n, false)),
        Figure::Clock(hour, minute) => Some(clock(hour, minute)),
        _ => None,
    }
}

fn clock(hour: u64, minute: u64) -> String {
    let hours = cardinal(hour, true) + " Uhr";
    match minute {
        0 => hours,
        _ => format!("{hours} {}", cardinal(minute, false)),
    }
}

/// Счёт, деньги и проценты: слова и сколько слов фразы занято за числом.
fn counting(found: &Found<'_>, beside: &str, count: u64, part: &str) -> Option<(String, usize)> {
    let sign = match (found.rest, found.lead) {
        ("", lead @ ("$" | "€" | "£")) => Some((lead, 0)),
        ("", _) => Some((beside, 1)),
        (rest, _) => Some((rest, 0)),
    };
    let named = sign.and_then(|(sign, used)| Some((unit(sign)?, used)));
    let coins: u64 = format!("{part:0<2}").parse().unwrap_or(0);
    if let Some((name @ ("Euro" | "Dollar"), used)) = named
        && part.len() <= 2
        && coins > 0
    {
        let coins = cardinal(coins, false);
        // «Zwölf Euro fünfzig», «neunundneunzig Cent».
        let text = match count {
            0 => format!("{coins} Cent"),
            _ => format!("{} {name} {coins}", cardinal(count, true)),
        };
        return Some((text, used));
    }
    let is_money = matches!(named, Some(("Euro" | "Dollar", _)));
    let mut text = if part.is_empty() || is_money {
        cardinal(count, named.is_some())
    } else {
        let digits = part.bytes().map(|b| at(&LOW, u64::from(b - b'0')));
        let digits: Vec<&str> = digits.collect();
        format!("{} Komma {}", cardinal(count, false), digits.join(" "))
    };
    if let Some((name, used)) = named {
        return Some((format!("{text} {name}"), used));
    }
    if !found.rest.is_empty() {
        return None;
    }
    if part.is_empty() && beside == "Uhr" {
        return Some((clock(count, 0), 1));
    }
    if part.is_empty() && (1100..2000).contains(&count) && found.used == 1 {
        return Some((year(count), 0));
    }
    // «1 Stunde» это «eine Stunde»; остальное по слову не видно.
    if count == 1 && part.is_empty() && beside.starts_with(char::is_uppercase) {
        text = ["e", "ung", "ei", "ion", "heit", "keit"]
            .iter()
            .any(|end| beside.ends_with(end))
            .then(|| "eine".to_owned())?;
    }
    Some((text, 0))
}
