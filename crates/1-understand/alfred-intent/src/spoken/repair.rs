//! Поправка на ходу: «открой хром, ой, то есть блокнот».

use super::words::{
    CONTENT_VERBS, PREPOSITIONS, REPAIR, TAKE_BACK, as_said, imperative_of, is_any, is_number,
    leading, numbers, starts_with, strip_lead, words,
};
use super::{MAX_OBJECT, MAX_WORDS};

/// Что вышло из поиска поправки.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Repair {
    /// Поправки нет: разбирать как сказано.
    Absent,
    /// Поправка есть, но что имелось в виду, неясно: только мозг.
    Unclear,
    /// Команда с учётом поправки.
    Fixed(String),
}

/// Какое число фразы исправляет новое. С предлогом («на тридцать») то, что стоит после такого же
/// предлога; без него последнее, и только если за ним не больше одного слова («минут»): дальше
/// идёт уже другое («в пять, что нет двух билетов»).
fn corrected_number(before: &[String], preposition: Option<&String>) -> Option<(usize, usize)> {
    let all = numbers(before);
    let after_same = |(from, _): &&(usize, usize)| {
        *from > 0 && preposition.is_some_and(|p| before[from - 1] == *p)
    };
    if let Some(n) = all.iter().rev().find(after_same) {
        return Some(*n);
    }
    let last = *all.last()?;
    (last.1 + 1 >= before.len()).then_some(last)
}

/// Найти поправку на ходу и собрать команду, которую хозяин имел в виду.
pub(crate) fn repair(text: &str) -> Repair {
    let all = words(text);
    if all.len() > MAX_WORDS {
        return Repair::Absent;
    }
    let (said, _) = strip_lead(&all);
    if said.iter().any(|w| is_any(w, CONTENT_VERBS)) {
        return Repair::Absent;
    }
    // Без глагола («громкость пятьдесят, ой, тридцать») поправкой бывает только число.
    let asks = said.iter().any(|w| imperative_of(w).is_some());
    if !asks && !said.iter().any(|w| is_number(w)) {
        return Repair::Absent;
    }
    if TAKE_BACK
        .iter()
        .any(|p| said.len() > p.len() && starts_with(&said[said.len() - p.len()..], p))
    {
        return Repair::Unclear;
    }
    if let Some(fixed) = contrast(said) {
        return Repair::Fixed(as_said(&fixed.join(" "), &[text]));
    }
    // Последняя поправка главная: «хром, ой, блокнот, нет, калькулятор».
    let Some((at, len)) = (1..said.len())
        .rev()
        .find_map(|i| leading(&said[i..], REPAIR).map(|n| (i, n)))
    else {
        return Repair::Absent;
    };
    let after = &said[at + len..];
    if after.first().is_some_and(|w| w == "ли") {
        return Repair::Absent;
    }
    // «Ой, то есть», «нет, вернее»: несколько слов поправки подряд.
    let mut end = at;
    while let Some(n) =
        (1..=2).find(|n| end > *n && leading(&said[end - n..end], REPAIR) == Some(*n))
    {
        end -= n;
    }
    let before = &said[..end];
    // «Напомни, что нет билетов»: после «что» идёт текст напоминания.
    if before.iter().any(|w| w == "напомни") && before.iter().any(|w| is_any(w, &["что", "чтобы"]))
    {
        return Repair::Absent;
    }
    match replace(before, after) {
        Some(fixed) => Repair::Fixed(as_said(&fixed.join(" "), &[text])),
        None if !asks || before.iter().any(|w| w == "напомни") => Repair::Absent,
        None => Repair::Unclear,
    }
}

/// Передумал ли хозяин посреди фразы: «открой хром, нет, блокнот», «… а, не надо», «не хром, а блокнот».
/// Что он имел в виду, решит вся фраза, а начатое раньше её конца надо остановить.
pub(crate) fn turns_back(text: &str) -> bool {
    let all = words(text);
    let turns = |i: usize| {
        let next = &all[i..];
        is_any(&next[0], &["стоп", "подожди", "постой"])
            || [REPAIR, TAKE_BACK]
                .iter()
                .any(|p| leading(next, p).is_some())
    };
    (1..all.len()).any(turns) || contrast(&all).is_some()
}

/// Есть ли поправка внутри слов, которые код только переносит: «поищи в интернете, нет, лучше на ютубе
/// гимнастику». Одно «нет» или «хотя» не в счёт: «почему нет звука» так и спрашивают.
pub(crate) fn corrects(text: &str) -> bool {
    let said = words(text);
    (0..said.len()).any(|i| {
        leading(&said[i..], REPAIR)
            .is_some_and(|n| n > 1 || is_any(&said[i], &["ой", "вернее", "точнее"]))
    })
}

/// «Закрой хром, а не блокнот», «не хром, а блокнот открой»: остаётся то, что без «не».
fn contrast(said: &[String]) -> Option<Vec<String>> {
    let has_verb = |w: &[String]| w.iter().any(|x| imperative_of(x).is_some());
    if let Some(at) = (1..said.len()).find(|&i| starts_with(&said[i..], &["а", "не"]))
        && has_verb(&said[..at])
        && !has_verb(&said[at..])
        && at + 2 < said.len()
    {
        return Some(said[..at].to_vec());
    }
    let not = said.iter().position(|w| w == "не")?;
    let but = not + said[not..].iter().position(|w| w == "а")?;
    let wrong = &said[not + 1..but];
    if wrong.is_empty() || wrong.len() > MAX_OBJECT || has_verb(wrong) || but + 1 == said.len() {
        return None;
    }
    Some([&said[..not], &said[but + 1..]].concat())
}

/// Поставить поправку на место того, что она исправляет. `None` - место неясно.
pub(super) fn replace(before: &[String], after: &[String]) -> Option<Vec<String>> {
    let (after, _) = strip_lead(after);
    if after.is_empty() {
        return None;
    }
    // Другое действие с тем же: «выключи компьютер, нет, перезагрузи».
    if let ([verb], [first, object @ ..]) = (after, before)
        && imperative_of(verb).is_some()
        && imperative_of(first).is_some()
    {
        return Some([after, object].concat());
    }
    // Новая просьба целиком: «открой хром, нет, закрой блокнот».
    if imperative_of(&after[0]).is_some() {
        return Some(after.to_vec());
    }
    // Другое число: «на пятьдесят, нет, на тридцать». Слова после числа («минут») остаются.
    if let Some(&(a, b)) = numbers(after).first()
        && after[..a].iter().all(|w| is_any(w, PREPOSITIONS))
        && let Some((from, to)) = corrected_number(before, after[..a].last())
    {
        let rest = if b < after.len() {
            &after[b..]
        } else {
            &before[to..]
        };
        return Some([&before[..from], &after[a..b], rest].concat());
    }
    if before.iter().any(|w| w == "напомни") {
        return None;
    }
    // То же уточнение другими словами: «в документы, нет, в загрузки».
    if is_any(&after[0], PREPOSITIONS) {
        let at = before.iter().rposition(|w| *w == after[0])?;
        return Some([&before[..at], after].concat());
    }
    // Другая цель: только когда кроме глагола и цели во фразе ничего нет.
    let object = &before[1.min(before.len())..];
    let simple = before.first().is_some_and(|w| imperative_of(w).is_some())
        && object.len() <= MAX_OBJECT
        && !object.iter().any(|w| is_any(w, PREPOSITIONS));
    simple.then(|| [&before[..1], after].concat())
}
