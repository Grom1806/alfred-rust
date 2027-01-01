//! Живая речь: слова-паразиты, просьба вежливым вопросом, глагол в конце и поправка на ходу.
//!
//! Грамматика команд ждёт «глагол, цель». Люди говорят иначе: «ну открой это самое блокнот»,
//! «не мог бы ты закрыть хром», «таймер поставь на пять минут», «открой хром, ой, то есть
//! блокнот». Здесь фраза приводится к виду команды; что она значит, решает обычный разбор.
//!
//! Правила осторожности:
//! - поправка, которую нельзя понять однозначно, уходит мозгу: первая половина фразы уже неверна;
//! - вопрос («как открыть …») и отрицание («не закрывай …») командой не становятся;
//! - в тексте диктовки, поиска и памяти слова не трогаем: это слова хозяина, а не команда.

use crate::compound::looks_imperative;
pub use fixes::{Correction, amended, correction, mentions, only_number, takes_back};
pub(crate) use repair::{Repair, corrects, repair, turns_back};
use words::{
    ABILITY, CONTENT_VERBS, HESITATION, LEAD, NOT_A_REQUEST, PREPOSITIONS, as_said, is_any,
    is_imperative, leading, strip_lead, words,
};
pub(crate) use words::{
    command_verbs, imperative_of, is_command_verb, is_lead, is_preposition, is_request_verb,
    without_manner,
};

/// Самая длинная часть фразы, которую приводим к команде, слов: дальше это уже рассказ.
const MAX_WORDS: usize = 14;
/// Сколько слов может стоять перед глаголом («в папке документы найди …»).
const MAX_BEFORE: usize = 5;
/// Сколько слов цели можно заменить поправкой без других опор.
const MAX_OBJECT: usize = 3;

/// Просьба в виде вопроса о возможности («можно удалить файл?»). Безобидное по ней делается сразу,
/// а удаление, закрытие и выключение нет: хозяин мог только спросить.
pub(crate) fn asks_ability(text: &str) -> bool {
    let all = words(text);
    (0..all.len())
        .take_while(|&i| i == 0 || is_any(&all[i - 1], LEAD))
        .any(|i| leading(&all[i..], ABILITY).is_some())
}

/// Просьба начинается не с «открой», а с «открывай», «откроем», «открыть».
pub(crate) fn other_form(text: &str) -> bool {
    let all = words(text);
    let (said, _) = strip_lead(&all);
    said.first()
        .is_some_and(|w| imperative_of(w).is_some_and(|verb| verb != w))
}

/// Запрет: «не открывай хром», «удалить договор нельзя». По звучанию он неотличим от самой
/// команды, поэтому решает мозг.
/// «Включи „не беспокоить“» и «не мог бы ты открыть» сюда не относятся.
pub(crate) fn forbids(text: &str) -> bool {
    let all = words(text);
    let (said, modal) = strip_lead(&all);
    let never = |w: Option<&String>| w.is_some_and(|w| is_any(w, &["нельзя", "рано"]));
    if never(said.first()) || (never(said.last()) && !is_imperative(&said[0])) {
        return true;
    }
    !modal
        && said.first().is_some_and(|w| w == "не")
        && said
            .get(1)
            .is_some_and(|w| looks_imperative(w) || imperative_of(w).is_some())
}

/// Та же просьба в виде «глагол, цель»: варианты по порядку, разбирать до первого понятого.
/// Пусто, если это не просьба или приводить нечего.
pub(crate) fn as_command(text: &str) -> Vec<String> {
    let all = words(text);
    if all.is_empty() || all.len() > MAX_WORDS {
        return Vec::new();
    }
    let (said, modal) = strip_lead(&all);
    if said.iter().any(|w| is_any(w, CONTENT_VERBS)) {
        return Vec::new();
    }
    let mut clean: Vec<String> = Vec::with_capacity(said.len());
    let mut i = 0;
    while i < said.len() {
        if let Some(n) = leading(&said[i..], HESITATION) {
            i += n;
        } else {
            clean.push(said[i].clone());
            i += 1;
        }
    }
    if clean.iter().any(|w| is_any(w, NOT_A_REQUEST)) {
        return Vec::new();
    }
    if clean
        .iter()
        .any(|w| matches!(imperative_of(w), Some("открой" | "зайди" | "перейди")))
    {
        // «Открой ютуб в браузере»: сайт и так открывается там. В поиске («найди в интернете») это
        // место, где искать, поэтому остаётся.
        if let Some(i) = clean
            .windows(2)
            .position(|p| p[0] == "в" && is_any(&p[1], &["браузере", "интернете"]))
        {
            clean.drain(i..i + 2);
            // Одно имя могло быть и установленной программой, а просят страницу.
            if i == 2 && clean.len() == 2 {
                clean.insert(1, "сайт".to_owned());
            }
        }
        // «Открой быстро телеграм», «открой ютуб заново»: открывают то же самое.
        let words: Vec<&str> = clean.iter().map(String::as_str).collect();
        clean = without_manner(&words)
            .into_iter()
            .map(str::to_owned)
            .collect();
    }
    let verb_at = |w: &String| {
        if modal || is_imperative(w) {
            imperative_of(w)
        } else {
            None
        }
    };
    // «Закроем хром»: вместе, но просьба та же. Только в начале, иначе это рассказ.
    let first = clean.first().and_then(|w| imperative_of(w));
    let found: Vec<(usize, &str)> = clean
        .iter()
        .enumerate()
        .filter_map(|(i, w)| if i == 0 { first } else { verb_at(w) }.map(|v| (i, v)))
        .collect();
    let [(at, verb)] = found[..] else {
        return Vec::new();
    };
    if at > MAX_BEFORE {
        return Vec::new();
    }
    let before: Vec<String> = clean[..at]
        .iter()
        .filter(|w| *w != "мне")
        .cloned()
        .collect();
    let after = &clean[at + 1..];
    let build = |a: &[String], b: &[String]| {
        let mut s = String::from(verb);
        for w in a.iter().chain(b) {
            s.push(' ');
            s.push_str(w);
        }
        as_said(&s, &[text])
    };
    if before.is_empty() {
        let same = build(after, &[]);
        return if words(&same) == all {
            Vec::new()
        } else {
            vec![same]
        };
    }
    // «На пять минут поставь таймер»: уточнение уходит в конец, цель («хром закрой») к глаголу.
    let object_first = build(&before, after);
    let object_last = build(after, &before);
    if after.is_empty() {
        vec![object_first]
    } else if is_any(&before[0], PREPOSITIONS) {
        vec![object_last, object_first]
    } else {
        vec![object_first, object_last]
    }
}

mod fixes;
mod repair;
mod words;

#[cfg(test)]
mod tests;
