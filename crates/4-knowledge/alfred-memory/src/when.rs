//! Понять, что хозяин вспоминает прошлый разговор: «как мы вчера говорили», «то же, что в прошлый
//! раз», «что я просил в понедельник». Без слова о прошлом и о разговоре фраза обычная: «что я
//! скачал вчера» спрашивает о файлах, а не о беседе.

use crate::clock::DAY;
use crate::text::stem;

use alfred_fuzzy::lower_yo;

/// О каком времени речь: секунды Unix, конец не входит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) from: u64,
    pub(crate) to: u64,
    /// День назван; иначе речь о прошлом вообще.
    pub(crate) named: bool,
}

/// Начала слов о разговоре и о сделанном вместе.
const TALK: &[&str] = &[
    "говорил",
    "обсужда",
    "обсудил",
    "просил",
    "попросил",
    "спрашивал",
    "спросил",
    "рассказывал",
    "договорил",
    "договарива",
    "делал",
    "сделал",
    "писал",
    "работал",
    "занимал",
    "искал",
    "начал",
    "остановил",
    "решил",
    "разговор",
    "бесед",
];
/// «Как вчера», «то же, что вчера».
const SAME: &[&str] = &["как", "то", "такой", "такую", "такое"];
pub(crate) const WEEKDAYS: [&str; 7] = [
    "понедельник",
    "вторник",
    "сред",
    "четверг",
    "пятниц",
    "суббот",
    "воскресень",
];
/// Слова просьбы, по которым разговор не ищут: они есть в любой фразе.
const COMMON: &[&str] = &[
    "альфред",
    "вчера",
    "позавчера",
    "сегодня",
    "утром",
    "днем",
    "вечером",
    "ночью",
    "прошл",
    "раз",
    "раньше",
    "недавно",
    "тогда",
    "недел",
    "сдела",
    "сделе",
    "делай",
    "откр",
    "откры",
    "закр",
    "закры",
    "запуст",
    "зайд",
    "покаж",
    "напиш",
    "найд",
    "постав",
    "включ",
    "выключ",
    "созда",
    "добав",
    "убер",
    "помен",
    "измен",
    "пожал",
    "можеш",
    "можно",
    "нужн",
    "надо",
    "продолж",
    "скаж",
    "расскаж",
    "давай",
    "тепер",
    "еще",
    "так",
    "все",
    "мне",
    "меня",
    "мои",
    "наш",
    "для",
    "про",
    "как",
    "тебе",
    "теб",
    "есть",
    "напомн",
    "вспомн",
    "помни",
    "ты",
    "то",
    "такой",
    "такую",
    "снова",
    "опять",
    "там",
    "тот",
    "той",
    "того",
    "чем",
    "кто",
    "где",
    "когда",
    "какой",
    "какая",
    "какие",
    "из",
    "за",
    "от",
    "до",
    "об",
    "обо",
    "же",
    "был",
];

/// Слово, которое есть в любой просьбе и о теме не говорит.
pub(crate) fn common(term: &str) -> bool {
    // Короткое сверяется целиком: «то» не должно съесть «торт».
    COMMON.iter().any(|c| {
        if c.chars().count() < 5 {
            term == *c || term == stem(c)
        } else {
            term.starts_with(c) || stem(c) == term
        }
    }) || WEEKDAYS.iter().any(|d| term.starts_with(d))
        || TALK.iter().any(|t| {
            // «Начал», но не «начальник».
            let t = stem(t);
            term.starts_with(&t) && term.chars().count() <= t.chars().count() + 2
        })
}

/// День по местному времени.
pub(crate) fn local_day(at: u64, offset_min: i32) -> i64 {
    let local = i64::try_from(at).unwrap_or(0) + i64::from(offset_min) * 60;
    local.div_euclid(86_400)
}

/// Просят ли вспомнить разговор и за какое время.
pub(crate) fn past(phrase: &str, now: u64, offset_min: i32) -> Option<Span> {
    let words: Vec<String> = phrase
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(lower_yo)
        .collect();
    let has = |starts: &[&str]| {
        words
            .iter()
            .any(|w| starts.iter().any(|s| w.starts_with(s)))
    };
    let is = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let pair = |a: &str, b: &str| {
        words
            .windows(2)
            .any(|p| p[0].starts_with(a) && p[1].starts_with(b))
    };
    let talk = has(TALK);
    // «Как вчера», «то же, что вчера», «такую же, как позавчера»: сравнение стоит рядом с днём.
    let same = words.windows(2).any(|p| {
        ["как", "что"].contains(&p[0].as_str())
            && (p[1].starts_with("вчера") || p[1].starts_with("позавчера"))
    }) && (is(SAME) || words.first().is_some_and(|w| w == "как"));
    let last_time = pair("прошл", "раз");
    let today = local_day(now, offset_min);
    // Самый ранний и самый поздний день, сколько дней назад.
    let ago = if is(&["позавчера"]) || has(&["позавчераш"]) {
        Some((2, 2))
    } else if is(&["вчера"]) || has(&["вчераш"]) {
        Some((1, 1))
    } else if is(&["сегодня"]) || has(&["сегодняш"]) {
        Some((0, 0))
    } else if pair("прошл", "недел") {
        Some((13, 1))
    } else {
        // День недели только при слове о разговоре: «в понедельник» чаще про будущее.
        WEEKDAYS
            .iter()
            .position(|d| words.iter().any(|w| w.starts_with(d)))
            .filter(|_| talk)
            .and_then(|d| i64::try_from(d).ok())
            // Первый день эпохи четверг.
            .map(|d| (today + 3 - d).rem_euclid(7))
            .map(|n| if n == 0 { 7 } else { n })
            .map(|n| (n, n))
    };
    let back = matches!(ago, Some((n, _)) if n > 0);
    let left_off = has(&["остановил"]) && is(&["чем", "где", "котором"]);
    let asked = last_time
        || left_off
        || (ago.is_some() && talk)
        || (back && same)
        || (talk && is(&["мы", "раньше", "недавно", "тогда"]));
    if !asked {
        return None;
    }
    let start = |day: i64| {
        let at = day * 86_400 - i64::from(offset_min) * 60;
        u64::try_from(at).unwrap_or(0)
    };
    Some(match ago {
        Some((first, last)) => Span {
            from: start(today - first),
            to: start(today - last + 1),
            named: true,
        },
        None => Span {
            from: 0,
            to: now.saturating_add(DAY),
            named: false,
        },
    })
}

/// «18:20» по местному времени.
pub(crate) fn clock_time(at: u64, offset_min: i32) -> String {
    let local = i64::try_from(at).unwrap_or(0) + i64::from(offset_min) * 60;
    let mins = local.rem_euclid(86_400) / 60;
    format!("{}:{:02}", mins / 60, mins % 60)
}

/// «Вчера в 18:20» или «21.12 в 9:05».
pub(crate) fn named(at: u64, now: u64, offset_min: i32) -> String {
    let time = clock_time(at, offset_min);
    let day = local_day(at, offset_min);
    match local_day(now, offset_min) - day {
        0 => format!("сегодня в {time}"),
        1 => format!("вчера в {time}"),
        _ => format!("{} в {time}", date(day)),
    }
}

/// «21.12» по номеру дня.
pub(crate) fn date(day: i64) -> String {
    alfred_domain::Day::from_number(day)
        .map_or_else(String::new, |d| format!("{}.{:02}", d.day, d.month))
}

/// Верно ли сказанное лишь в свой срок: «завтра контрольная», «в пятницу тест», «на следующей
/// неделе экзамен». «По пятницам» и «каждую пятницу» верно всегда.
pub(crate) fn day_bound(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(lower_yo)
        .collect();
    let at = |i: usize| words.get(i).map_or("", String::as_str);
    (0..words.len()).any(|i| match at(i) {
        "сегодня" | "завтра" | "послезавтра" | "вчера" | "позавчера" | "сейчас" => {
            true
        }
        "в" | "во" => matches!(
            at(i + 1),
            "понедельник"
                | "вторник"
                | "среду"
                | "четверг"
                | "пятницу"
                | "субботу"
                | "воскресенье"
        ),
        "этой" | "следующей" | "прошлой" => at(i + 1) == "неделе",
        "через" => ["ден", "дн", "недел", "месяц"]
            .iter()
            .any(|unit| at(i + 1).starts_with(unit) || at(i + 2).starts_with(unit)),
        _ => false,
    })
}
