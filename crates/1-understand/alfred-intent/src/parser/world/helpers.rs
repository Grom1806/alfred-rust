//! Мелкие разборы слов: числа, длительности, время суток, срезы слов.

use alfred_domain::ActionKind;

use super::verbs::query_kind;
use super::words::{FILE_MARKS, FOLDER_MARKS};
use super::{MAX_TIMER_SECS, NUMBER_WORDS, eq_fold, split_word, trim_edges};

pub(super) fn eq_fold_words(name: &str, folded: &str) -> bool {
    let mut a = name.split_whitespace();
    let mut b = folded.split_whitespace();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if eq_fold(trim_edges(x), y) => {}
            _ => return false,
        }
    }
}

/// Слово из списка (свёрнутое сравнение).
pub(super) fn is_in(w: &str, list: &[&str]) -> bool {
    let w = trim_edges(w);
    list.iter().any(|l| eq_fold(w, l))
}

/// Слова фразы срезами исходной строки; больше `N` слов — `None`.
pub(super) fn split_words<const N: usize>(s: &str) -> Option<([&str; N], usize)> {
    let mut out = [""; N];
    let mut n = 0;
    for w in s.split_whitespace() {
        let w = trim_edges(w);
        if w.is_empty() {
            continue;
        }
        *out.get_mut(n)? = w;
        n += 1;
    }
    Some((out, n))
}

/// Одно число из слова: цифры или число словами. Слагаемые «сто двадцать пять» складывает вызывающий.
pub(crate) fn number_token(w: &str) -> Option<u32> {
    let w = trim_edges(w);
    if !w.is_empty() && w.len() <= 4 && w.bytes().all(|b| b.is_ascii_digit()) {
        return w.parse().ok();
    }
    NUMBER_WORDS
        .iter()
        .find(|(name, _)| eq_fold(w, name))
        .map(|&(_, v)| v)
}

/// Единица времени из слова: секунд на единицу и можно ли без числа («через минуту»).
pub(in crate::parser) fn unit_secs(w: &str) -> Option<(u32, bool)> {
    let w = trim_edges(w);
    let starts = |p: &str| {
        let mut it = w.chars().map(crate::normalize::fold_char);
        p.chars().all(|c| it.next() == Some(c))
    };
    if eq_fold(w, "полчаса") {
        return Some((1800, true));
    }
    if starts("секунд") || eq_fold(w, "сек") {
        return Some((1, eq_fold(w, "секунду") || eq_fold(w, "секундочку")));
    }
    if starts("минут") || eq_fold(w, "мин") {
        return Some((60, eq_fold(w, "минуту") || eq_fold(w, "минутку")));
    }
    if eq_fold(w, "час") || eq_fold(w, "часа") || eq_fold(w, "часов") || eq_fold(w, "ч")
    {
        return Some((3600, eq_fold(w, "час")));
    }
    None
}

/// Названа ли во фразе мера времени: «подожди пять секунд и нажми стоп».
#[must_use]
pub fn names_time(text: &str) -> bool {
    text.split_whitespace().any(|w| unit_secs(w).is_some())
}

/// Длительность в словах: «через 10 минут», «на пять минут», «через час», «через полчаса».
///
/// Возвращает секунды и полуинтервал слов `[от, до)`, который занимает фраза про время
/// (вместе с предлогом «через»/«на»), чтобы вырезать его из текста напоминания.
pub(in crate::parser) fn duration(words: &[&str]) -> Option<(u32, usize, usize)> {
    let unit_at = words.iter().position(|w| unit_secs(w).is_some())?;
    let (unit, alone) = unit_secs(words[unit_at])?;
    let mut from = unit_at;
    let mut count: Option<u32> = None;
    // Числа сразу перед единицей: не больше трёх слов («сто двадцать пять»).
    while from > 0 && unit_at - from < 3 {
        let Some(n) = number_token(words[from - 1]) else {
            break;
        };
        count = Some(count.unwrap_or(0) + n);
        from -= 1;
    }
    let n = match count {
        Some(n) if unit == 1800 => {
            let _ = n;
            return None;
        }
        Some(n) => n,
        // «В час» и «в час дня» это время, а не «через час».
        None if from > 0 && is_in(words[from - 1], &["в", "во"]) => return None,
        None if alone => 1,
        None => return None,
    };
    if from > 0 && is_in(words[from - 1], &["через", "на", "за"]) {
        from -= 1;
    }
    let secs = n.checked_mul(unit)?;
    (1..=MAX_TIMER_SECS)
        .contains(&secs)
        .then_some((secs, from, unit_at + 1))
}

/// «Верни файл отчёт из корзины»: имя файла. Без слова про Корзину (или «удалённый») это не
/// про неё: «верни как было» и прочее разбирают другие.
pub(super) fn restore_of(body: &str) -> Option<ActionKind> {
    const BIN: &[&str] = &["корзины", "корзину", "корзине", "корзина"];
    const DELETED: &[&str] = &[
        "удаленный",
        "удаленную",
        "удаленное",
        "удаленные",
        "удаленного",
    ];
    let (words, n) = split_words::<16>(body)?;
    let words = &words[..n];
    let bin = words.iter().position(|w| is_in(w, BIN));
    let deleted = words.iter().position(|w| is_in(w, DELETED));
    if bin.is_none() && deleted.is_none() {
        return None;
    }
    let mut cut = vec![false; n];
    if let Some(b) = bin {
        cut[b] = true;
        if b > 0 && is_in(words[b - 1], &["из", "с", "со"]) {
            cut[b - 1] = true;
        }
    }
    if let Some(d) = deleted {
        cut[d] = true;
    }
    let rest: Vec<&str> = words
        .iter()
        .zip(&cut)
        .filter(|(_, c)| !**c)
        .map(|(w, _)| *w)
        .collect();
    let text = join(&rest);
    let text = strip_lead(&text, &["мне", "пожалуйста", "обратно", "назад", "обратно"]);
    let text = strip_lead(text, FILE_MARKS);
    let text = strip_lead(text, FOLDER_MARKS);
    let text = text.trim();
    let text = text.strip_suffix("обратно").map_or(text, str::trim_end);
    // «Верни удалённый файл» без имени: какой именно, решает мозг. Откат «как было» тут не
    // годится: он вернул бы последнее, что сделано, например громкость.
    if text.is_empty() {
        return None;
    }
    query_kind(text, |q| ActionKind::RestoreFile { query: q })
}

/// Время суток из фразы: что, когда и какие слова фразы ему принадлежат.
pub(in crate::parser) struct ClockTime {
    /// Минута суток.
    pub(in crate::parser) minute: u16,
    /// Час без «утра/вечера»: подходят обе половины суток.
    pub(in crate::parser) either_half: bool,
    /// Сказано «завтра».
    pub(in crate::parser) tomorrow: bool,
    /// Номера слов, которые занимает время (их нет в тексте напоминания).
    pub(in crate::parser) cut: Vec<usize>,
}

/// Слова «первого…двенадцатого» (свёрнутые) и их номер.
pub(super) const ORDINALS_GEN: &[(&str, u16)] = &[
    ("первого", 1),
    ("второго", 2),
    ("третьего", 3),
    ("четвертого", 4),
    ("пятого", 5),
    ("шестого", 6),
    ("седьмого", 7),
    ("восьмого", 8),
    ("девятого", 9),
    ("десятого", 10),
    ("одиннадцатого", 11),
    ("двенадцатого", 12),
];

pub(in crate::parser) fn ordinal_gen(w: &str) -> Option<u16> {
    ORDINALS_GEN
        .iter()
        .find(|(name, _)| eq_fold(trim_edges(w), name))
        .map(|&(_, n)| n)
}

/// «Половина третьего» - это тридцать минут второго: час перед названным (после первого - двенадцатый).
pub(super) fn before_hour(n: u16) -> u32 {
    if n <= 1 { 12 } else { u32::from(n) - 1 }
}

/// «Полтретьего»: час и тридцать минут (двенадцатичасовой час).
pub(super) fn half_past_fused(w: &str) -> Option<u16> {
    let folded: String = trim_edges(w)
        .chars()
        .map(crate::normalize::fold_char)
        .collect();
    let rest = folded.strip_prefix("пол")?.trim_start_matches('-');
    ordinal_gen(rest)
}

/// Число из одного-двух слов: «пять», «двадцать три», «15».
pub(super) fn number_run(words: &[&str], from: usize) -> Option<(u32, usize)> {
    let a = number_token(words.get(from)?)?;
    if (20..=90).contains(&a)
        && a % 10 == 0
        && let Some(b) = words.get(from + 1).and_then(|w| number_token(w))
        && (1..=9).contains(&b)
    {
        return Some((a + b, 2));
    }
    Some((a, 1))
}

/// Час, минуты и сколько слов занято: «15:00», «полтретьего», «в 9 часов 30 минут».
/// Последнее - ведущий ноль («09:00» - это сутки, а не «девять часов»).
pub(super) struct Said {
    pub(super) hour: u32,
    pub(super) minute: u32,
    pub(super) used: usize,
    pub(super) leading_zero: bool,
}

const MINUTES: &[&str] = &["минут", "минуты", "минуту"];

/// «Двадцать минут восьмого», «четверть восьмого»: идёт восьмой час, на часах ещё семь. «Без
/// четверти девять», «без двадцати девять»: столько до девяти осталось.
fn by_minutes(words: &[&str], at: usize) -> Option<Said> {
    /// «Без пяти», «без двадцати пяти».
    const LEFT: &[(&str, u32)] = &[
        ("одной", 1),
        ("двух", 2),
        ("трех", 3),
        ("четырех", 4),
        ("пяти", 5),
        ("шести", 6),
        ("семи", 7),
        ("восьми", 8),
        ("девяти", 9),
        ("десяти", 10),
        ("пятнадцати", 15),
        ("двадцати", 20),
    ];
    let word = |i: usize, list: &[&str]| words.get(i).is_some_and(|w| is_in(w, list));
    let left = |i: usize| {
        let w = words.get(i)?;
        let named = LEFT.iter().find(|(name, _)| eq_fold(trim_edges(w), name));
        named.map(|&(_, n)| n).or_else(|| number_token(w))
    };
    let said = |hour, minute, to: usize| {
        (1..60).contains(&minute).then_some(Said {
            hour,
            minute,
            used: to - at,
            leading_zero: false,
        })
    };
    if word(at, &["без"]) {
        let (minutes, mut i) = if word(at + 1, &["четверти"]) {
            (15, at + 2)
        } else {
            let tens = left(at + 1)?;
            // «Без двадцати пять» это уже час, «без двадцати пяти пять» минуты и час.
            let after = at + 3 + usize::from(word(at + 3, MINUTES));
            let hour = word(after, &["час"]) || number_run(words, after).is_some();
            let ones = left(at + 2).filter(|n| tens == 20 && *n < 10 && hour);
            (
                tens + ones.unwrap_or(0),
                at + 2 + usize::from(ones.is_some()),
            )
        };
        i += usize::from(word(i, MINUTES));
        let (hour, len) = if word(i, &["час"]) {
            (1, 1)
        } else {
            number_run(words, i).filter(|(h, _)| (1..=24).contains(h))?
        };
        let hour = before_hour(u16::try_from(hour).ok()?);
        return said(hour, 60_u32.checked_sub(minutes)?, i + len);
    }
    let (minutes, i) = if word(at, &["четверть", "четверти"]) {
        (15, at + 1)
    } else {
        let (minutes, len) = number_run(words, at)?;
        (minutes, word(at + len, MINUTES).then_some(at + len + 1)?)
    };
    said(before_hour(ordinal_gen(words.get(i)?)?), minutes, i + 1)
}

/// Слова после «в» с позиции `at`: число часов и минут. `bare_ok` - голое число тоже время.
pub(super) fn said_time(words: &[&str], at: usize, bare_ok: bool) -> Option<Said> {
    let first = *words.get(at)?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if let Some((h, m)) = first.split_once([':', '.'])
        && (1..=2).contains(&h.len())
        && m.len() == 2
        && digits(h)
        && digits(m)
    {
        return Some(Said {
            hour: h.parse().ok()?,
            minute: m.parse().ok()?,
            used: 1,
            leading_zero: first.starts_with('0'),
        });
    }
    let plain = |hour, minute, used| Said {
        hour,
        minute,
        used,
        leading_zero: false,
    };
    // Половина суток названа самим словом. «Завтра в полночь» понимают двояко, решает мозг.
    if is_in(first, &["полдень"]) {
        return Some(Said {
            leading_zero: true,
            ..plain(12, 0, 1)
        });
    }
    if let Some(n) = half_past_fused(first) {
        return Some(plain(before_hour(n), 30, 1));
    }
    if is_in(first, &["половине", "половина"]) {
        let n = ordinal_gen(words.get(at + 1)?)?;
        return Some(plain(before_hour(n), 30, 2));
    }
    if let Some(said) = by_minutes(words, at) {
        return Some(said);
    }
    // «В час», «в час тридцать»: единицу здесь не говорят. «В час пик» не время.
    let one = is_in(first, &["час"]) && !words.get(at + 1).is_some_and(|w| is_in(w, &["пик"]));
    let (hour, mut used) = if one { (1, 0) } else { number_run(words, at)? };
    // «часов» после часа и минуты числом: «в 9 часов 30 минут», «в пятнадцать ноль ноль».
    let has_unit = words
        .get(at + used)
        .is_some_and(|w| is_in(w, &["час", "часа", "часов", "ч"]));
    let mut explicit = has_unit && !one;
    used += usize::from(has_unit);
    let mut minute = 0;
    if let Some(first_min) = words.get(at + used).and_then(|w| number_token(w)) {
        let next = words.get(at + used + 1).copied();
        if first_min == 0 {
            if let Some(d) = next.and_then(number_token).filter(|d| *d < 10) {
                (minute, used, explicit) = (d, used + 2, true);
            } else if next.is_some_and(|w| is_in(w, &["ноль"])) {
                (used, explicit) = (used + 2, true);
            }
        } else if !next.is_some_and(|w| unit_secs(w).is_some() && !has_unit)
            && let Some((v, k)) = number_run(words, at + used)
            && v < 60
        {
            (minute, used, explicit) = (v, used + k, true);
        }
        if words
            .get(at + used)
            .is_some_and(|w| is_in(w, &["минут", "минуты", "минуту"]))
        {
            used += 1;
        }
    }
    // Голое число («в 9 купить хлеб») время, только если оно начинает фразу.
    (explicit || bare_ok).then(|| plain(hour, minute, used))
}

/// Час суток 0..24 и «любая половина суток» по слову «утра/дня/вечера/ночи» (или без него).
pub(super) fn to_day_hour(s: &Said, marker: Option<u8>, tomorrow: bool) -> (u32, bool) {
    let hour = s.hour;
    match marker {
        Some(0) => (if hour == 12 { 0 } else { hour % 24 }, false),
        // «Одиннадцать дня» это ещё до полудня.
        Some(1) if (9..12).contains(&hour) => (hour, false),
        Some(1 | 2) => (if hour < 12 { hour + 12 } else { hour % 24 }, false),
        Some(_) => (
            match hour {
                12 => 0,
                6..=11 => hour + 12,
                _ => hour % 24,
            },
            false,
        ),
        None if hour > 12 || hour == 0 || s.leading_zero => (hour % 24, false),
        // Час на двенадцатичасовых часах без уточнения: завтра - по здравому смыслу.
        None if tomorrow => (
            if (1..=6).contains(&hour) {
                hour + 12
            } else {
                hour
            },
            false,
        ),
        None => (hour % 12, true),
    }
}

/// Половина суток, названная до часа: «вечером в семь».
const PARTS: [&str; 4] = ["утром", "днем", "вечером", "ночью"];

/// Половина суток после часа: «в семь вечера», «в семь вечером».
fn day_part(word: &str) -> Option<u8> {
    let after = ["утра", "дня", "вечера", "ночи"];
    let mut names = (0..).zip(after.into_iter().zip(PARTS));
    names
        .find(|(_, (after, before))| is_in(word, &[*after, *before]))
        .map(|(part, _)| part)
}

/// Разбор времени суток: «в 15:00», «в 9 утра», «в пятнадцать ноль ноль», «в полтретьего»,
/// «в половине третьего», «завтра в 9», «вечером в 7». `None` - времени суток во фразе нет.
pub(in crate::parser) fn clock_time(words: &[&str]) -> Option<ClockTime> {
    let tomorrow_at = words.iter().position(|w| is_in(w, &["завтра"]));
    let today_at = words.iter().position(|w| is_in(w, &["сегодня"]));
    for i in 0..words.len() {
        // «Без четверти девять» говорят и без «в».
        let before = is_in(words[i], &["без"]);
        if !before && !is_in(words[i], &["в", "во"]) {
            continue;
        }
        let bare_ok = words[..i]
            .iter()
            .all(|w| is_in(w, &["мне", "завтра", "сегодня", "пожалуйста"]) || is_in(w, &PARTS));
        let at = i + usize::from(!before);
        let Some(said) = said_time(words, at, bare_ok) else {
            continue;
        };
        if said.hour > 24 || said.minute > 59 || (said.hour == 24 && said.minute > 0) {
            continue;
        }
        let mut used = said.used;
        let after = words.get(at + used).and_then(|w| day_part(w));
        used += usize::from(after.is_some());
        let named = |k: &usize| after.is_none() && is_in(words[*k], &PARTS);
        let before = i.checked_sub(1).filter(named);
        let marker = after.or_else(|| day_part(words[before?]));
        let tomorrow = tomorrow_at.is_some();
        let (h24, either_half) = to_day_hour(&said, marker, tomorrow);
        let mut cut: Vec<usize> = (before.unwrap_or(i)..at + used).collect();
        cut.extend([tomorrow_at, today_at].into_iter().flatten());
        return Some(ClockTime {
            minute: u16::try_from(h24 * 60 + said.minute).ok()?,
            either_half,
            tomorrow,
            cut,
        });
    }
    None
}

/// Час, который хозяин назвал минутами чужого часа («в двадцать минут восьмого вечера», «без четверти
/// девять», «в полтретьего»), цифрами: «19:20». Мозг пересчитывает такое сам и ошибается на час или
/// на минуты. Без «утра» и «вечера» подходят обе половины суток, и называются обе.
#[must_use]
pub fn clock_said(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let hard = |at: usize| {
        let half =
            half_past_fused(words[at]).is_some() || is_in(words[at], &["половине", "половину"]);
        half || by_minutes(&words, at).is_some()
    };
    let at = (0..words.len()).find(|&at| {
        let led = at > 0
            && is_in(
                words[at - 1],
                &["в", "во", "к", "на", "до", "с", "после", "около"],
            );
        (led || is_in(words[at], &["без"])) && hard(at)
    })?;
    let said = said_time(&words, at, false)?;
    let first = at - usize::from(!is_in(words[at], &["без"]));
    let part = words.get(at + said.used).and_then(|w| day_part(w));
    let part = part.or_else(|| day_part(words.get(first.checked_sub(1)?)?));
    let (hour, either) = to_day_hour(&said, part, false);
    let minute = said.minute;
    Some(if either {
        format!("{hour}:{minute:02} или {}:{minute:02}", hour + 12)
    } else {
        format!("{hour}:{minute:02}")
    })
}

/// Будят утром: «разбуди завтра в шесть» это шесть утра. Названную половину суток не трогаем.
pub(in crate::parser) fn by_morning(body: &str) -> String {
    let mut words: Vec<&str> = body.split_whitespace().collect();
    for at in 1..words.len() {
        let is_named = at > 1 && is_in(words[at - 2], &PARTS);
        if is_named || !is_in(words[at - 1], &["в", "во", "на"]) {
            continue;
        }
        let Some(said) = said_time(&words, at, true) else {
            continue;
        };
        let next = at + said.used;
        let is_told = words
            .get(next)
            .is_some_and(|w| day_part(w).is_some() || unit_secs(w).is_some());
        if (4..12).contains(&said.hour) && !is_told {
            words.insert(next, "утра");
            break;
        }
    }
    words.join(" ")
}

/// Склейка слов через пробел (текст хозяина из частей фразы).
pub(super) fn join(words: &[&str]) -> String {
    words.join(" ")
}

/// Убирает ведущие служебные слова («что», «мне», «чтобы»). Если ничего кроме них нет — пусто.
pub(in crate::parser) fn strip_lead<'a>(mut s: &'a str, lead: &[&str]) -> &'a str {
    loop {
        let (w, rest) = split_word(s);
        if !w.is_empty() && is_in(w, lead) {
            s = rest;
        } else {
            return s;
        }
    }
}
