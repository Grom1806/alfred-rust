//! На какой день просят напомнить: «в пятницу», «5 января», «каждый день», «по средам».
//!
//! День берётся, только когда ясно, что это срок, а не слова о деле: «в 9 сдать отчёт в пятницу»
//! можно понять двояко, и решает мозг, а его ответ сверяется с названными днями ([`fits`]).

use alfred_domain::{RemindDay, WhichWeek};

use super::number_token;
use super::waits::{Word, any, index};
use super::world::{ClockTime, clock_time, ordinal_gen, strip_lead};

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
/// Начала дней недели: «понедельник(ам)», «среду», «средам».
const WEEK: [&[&str]; 7] = [
    &["понедельник"],
    &["вторник"],
    &["среда", "среду", "среды", "средам"],
    &["четверг"],
    &["пятниц"],
    &["суббот"],
    &["воскресень"],
];
const TEENS: [&str; 7] = [
    "тринадцатого",
    "четырнадцатого",
    "пятнадцатого",
    "шестнадцатого",
    "семнадцатого",
    "восемнадцатого",
    "девятнадцатого",
];
const EVERY: &[&str] = &["каждый", "каждое", "каждую", "каждые", "каждого"];
/// Повтор, который расписание не умеет.
const TOO_RARE: &[&str] = &[
    "месяц",
    "месяца",
    "год",
    "года",
    "неделю",
    "недели",
    "ночь",
    "выходные",
    "праздник",
    "час",
    "полчаса",
    "минуту",
];
/// После этих слов идёт текст напоминания.
const ABOUT: &[&str] = &[
    "что",
    "про",
    "насчет",
    "о",
    "об",
    "за",
    "к",
    "до",
    "с",
    "со",
    "от",
];
const LEAD: &[&str] = &["мне", "меня", "пожалуйста", "нам", "и"];

/// После этих слов «на пятницу» и «пятого» ещё срок, а не слова о деле («план на пятницу»).
const BEFORE: &[&str] = &[
    "напомни",
    "напомните",
    "напомнить",
    "напоминай",
    "разбуди",
    "будильник",
    "напоминание",
    "утра",
    "дня",
    "вечера",
    "часов",
];

/// Половина суток, названная вместе с повтором: «каждое утро».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Half {
    Any,
    Morning,
    Evening,
}

/// Срок в словах `[from, to)`. `day` пуст, если поставить на него нельзя: «каждый месяц».
struct Span {
    from: usize,
    to: usize,
    day: Option<RemindDay>,
    half: Half,
    /// Повтор, а не один день.
    repeats: bool,
}

fn weekday(word: &Word<'_>) -> Option<u8> {
    const SHORT: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    let starts = |list: &&[&str]| list.iter().any(|s| word.folded.starts_with(s));
    let short = || SHORT.iter().position(|s| word.folded == *s);
    u8::try_from(WEEK.iter().position(starts).or_else(short)?).ok()
}

/// Число месяца: «5», «25-го», «пятого», «двадцать пятого»; и сколько слов занято.
fn month_day(words: &[Word<'_>], i: usize) -> Option<(u8, usize)> {
    let word = words.get(i)?;
    let one = |w: &Word<'_>| -> Option<u32> {
        let teen = TEENS.iter().position(|t| w.folded == *t);
        ordinal_gen(&w.folded)
            .map(u32::from)
            .or_else(|| Some(u32::try_from(teen?).ok()? + 13))
    };
    // Слух пишет и «20 первого марта». «В 20 первого января» это час и первое число.
    let hour = || i > 0 && any(&words[i - 1], &["в", "к"]);
    let tens = match word.folded.as_str() {
        "двадцать" => Some(20),
        "тридцать" => Some(30),
        "20" if !hour() => Some(20),
        "30" if !hour() => Some(30),
        _ => None,
    };
    let (day, len) = if let Some(tens) = tens
        && let Some(rest) = words.get(i + 1).and_then(one).filter(|n| *n < 10)
    {
        (tens + rest, 2)
    } else {
        let digits = word.folded.trim_end_matches("-го").trim_end_matches("го");
        let fixed = match word.folded.as_str() {
            "двадцатого" => Some(20),
            "тридцатого" => Some(30),
            _ => None,
        };
        (
            fixed
                .or_else(|| one(word))
                .or_else(|| number_token(digits))?,
            1,
        )
    };
    let day = u8::try_from(day).ok().filter(|d| (1..=31).contains(d))?;
    Some((day, len))
}

/// «Понедельникам и средам», «понедельник, среду и пятницу»: маска дней и сколько слов.
fn week_list(words: &[Word<'_>], i: usize, plural: bool) -> Option<(u8, usize)> {
    let day = |j: usize| {
        let w = words.get(j)?;
        weekday(w).filter(|_| !plural || w.folded.ends_with("ам") || w.folded.ends_with("ям"))
    };
    let mut mask = 1 << day(i)?;
    let mut to = i + 1;
    loop {
        let next = to
            + usize::from(
                words
                    .get(to)
                    .is_some_and(|w| any(w, &["и", "каждую", "каждый"])),
            );
        let Some(d) = day(next) else { break };
        mask |= 1 << d;
        to = next + 1;
    }
    Some((mask, to - i))
}

/// Повтор, который начинается со слова `i`.
fn repeat_at(words: &[Word<'_>], i: usize) -> Option<Span> {
    let is = |j: usize, list: &[&str]| words.get(j).is_some_and(|w| any(w, list));
    let span = |len: usize, day: Option<u8>, half: Half| {
        // «Каждый день, кроме воскресенья».
        let day = day.filter(|_| !is(i + len, &["кроме"]));
        Some(Span {
            from: i,
            to: i + len,
            day: day.map(RemindDay::Every),
            half,
            repeats: true,
        })
    };
    if is(i, &["ежедневно"]) {
        return span(1, Some(RemindDay::ALL), Half::Any);
    }
    if is(i, &["всю"]) && is(i + 1, &["неделю"]) {
        return span(2, None, Half::Any);
    }
    if is(i, &["еженедельно", "ежемесячно", "ежегодно", "ежечасно"])
    {
        return span(1, None, Half::Any);
    }
    if is(i, EVERY) {
        if is(i + 1, &["день"]) {
            return span(2, Some(RemindDay::ALL), Half::Any);
        }
        if is(i + 1, &["будний", "рабочий"]) && is(i + 2, &["день"]) {
            return span(3, Some(RemindDay::WORKDAYS), Half::Any);
        }
        if is(i + 1, &["утро"]) {
            return span(2, Some(RemindDay::ALL), Half::Morning);
        }
        if is(i + 1, &["вечер"]) {
            return span(2, Some(RemindDay::ALL), Half::Evening);
        }
        if let Some((mask, len)) = week_list(words, i + 1, false) {
            return span(len + 1, Some(mask), Half::Any);
        }
        let counted = words
            .get(i + 1)
            .is_some_and(|w| number_token(w.said).is_some());
        return if is(i + 1, TOO_RARE) || counted {
            span(2, None, Half::Any)
        } else {
            None
        };
    }
    if is(i, &["по"]) {
        if let Some((mask, len)) = week_list(words, i + 1, true) {
            return span(len + 1, Some(mask), Half::Any);
        }
        if is(i + 1, &["будням"]) {
            return span(2, Some(RemindDay::WORKDAYS), Half::Any);
        }
        if is(i + 1, &["будним", "рабочим"]) && is(i + 2, &["дням"]) {
            return span(3, Some(RemindDay::WORKDAYS), Half::Any);
        }
        if is(i + 1, &["выходным"]) {
            let len = 2 + usize::from(is(i + 2, &["дням"]));
            return span(len, Some(RemindDay::ALL & !RemindDay::WORKDAYS), Half::Any);
        }
        if is(i + 1, &["утрам"]) {
            return span(2, Some(RemindDay::ALL), Half::Morning);
        }
        if is(i + 1, &["вечерам"]) {
            return span(2, Some(RemindDay::ALL), Half::Evening);
        }
        return if is(i + 1, &["ночам", "четным", "нечетным"]) {
            span(2, None, Half::Any)
        } else {
            None
        };
    }
    // «С понедельника по пятницу».
    if is(i, &["с", "со"]) && is(i + 2, &["по", "до"]) {
        let (from, to) = (weekday(words.get(i + 1)?)?, weekday(words.get(i + 3)?)?);
        let mask = (0..7)
            .filter(|d| {
                if from <= to {
                    (from..=to).contains(d)
                } else {
                    *d >= from || *d <= to
                }
            })
            .fold(0, |m, d| m | 1 << d);
        return span(4, Some(mask), Half::Any);
    }
    None
}

/// Срок, который начинается со слова `i`.
fn span_at(words: &[Word<'_>], i: usize) -> Option<Span> {
    if let Some(repeat) = repeat_at(words, i) {
        return Some(repeat);
    }
    let is = |j: usize, list: &[&str]| words.get(j).is_some_and(|w| any(w, list));
    // «О встрече», «про пятницу»: слова о деле, а не срок.
    if i > 0 && is(i - 1, ABOUT) || words[..i].iter().any(|w| any(w, &["что", "про"])) {
        return None;
    }
    let span = |to: usize, day: Option<RemindDay>| {
        Some(Span {
            from: i,
            to,
            day,
            half: Half::Any,
            repeats: false,
        })
    };
    if is(i, &["послезавтра"]) {
        return span(i + 1, Some(RemindDay::InDays(2)));
    }
    if is(i, &["через"]) {
        let (n, unit) = words
            .get(i + 1)
            .and_then(|w| number_token(w.said))
            .map_or((1, i + 1), |n| (n, i + 2));
        let months = if is(unit, &["месяц", "месяца", "месяцев"]) {
            1
        } else if is(unit, &["год", "года", "лет"]) {
            12
        } else if is(unit, &["полгода"]) && unit == i + 1 {
            6
        } else {
            0
        };
        if months > 0 {
            let n = u16::try_from(n * months).ok().filter(|n| *n > 0);
            return span(unit + 1, n.map(RemindDay::InMonths));
        }
        let days = if is(unit, &["день", "дня", "дней"]) && unit > i + 1 {
            1
        } else if is(unit, &["неделю", "недельку", "недели", "недель"]) {
            7
        } else {
            return None;
        };
        let n = u16::try_from(n * days).ok().filter(|n| *n > 0)?;
        return span(unit + 1, Some(RemindDay::InDays(n)));
    }
    let clean = i == 0
        || is(i - 1, BEFORE)
        || is(i - 1, LEAD)
        || number_token(words[i - 1].said).is_some()
        || words[i - 1].said.contains(':');
    if is(i, &["на"]) && !clean {
        return None;
    }
    if is(i, &["в", "во", "на"]) {
        let which = if is(
            i + 1,
            &["эту", "этот", "это", "ближайший", "ближайшую", "ближайшее"],
        ) {
            Some(WhichWeek::This)
        } else if is(i + 1, &["следующий", "следующую", "следующее"]) {
            Some(WhichWeek::Next)
        } else {
            None
        };
        let day_at = i + 1 + usize::from(which.is_some());
        if let Some(day) = words.get(day_at).and_then(weekday) {
            // «В понедельник и среду»: два дня, а не один.
            let more = week_list(words, day_at, false).is_some_and(|(_, len)| len > 1);
            let which = which.unwrap_or(WhichWeek::Plain);
            return span(
                day_at + 1,
                (!more).then_some(RemindDay::Weekday(day, which)),
            );
        }
        if is(i + 1, &["выходные", "выходных", "днях"])
            || is(i + 1, &["следующей"]) && is(i + 2, &["неделе"])
        {
            return span(i + 2, None);
        }
    }
    date_at(words, i, clean)
}

/// «5 января», «25 декабря 2026 года», «25 числа».
fn date_at(words: &[Word<'_>], i: usize, clean: bool) -> Option<Span> {
    let is = |j: usize, list: &[&str]| words.get(j).is_some_and(|w| any(w, list));
    let span = |to: usize, day: Option<RemindDay>| {
        Some(Span {
            from: i,
            to,
            day,
            half: Half::Any,
            repeats: false,
        })
    };
    let start = i + usize::from(is(i, &["на"]));
    let (day, len) = month_day(words, start)?;
    let mut to = start + len;
    let month = words
        .get(to)
        .and_then(|w| MONTHS.iter().position(|m| w.folded == *m));
    if let Some(month) = month {
        to += 1;
        let year = words.get(to).and_then(|w| number_token(w.said));
        let year = year
            .and_then(|y| u16::try_from(y).ok())
            .filter(|y| *y >= 2000);
        if year.is_some() {
            to += 1 + usize::from(is(to + 1, &["года", "г"]));
        }
        let month = u8::try_from(month + 1).ok();
        return span(to, Some(RemindDay::Date { day, month, year }));
    }
    let marked = words[start + len - 1].folded.ends_with("го");
    let number = is(to, &["числа"]);
    // «25 числа», «напомни 25-го», но не «поздравить первого клиента».
    if !(number || marked && clean) {
        return None;
    }
    to += usize::from(number);
    if is(to, EVERY) {
        return span(to + 1, None);
    }
    span(
        to,
        Some(RemindDay::Date {
            day,
            month: None,
            year: None,
        }),
    )
}

fn spans(words: &[Word<'_>]) -> Vec<Span> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if let Some(span) = span_at(words, i) {
            i = span.to;
            found.push(span);
        } else {
            i += 1;
        }
    }
    let said: Vec<&str> = words.iter().map(|w| w.said).collect();
    found.retain(|s| s.repeats || !in_deed(words, &said, s));
    found
}

/// Время назвали раньше, и от дня его отделяют слова о деле: «в 15:00 купить билеты на субботу».
/// Тогда день относится к делу, а напомнить просят в ближайшие 15:00.
fn in_deed(words: &[Word<'_>], said: &[&str], span: &Span) -> bool {
    let before = &said[..span.from];
    let ready = |i: usize| i == 0 || any(&words[i - 1], LEAD) || any(&words[i - 1], BEFORE);
    let clock = (0..before.len())
        .filter(|i| ready(*i))
        .any(|i| clock_beside(&before[i..], true).is_some())
        || clock_time(before).is_some();
    clock && clock_beside(before, false).is_none() && clock_beside(&said[span.to..], true).is_none()
}

/// Названы «сегодня», «завтра» или «через час»: тогда день недели дальше это уже слова о деле.
fn near(words: &[Word<'_>]) -> bool {
    (0..words.len()).any(|i| {
        any(&words[i], &["сегодня", "завтра"])
            || any(&words[i], &["через"]) && span_at(words, i).is_none()
    })
}

/// Напоминание на названный день.
pub(in crate::parser) struct Dated {
    pub(in crate::parser) minute: u16,
    pub(in crate::parser) day: RemindDay,
    pub(in crate::parser) text: String,
}

/// Что вышло из слов о дне.
pub(in crate::parser) enum Named {
    /// Другого дня в просьбе нет.
    Absent,
    /// Назван, но неясно какой, или нет часа: решает мозг.
    Unclear,
    /// Понятно.
    Found(Dated),
}

/// Время в `words[from..to]`, если оно занимает их целиком от края: `head` - от начала.
fn clock_beside(said: &[&str], head: bool) -> Option<(ClockTime, usize, usize)> {
    let whole = |from: usize, to: usize| {
        let mut part = said[from..to].to_vec();
        // «Будильник на субботу на 8».
        if part.first() == Some(&"на") {
            part[0] = "в";
        }
        clock_time(&part).filter(|t| t.cut.len() == to - from)
    };
    let len = said.len();
    if head {
        (2..=len.min(7))
            .rev()
            .find_map(|n| Some((whole(0, n)?, 0, n)))
    } else {
        (len.saturating_sub(7)..len).find_map(|from| Some((whole(from, len)?, from, len)))
    }
}

/// Минута суток без «утра/вечера»: по здравому смыслу, как у «завтра в 9».
fn settle(clock: &ClockTime, half: Half) -> Option<u16> {
    let minute = clock.minute;
    if !clock.either_half {
        return Some(minute);
    }
    match half {
        Half::Any => Some(if minute < 7 * 60 {
            minute + 720
        } else {
            minute
        }),
        Half::Morning => (minute >= 180).then_some(minute),
        Half::Evening => (minute >= 180).then_some(minute + 720),
    }
}

/// Разобрать «… в пятницу в 15:00 …» (без слова «напомни»).
pub(in crate::parser) fn dated(body: &str) -> Named {
    let words = index(body);
    let mut found = spans(&words);
    let Some(span) = found.pop() else {
        return Named::Absent;
    };
    if near(&words) {
        // «Завтра в 9 и в пятницу в 9», «завтра и каждый день»: сроков несколько.
        let said: Vec<&str> = words.iter().map(|w| w.said).collect();
        let own = |s: &Span| s.repeats || clock_beside(&said[s.to..], true).is_some();
        return if own(&span) || found.iter().any(own) {
            Named::Unclear
        } else {
            Named::Absent
        };
    }
    let said: Vec<&str> = words.iter().map(|w| w.said).collect();
    let leads = words[..span.from].iter().all(|w| any(w, LEAD));
    let after = clock_beside(&said[span.to..], true)
        .map(|(c, from, to)| (c, (span.to + from..span.to + to).collect::<Vec<_>>()));
    let clock = after
        .or_else(|| {
            let (c, from, to) = clock_beside(&said[..span.from], false)?;
            Some((c, (from..to).collect()))
        })
        .or_else(|| {
            let c = clock_time(&said[span.to..]).filter(|_| leads)?;
            let cut = c.cut.iter().map(|i| i + span.to).collect();
            Some((c, cut))
        })
        .or_else(|| {
            // «В 9 пить таблетки каждый день».
            let first = words.iter().position(|w| !any(w, LEAD))?;
            let head = said.get(first..span.from).filter(|_| span.repeats)?;
            let (c, _, to) = clock_beside(head, true)?;
            Some((c, (first..first + to).collect()))
        });
    let (Some((clock, cut)), Some(day), true) = (clock, span.day, found.is_empty()) else {
        // «Через 2 дня позвонить» без часа разбирается как длительность.
        return Named::Unclear;
    };
    let Some(minute) = settle(&clock, span.half) else {
        return Named::Unclear;
    };
    let rest = (0..said.len()).filter(|i| !(span.from..span.to).contains(i) && !cut.contains(i));
    let text: Vec<&str> = rest.map(|i| said[i]).collect();
    Named::Found(Dated {
        minute,
        day,
        text: text.join(" "),
    })
}

/// Просьба без слов о повторе («каждый день», «по будням»); `None`: повтора в ней нет.
pub(in crate::parser) fn without_repeat(body: &str) -> Option<String> {
    let words = index(body);
    let found = spans(&words);
    let repeat = |i: &usize| {
        found
            .iter()
            .any(|s| s.repeats && (s.from..s.to).contains(i))
    };
    found.iter().any(|s| s.repeats).then(|| {
        let left = (0..words.len()).filter(|i| !repeat(i));
        left.map(|i| words[i].said).collect::<Vec<_>>().join(" ")
    })
}

/// Назван ли в просьбе повтор: «каждое утро», «по будням».
#[must_use]
pub fn repeats(text: &str) -> bool {
    without_repeat(text).is_some()
}

/// «Будильник на семь утра»: без другого дня это «в семь утра», а «на завтра на семь» это «завтра в
/// семь». «Через двадцать минут» уже сказано целиком.
pub(in crate::parser) fn alarm(rest: &str) -> String {
    let words = index(rest);
    let after = words.iter().any(|word| any(word, &["через"]));
    if after || !matches!(dated(rest), Named::Absent) {
        return rest.to_owned();
    }
    let on = |rest| strip_lead(rest, &["на", "в", "во"]);
    let tomorrow = words.iter().take(2).find(|word| any(word, &["завтра"]));
    if let Some(day) = tomorrow {
        return format!("завтра в {}", on(rest[day.from + day.said.len()..].trim()));
    }
    format!("в {}", on(rest))
}

/// Можно ли ставить напоминание на `day` (`None`: дня в действии нет, оно на ближайшее время),
/// если хозяин сказал `text`. Поставленное на сегодня вместо пятницы это пропущенный врач.
#[must_use]
pub fn fits(text: &str, day: Option<RemindDay>) -> bool {
    let words = index(text);
    let named = spans(&words);
    let near = near(&words);
    let mut named = named.iter().filter(|s| !near || s.repeats).peekable();
    if named.peek().is_none() {
        return true;
    }
    let near_day = matches!(day, None | Some(RemindDay::Nearest | RemindDay::Tomorrow));
    near && near_day
        || day.is_some_and(|day| named.any(|s| s.day.is_some_and(|said| day.fits(said))))
}
