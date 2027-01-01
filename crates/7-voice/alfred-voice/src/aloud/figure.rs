//! Число, как оно написано во фразе: счёт, время, дата, отрезок.

/// Слово фразы без знаков по краям.
pub(super) struct Word<'a> {
    pub(super) core: &'a str,
    pub(super) start: usize,
    pub(super) end: usize,
    /// Знаки между ним и следующим словом. Пусто: слова стоят рядом.
    pub(super) after: &'a str,
}

/// Чем заменить слова, начиная с этого.
pub(super) struct Said {
    pub(super) text: String,
    pub(super) used: usize,
    /// Точка за последним словом его часть: «руб.», «24. Dezember».
    pub(super) dot: bool,
}

/// Число фразы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Figure<'a> {
    /// Целое и цифры после запятой.
    Count(u64, &'a str),
    /// Часы и минуты.
    Clock(u64, u64),
    /// День, месяц с единицы и год.
    Date(u64, usize, Option<u64>),
}

/// Число вместе с тем, что к нему приписано.
pub(super) struct Found<'a> {
    /// Знак, валюта или «№» перед числом.
    pub(super) lead: &'a str,
    pub(super) figure: Figure<'a>,
    /// Другой край отрезка: «5–10».
    pub(super) until: Option<Figure<'a>>,
    /// «%», «-й», «ГБ».
    pub(super) rest: &'a str,
    /// Сколько слов заняло: «1 250 000» это три.
    pub(super) used: usize,
}

const DASHES: [char; 3] = ['-', '–', '—'];

pub(super) fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// Слова фразы. Одинокий знак тоже слово, но пустое.
pub(super) fn words(text: &str) -> Vec<Word<'_>> {
    let opens = |c: char| !c.is_alphanumeric() && !"+-−–№#$€£₽%°".contains(c);
    let closes = |c: char| !c.is_alphanumeric() && !"%°€$₽£".contains(c);
    let mut words: Vec<Word<'_>> = Vec::new();
    let mut seen = 0;
    for raw in text.split_whitespace() {
        let ahead = &text[seen..];
        let at = seen + ahead.len() - ahead.trim_start().len();
        seen = at + raw.len();
        let tail = raw.trim_start_matches(opens);
        let core = tail.trim_end_matches(closes);
        let start = at + raw.len() - tail.len();
        let core = if core
            .chars()
            .any(|c| c.is_alphanumeric() || "%°€$₽£".contains(c))
        {
            core
        } else {
            ""
        };
        words.push(Word {
            core,
            start,
            end: start + core.len(),
            after: "",
        });
    }
    for i in 0..words.len() {
        let until = words.get(i + 1).map_or(text.len(), |w| w.start);
        words[i].after = text[words[i].end..until].trim();
    }
    words
}

/// Цифры в начале строки вместе со знаками между ними, и всё остальное.
fn body(text: &str) -> (&str, &str) {
    let mut end = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let inside = matches!(c, '.' | ',' | ':') && i > 0;
        if is_digit(c) || inside && chars.peek().is_some_and(|(_, n)| is_digit(*n)) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    text.split_at(end)
}

fn plain(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Целое без лишних нулей впереди: «007» это имя, а длинный ряд цифр это код или телефон.
fn whole(text: &str) -> Option<u64> {
    let named = text.len() > 1 && text.starts_with('0');
    (plain(text) && text.len() <= 6 && !named).then(|| text.parse().ok())?
}

fn date(day: &str, month: &str, year: Option<&str>) -> Option<Figure<'static>> {
    let number = |s: &str, most: usize| -> Option<u64> {
        (plain(s) && s.len() <= most).then(|| s.parse().ok())?
    };
    let (day, month) = (number(day, 2)?, number(month, 2)?);
    let year = match year {
        Some(y) if y.len() == 2 => Some(2000 + number(y, 2)?),
        Some(y) if y.len() == 4 => Some(number(y, 4)?),
        Some(_) => return None,
        None => None,
    };
    let is_real = (1..=31).contains(&day) && (1..=12).contains(&month);
    is_real.then(|| Figure::Date(day, usize::try_from(month).unwrap_or(1), year))
}

fn clock(hour: &str, minute: &str) -> Option<Figure<'static>> {
    let (h, m) = (hour.parse().ok()?, minute.parse().ok()?);
    let is_real = hour.len() <= 2 && minute.len() == 2 && h <= 24 && m < 60;
    is_real.then_some(Figure::Clock(h, m))
}

/// Число из цифр и знаков между ними. Непонятное (версия, адрес, счёт матча) числом не считается.
fn figure(text: &str) -> Option<Figure<'_>> {
    if let Some((hour, minute)) = text.split_once(':') {
        return clock(hour, minute);
    }
    let parts: Vec<&str> = text.split('.').collect();
    match parts.as_slice() {
        [text] => {
            let (count, part) = text.split_once(',').unwrap_or((text, ""));
            let is_part = part.len() <= 3 && (part.is_empty() || plain(part));
            is_part.then_some(Figure::Count(whole(count)?, part))
        }
        // «1.12» бывает и версией, день в дате без года пишут двумя цифрами.
        [day, month] if day.len() == 2 && month.len() == 2 => {
            date(day, month, None).or_else(|| clock(day, month))
        }
        [day, month, year] => date(day, month, Some(year)),
        _ => None,
    }
}

/// «2026-12-24».
fn iso(text: &str) -> Option<Figure<'static>> {
    let parts: Vec<&str> = text.split('-').collect();
    match parts.as_slice() {
        [year, month, day] if year.len() == 4 && day.len() == 2 => date(day, month, Some(year)),
        _ => None,
    }
}

/// «1.250» и «1.250.000» у немцев это тысячи.
fn thousands(text: &str) -> Option<Figure<'_>> {
    let (count, part) = text.split_once(',').unwrap_or((text, ""));
    let mut groups = count.split('.');
    let first = groups.next().filter(|g| g.len() <= 3)?;
    let mut sum = whole(first).filter(|n| *n > 0)?;
    let mut many = 0;
    for group in groups {
        if group.len() != 3 || !plain(group) {
            return None;
        }
        sum = sum * 1000 + group.parse::<u64>().ok()?;
        many += 1;
    }
    let is_part = part.is_empty() || part.len() <= 2 && plain(part);
    ((1..=3).contains(&many) && is_part).then_some(Figure::Count(sum, part))
}

/// Точка за словом `at` его собственная, а не конец фразы: «руб. за штуку», «шт., молоко».
pub(super) fn own_dot(words: &[Word<'_>], at: usize) -> bool {
    let next = || {
        words
            .get(at + 1)
            .is_some_and(|w| w.core.starts_with(char::is_lowercase))
    };
    words[at].after.starts_with('.') && (words[at].after.len() > 1 || next())
}

/// Сколько слов подряд от этого начинаются с цифры: «8 800 555 35 35».
pub(super) fn run(words: &[Word<'_>], at: usize) -> usize {
    let mut used = 1;
    while words[at + used - 1].after.is_empty()
        && words
            .get(at + used)
            .is_some_and(|w| w.core.starts_with(is_digit))
    {
        used += 1;
    }
    used
}

/// «1 250 000» и «156 089,60»: тройки цифр через пробел.
fn spaced<'a>(words: &[Word<'a>], at: usize, first: &str) -> Option<(Figure<'a>, &'a str, usize)> {
    let many = run(words, at);
    let mut sum = whole(first).filter(|n| (1..1000).contains(n))?;
    for (i, word) in words[at + 1..at + many].iter().enumerate() {
        let (digits, rest) = body(word.core);
        let is_last = i + 2 == many;
        let (group, part) = digits.split_once(',').unwrap_or((digits, ""));
        let is_group = group.len() == 3 && plain(group) && (part.is_empty() || plain(part));
        if !is_group || !is_last && (!rest.is_empty() || !part.is_empty()) {
            return None;
        }
        sum = sum * 1000 + group.parse::<u64>().ok()?;
        if is_last {
            return (many <= 4).then_some((Figure::Count(sum, part), rest, many));
        }
    }
    None
}

/// Число, с которого начинается слово `at`. `german`: точка делит тысячи.
pub(super) fn find<'a>(words: &[Word<'a>], at: usize, german: bool) -> Option<Found<'a>> {
    let core = words[at].core;
    let digits = core.find(is_digit)?;
    let (lead, tail) = core.split_at(digits);
    if !matches!(
        lead,
        "" | "+" | "-" | "−" | "–" | "№" | "#" | "$" | "€" | "£" | "₽"
    ) {
        return None;
    }
    let (text, rest) = body(tail);
    let found = |figure, until, rest, used| Found {
        lead,
        figure,
        until,
        rest,
        used,
    };
    if let Some(figure) = iso(tail) {
        return Some(found(figure, None, "", 1));
    }
    let read = |text: &'a str| {
        let many = if german { thousands(text) } else { None };
        many.or_else(|| figure(text))
    };
    // Рядом стоят другие цифры: это одно число тройками либо телефон и код.
    let is_count = |w: &Word<'_>| {
        let digits = body(w.core).0;
        plain(digits.split_once(',').map_or(digits, |(count, _)| count))
    };
    let many = run(words, at);
    if rest.is_empty() && plain(text) && many > 1 && words[at + 1..at + many].iter().any(is_count)
        || many > 1 && lead == "+"
    {
        let (figure, rest, used) = spaced(words, at, text)?;
        return (lead != "+").then(|| found(figure, None, rest, used));
    }
    let figure = read(text)?;
    if let Some((other, rest)) = rest.strip_prefix(DASHES).map(body)
        && !other.is_empty()
    {
        return Some(found(figure, Some(read(other)?), rest, 1));
    }
    Some(found(figure, None, rest, 1))
}
