//! Поставленные таймеры и напоминания по смыслу слов: «отмени таймер», «отмени все напоминания»,
//! «сколько осталось на таймере», «какие у меня напоминания».
//!
//! Глагол может стоять где угодно, слова вокруг — только из знакомых: чужое слово означает
//! другую просьбу («отмени подписку», «сколько осталось места на диске»), и разбор отказывает.

use alfred_domain::{TimersOp, WatchOp};

use super::{is_in, split_words};

const NOUNS: &[&str] = &[
    "таймер",
    "таймера",
    "таймеры",
    "таймеров",
    "таймере",
    "таймеру",
    "напоминание",
    "напоминания",
    "напоминаний",
    "напоминаниях",
    "будильник",
    "будильника",
    "будильники",
    "будильников",
];
const TIMER_NOUNS: &[&str] = &[
    "таймер",
    "таймера",
    "таймеры",
    "таймеров",
    "таймере",
    "таймеру",
];
const CANCEL: &[&str] = &[
    "отмени",
    "отмените",
    "отменить",
    "останови",
    "остановите",
    "остановить",
    "отключи",
    "отключить",
    "выключи",
    "выключить",
    "сбрось",
    "убери",
    "удали",
    "сними",
];
const ALL: &[&str] = &["все", "всё", "всех", "каждый", "любые"];
const LEFT: &[&str] = &["осталось", "остаётся", "остается"];
const LIST: &[&str] = &[
    "какие",
    "покажи",
    "покажите",
    "скажи",
    "перечисли",
    "есть",
    "стоят",
    "стоит",
    "поставлены",
    "поставленные",
    "сколько",
];
/// Слова, которые ничего не меняют.
const FILLER: &[&str] = &[
    "мне",
    "мои",
    "мой",
    "моё",
    "мое",
    "у",
    "меня",
    "ли",
    "на",
    "до",
    "ещё",
    "еще",
    "уже",
    "сейчас",
    "времени",
    "пожалуйста",
    "этот",
    "этого",
    "это",
    "последний",
    "последнее",
    "ближайший",
    "ближайшее",
    "текущий",
    "тот",
    "что",
    "я",
    "поставил",
    "поставила",
    "ставил",
    "из",
    "всех",
];

const WATCH: &[&str] = &["секундомер", "секундомера", "секундомере", "секундомеру"];
const RUN: &[&str] = &[
    "запусти",
    "запустить",
    "включи",
    "включить",
    "поставь",
    "засеки",
    "начни",
    "открой",
    "продолжи",
    "пусти",
];
const HALT: &[&str] = &[
    "останови",
    "остановить",
    "стоп",
    "выключи",
    "выключить",
    "хватит",
    "пауза",
];
const ZERO: &[&str] = &["сбрось", "сбросить", "обнули", "обнулить", "заново"];
const SHOWN: &[&str] = &[
    "сколько",
    "покажи",
    "скажи",
    "что",
    "какое",
    "прошло",
    "время",
];

/// «Запусти секундомер», «засеки время», «сколько на секундомере».
pub(super) fn watch_of(phrase: &str) -> Option<WatchOp> {
    let (words, n) = split_words::<8>(phrase)?;
    let w = &words[..n];
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    let known = [WATCH, RUN, HALT, ZERO, SHOWN, FILLER];
    if !w.iter().all(|x| known.iter().any(|l| is_in(x, l))) {
        return None;
    }
    if !has(WATCH) {
        return (n == 2 && is_in(w[0], &["засеки"]) && is_in(w[1], &["время"]))
            .then_some(WatchOp::Start);
    }
    match (has(RUN), has(HALT), has(ZERO), has(SHOWN)) {
        (true, false, false, false) => Some(WatchOp::Start),
        (false, true, false, _) => Some(WatchOp::Stop),
        (false, false, true, false) => Some(WatchOp::Reset),
        (false, false, false, true) => Some(WatchOp::Read),
        _ => None,
    }
}

/// «Какие у меня напоминания»: назвать каждое. Их хозяин ставил словами, а у таймера есть только срок.
pub(super) fn asks_reminders(phrase: &str) -> bool {
    let Some((words, n)) = split_words::<12>(phrase) else {
        return false;
    };
    let said = |list: &[&str]| words[..n].iter().any(|w| is_in(w, list));
    !said(TIMER_NOUNS) && !said(&["сколько"]) && timers_of(phrase) == Some(TimersOp::List)
}

/// Что просят сделать с поставленными таймерами; `None` — фраза не об этом.
pub(super) fn timers_of(phrase: &str) -> Option<TimersOp> {
    let (words, n) = split_words::<12>(phrase)?;
    let (mut noun, mut cancel, mut all, mut left, mut list) = (false, false, false, false, false);
    for w in &words[..n] {
        if is_in(w, NOUNS) {
            noun = true;
        } else if is_in(w, CANCEL) {
            cancel = true;
        } else if is_in(w, ALL) {
            all = true;
        } else if is_in(w, LEFT) {
            left = true;
        } else if is_in(w, LIST) {
            list = true;
        } else if !is_in(w, FILLER) {
            return None;
        }
    }
    match (cancel, left, list) {
        (true, false, false) if noun => {
            // Один таймер ближайший понятен; «какое напоминание» решает мозг, а не порядок срока.
            let timer = words[..n].iter().any(|x| is_in(x, TIMER_NOUNS));
            let other = |x: &&str| is_in(x, NOUNS) && !is_in(x, TIMER_NOUNS);
            if all && !words[..n].iter().any(other) {
                Some(TimersOp::CancelTimers)
            } else if all {
                Some(TimersOp::CancelAll)
            } else if timer {
                Some(TimersOp::CancelNext)
            } else {
                None
            }
        }
        // «Сколько осталось»: без слова о таймере тоже, если больше ничего не сказано.
        (false, true, _) if !all => Some(TimersOp::Remaining),
        (false, false, true) if noun => Some(TimersOp::List),
        _ => None,
    }
}
