//! То, что уже играет у хозяина: «пауза», «продолжи видео», «следующий ролик», «перемотай на
//! минуту вперёд», и куда идёт звук.
//!
//! Каждое слово фразы должно быть знакомо. «Останови запись встречи», «дальше по списку» и
//! «включи видео про котов» это другие просьбы, их решает мозг.

use alfred_domain::{Seek, SettingCmd, SoundOut};

use super::helpers::{duration, is_in, number_token, split_words, unit_secs};

const PAUSE: &[&str] = &["пауза", "паузу", "паузе", "паузы"];
const STOP: &[&str] = &["останови", "остановить", "приостанови", "тормозни"];
const LIFT: &[&str] = &["сними", "снять", "убери", "снимай"];
const GO_ON: &[&str] = &[
    "продолжи",
    "продолжай",
    "продолжить",
    "возобнови",
    "дальше",
    "играй",
];
const NEXT: &[&str] = &["следующее", "следующий", "следующую", "следующая"];
const PREVIOUS: &[&str] = &["предыдущее", "предыдущий", "предыдущую", "предыдущая"];
/// Что может играть.
const PLAYS: &[&str] = &[
    "видео",
    "видос",
    "ролик",
    "фильм",
    "лекцию",
    "лекция",
    "плеер",
    "нашид",
    "трек",
    "серию",
    "серия",
    "песню",
    "песня",
    "музыку",
    "воспроизведение",
];
const HEADPHONES: &[&str] = &[
    "наушники",
    "наушниках",
    "наушников",
    "гарнитуру",
    "гарнитуре",
];
const SPEAKERS: &[&str] = &["колонки", "колонках", "колонок", "динамики", "динамиках"];
const MOVE: &[&str] = &[
    "переключи",
    "переключись",
    "переключить",
    "переведи",
    "перекинь",
    "выведи",
    "пусти",
    "звук",
    "включи",
];
const FILLER: &[&str] = &[
    "на",
    "в",
    "с",
    "через",
    "и",
    "мне",
    "это",
    "пожалуйста",
    "поставь",
    "сделай",
    "нажми",
    "включи",
    "переключи",
    "давай",
    "обратно",
    "снова",
    "теперь",
];

/// Команда плееру или устройству вывода.
pub(super) fn player_of(phrase: &str) -> Option<SettingCmd> {
    let (words, n) = split_words::<8>(phrase)?;
    let w = &words[..n];
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    // Все слова либо из названных списков, либо служебные.
    let only = |lists: &[&[&str]]| {
        w.iter()
            .all(|x| is_in(x, FILLER) || lists.iter().any(|l| is_in(x, l)))
    };
    if has(PAUSE) {
        let lift = has(LIFT) || has(GO_ON);
        return only(&[PAUSE, LIFT, GO_ON, PLAYS, STOP]).then_some(SettingCmd::Playing(lift));
    }
    if has(PLAYS) {
        let asks = [has(STOP), has(GO_ON), has(NEXT), has(PREVIOUS)];
        if !only(&[PLAYS, STOP, GO_ON, NEXT, PREVIOUS]) {
            return None;
        }
        return match asks {
            [true, false, false, false] => Some(SettingCmd::Playing(false)),
            [false, true, false, false] => Some(SettingCmd::Playing(true)),
            [false, false, true, false] => Some(SettingCmd::Track(true)),
            [false, false, false, true] => Some(SettingCmd::Track(false)),
            _ => None,
        };
    }
    let out = match (has(HEADPHONES), has(SPEAKERS)) {
        (true, false) => SoundOut::Headphones,
        (false, true) => SoundOut::Speakers,
        _ => return None,
    };
    (has(MOVE) && only(&[HEADPHONES, SPEAKERS, MOVE])).then_some(SettingCmd::Output(out))
}

const WIND: &[&str] = &["перемотай", "перемотать", "перемотка", "мотай", "мотни"];
/// Эти глаголы сторону называют сами.
const UNWIND: &[&str] = &["отмотай", "отмотать", "отмотка"];
/// Так говорят и о странице: про плеер это, только когда названо время или само видео.
const ROLL: &[&str] = &["промотай", "промотать", "прокрути", "прокрутить"];
const AHEAD: &[&str] = &["вперед", "дальше"];
const BACK: &[&str] = &["назад", "обратно"];
const LITTLE: &[&str] = &["чуть", "чуть-чуть", "немного", "немножко", "чуток"];
const START: &[&str] = &["начало", "начала", "началу", "сначала", "самое", "заново"];
const MIDDLE: &[&str] = &["середину", "середины", "середине", "половину", "половины"];
const END: &[&str] = &["конец", "конца", "концу"];
const BESIDE: &[&str] = &["еще", "к", "до", "начни", "запусти"];
/// На сколько секунд мотаем, когда хозяин не сказал: чуть, назад и вперёд. Назад просят, чтобы
/// переслушать последнюю фразу, вперёд, чтобы пропустить кусок.
const LITTLE_SECS: u32 = 10;
const BACK_SECS: u32 = 15;
const AHEAD_SECS: u32 = 30;

/// «На пятую минуту», «к двадцать пятой минуте», «на 5 минуту»: секунда от начала и полуинтервал
/// занятых слов.
fn place_in(w: &[&str]) -> Option<(u32, usize, usize)> {
    const ONE: &[&str] = &[
        "минуту",
        "минуте",
        "минуты",
        "секунду",
        "секунде",
        "секунды",
    ];
    let unit_at = w.iter().position(|x| unit_secs(x).is_some())?;
    let (unit, _) = unit_secs(w[unit_at])?;
    let mut from = unit_at.checked_sub(1)?;
    let said = crate::normalize::fold(w[from]);
    // «На 5 минуту», а не «на 5 минут»: минута одна, пятая. «21 минуту» говорят и о длине.
    let which = |n: &u32| (n % 10 != 1 || n % 100 == 11) && is_in(w[unit_at], &ONE[..2]);
    let mut n = crate::sums::ordinal(&said)
        .filter(|_| is_in(w[unit_at], ONE))
        .or_else(|| said.parse().ok().filter(which))?;
    let tens = |x: &&str| number_token(x).filter(|t| (20..100).contains(t) && t % 10 == 0);
    if n < 10
        && let Some(more) = w[..from].last().and_then(tens)
    {
        n += more;
        from -= 1;
    }
    if from > 0 && is_in(w[from - 1], &["на", "до", "к", "с"]) {
        from -= 1;
    }
    Some((n.checked_mul(unit)?, from, unit_at + 1))
}

/// «Перемотай на минуту вперёд», «отмотай на десять секунд назад», «перемотай на пятую минуту»,
/// «включи видео сначала».
pub(super) fn seek_of(phrase: &str) -> Option<SettingCmd> {
    let (words, n) = split_words::<12>(phrase)?;
    let w = &words[..n];
    let place = place_in(w);
    let time = place.or_else(|| duration(w));
    let (from, to) = time.map_or((0, 0), |(_, from, to)| (from, to));
    // «Перемотай через минуту» это другое дело: позже.
    if to > from && is_in(w[from], &["через", "за"]) {
        return None;
    }
    let has = |list: &[&str]| {
        let mut rest = w[..from].iter().chain(&w[to..]);
        rest.any(|x| is_in(x, list))
    };
    let known = [
        WIND, UNWIND, ROLL, AHEAD, BACK, LITTLE, START, MIDDLE, END, BESIDE, PLAYS, FILLER,
    ];
    let mut rest = w[..from].iter().chain(&w[to..]);
    if !rest.all(|x| known.iter().any(|l| is_in(x, l))) {
        return None;
    }
    let video = has(PLAYS);
    let verb = has(WIND) || has(UNWIND) || (has(ROLL) && (time.is_some() || video));
    let back = has(BACK) || has(UNWIND);
    let by = |secs: u32| {
        let secs = i32::try_from(secs).ok()?;
        Some(Seek::By(if back { -secs } else { secs }))
    };
    let seek = match time {
        Some((at, ..)) if place.is_some() => (verb || video).then_some(Seek::To(at))?,
        // Без глагола: «на минуту вперёд», «назад на десять секунд», но не «десять минут назад».
        Some((secs, ..)) if verb || has(AHEAD) || (back && is_in(w[from], &["на"])) => by(secs)?,
        None if has(MIDDLE) => (verb || video).then_some(Seek::Share(50))?,
        None if has(END) => (verb && !has(START)).then_some(Seek::Share(100))?,
        None if has(START) => (verb || video).then_some(Seek::To(0))?,
        None if verb && has(LITTLE) => by(LITTLE_SECS)?,
        None if verb && back => by(BACK_SECS)?,
        None if verb && has(AHEAD) => by(AHEAD_SECS)?,
        _ => return None,
    };
    Some(SettingCmd::Seek(seek))
}

/// Голое «дальше» или «продолжай», без слова о том, что продолжать.
#[must_use]
pub fn says_go_on(phrase: &str) -> bool {
    split_words::<4>(phrase).is_some_and(|(words, n)| {
        let w = &words[..n];
        w.iter().any(|x| is_in(x, GO_ON)) && w.iter().all(|x| is_in(x, GO_ON) || is_in(x, FILLER))
    })
}
