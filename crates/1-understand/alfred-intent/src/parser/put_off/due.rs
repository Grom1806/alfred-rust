//! Что из просьбы делать сейчас, а что к сроку: «закрой хром, а комп выключи через час».
//!
//! Срок относится к своему делу. Если он сказан после нескольких дел («закрой хром и выключи звук через
//! час»), по словам не решить, чей он: код такое сам не делает, мозг решает по смыслу.

use super::{How, Mark, any, at, binds, mark_at};
use crate::parser::row::{begs, gap};
use crate::parser::waits::{Word, index};

/// После них другая мысль, и прошлый срок к ней не относится.
const TURNS: &[&str] = &["а", "но", "зато"];
/// После них следующее дело по порядку.
const NEXT: &[&str] = &["потом", "затем"];
const RIGHT_NOW: &[&str] = &["сейчас", "сразу", "немедленно"];
/// Хозяин передумал о том же деле: «удали файл отчёт, а нет, лучше завтра».
const SECOND_THOUGHT: &[&str] = &["нет", "лучше", "хотя", "впрочем", "давай", "ладно"];

/// Когда хозяин просил сделать часть просьбы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Сейчас.
    Now,
    /// К сроку или после события.
    Later,
    /// Чей срок, из слов не видно.
    Unsure,
}

/// Одно дело из просьбы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    /// Его слова без срока: «комп выключи».
    pub deed: String,
    /// Когда его делать.
    pub due: Due,
}

/// Чем часть отделена от прошлой.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cut {
    Join,
    Turn,
    Next,
}

/// Дело занимает слова `[from, to)`. Срок перед ним тоже его.
struct Deed {
    from: usize,
    to: usize,
    verb: Option<usize>,
    /// Дела, между которыми только «и» или запятая.
    group: usize,
    /// Началось с «потом».
    next: bool,
    due: Due,
}

/// Дела просьбы, в которой хоть одно отложено, и сами сроки; иначе пусто.
fn timed(text: &str, words: &[Word<'_>]) -> (Vec<Deed>, Vec<Mark>) {
    let marks: Vec<Mark> = (0..words.len())
        .filter_map(|i| mark_at(words, i))
        .filter(|m| binds(text, words, m))
        .map(|m| with_event(text, words, m))
        .collect();
    if marks.is_empty() {
        return (Vec::new(), marks);
    }
    let mut deeds = deeds(text, words, &marks);
    for mark in &marks {
        put_later(&mut deeds, mark);
    }
    // «Через час закрой хром, потом выключи звук»: второе после первого, а оно отложено.
    for k in 1..deeds.len() {
        if deeds[k].next && deeds[k].due == Due::Now && deeds[k - 1].due != Due::Now {
            deeds[k].due = Due::Unsure;
        }
    }
    (deeds, marks)
}

/// Все ли дела, начатые в `text` не дальше места `end`, просят сделать сейчас.
pub(in crate::parser) fn due_now(text: &str, end: usize) -> bool {
    let words = index(text);
    let (deeds, marks) = timed(text, &words);
    // «Какая погода в Казани и выключи свет через час»: вопрос перед глаголом к его сроку не относится.
    let begins = |d: &Deed| {
        let own = d.verb.filter(|v| {
            let before = d.from..*v;
            !marks.iter().any(|m| before.contains(&m.from))
        });
        words[own.unwrap_or(d.from)].from
    };
    let mut begun = deeds.iter().filter(|d| begins(d) <= end);
    begun.all(|d| d.due == Due::Now)
}

/// Дела просьбы, в которой хоть одно отложено; иначе пусто.
#[must_use]
pub fn shares(text: &str) -> Vec<Share> {
    let words = index(text);
    let (deeds, marks) = timed(text, &words);
    let timed = |i: usize| marks.iter().any(|m| (m.from..m.to).contains(&i));
    let mut verb = "";
    let share = |deed: &Deed| {
        let own = |i: &usize| !timed(*i) && !any(&words[*i], RIGHT_NOW);
        let said: Vec<&str> = deed
            .verb
            .map_or_else(|| vec![verb], |_| Vec::new())
            .into_iter()
            .chain((deed.from..deed.to).filter(own).map(|i| words[i].said))
            .collect();
        if let Some(i) = deed.verb {
            verb = words[i].said;
        }
        let span = deed.from..deed.to;
        let now = span.clone().any(|i| !timed(i) && any(&words[i], RIGHT_NOW));
        let marked = marks.iter().any(|m| span.contains(&m.from));
        Share {
            deed: said.join(" "),
            due: if now && !marked { Due::Now } else { deed.due },
        }
    };
    deeds.iter().map(share).collect()
}

/// У «когда скачается фильм» к сроку относится всё условие, а не одно «когда».
fn with_event(text: &str, words: &[Word<'_>], mark: Mark) -> Mark {
    if mark.how != How::Event {
        return mark;
    }
    let ends = |&i: &usize| begs(words, i) || gap(text, words, i).contains(',');
    let to = (mark.to..words.len()).find(ends).unwrap_or(words.len());
    Mark { to, ..mark }
}

/// Отметить дела, к которым относится срок `mark`.
fn put_later(deeds: &mut [Deed], mark: &Mark) {
    let own = deeds.iter().rposition(|d| d.from <= mark.from).unwrap_or(0);
    let Some(deed) = deeds.get_mut(own) else {
        return;
    };
    deed.due = Due::Later;
    let group = deed.group;
    let before = deed.verb.is_none_or(|v| mark.from < v);
    let first = own == 0 || deeds[own - 1].group != group;
    for (k, other) in deeds.iter_mut().enumerate() {
        if k == own || other.group != group || other.due != Due::Now {
            continue;
        }
        match (before, first) {
            // «Завтра закрой хром и выключи звук».
            (true, true) => other.due = Due::Later,
            // «Выключи звук и через час включи»: первое сейчас.
            (true, false) if k < own => {}
            _ => other.due = Due::Unsure,
        }
    }
}

/// Граница перед словом `i` и сколько слов занимает сама связка.
fn cut(text: &str, words: &[Word<'_>], i: usize) -> Option<(Cut, usize)> {
    if at(&words[i..], &["после", "этого"]) {
        return Some((Cut::Next, 2));
    }
    if i + 1 < words.len() {
        for (cut, list) in [(Cut::Next, NEXT), (Cut::Turn, TURNS), (Cut::Join, &["и"])] {
            if any(&words[i], list) {
                return Some((cut, 1));
            }
        }
    }
    let sign = if i > 0 { gap(text, words, i) } else { "" };
    if sign.contains(['.', ';', '!', '?']) {
        Some((Cut::Turn, 0))
    } else {
        sign.contains(',').then_some((Cut::Join, 0))
    }
}

/// Разрезать просьбу на дела. Часть без глагола остаётся у соседа, а после «а» получает прошлый глагол:
/// «закрой хром, а через час телеграм».
fn deeds(text: &str, words: &[Word<'_>], marks: &[Mark]) -> Vec<Deed> {
    let timed = |i: usize| marks.iter().any(|m| (m.from..m.to).contains(&i));
    let mut found: Vec<Deed> = Vec::new();
    let (mut group, mut lead) = (0, None);
    let mut at = 0;
    while at < words.len() {
        let mut kind = Cut::Join;
        while at < words.len()
            && let Some((cut, len)) = cut(text, words, at)
        {
            kind = kind.max(cut);
            at += len;
            if len == 0 {
                break;
            }
        }
        if found.is_empty() {
            kind = Cut::Join;
        }
        let from = at;
        at += 1;
        while at < words.len() && cut(text, words, at).is_none() {
            at += 1;
        }
        let to = at.min(words.len());
        if from >= to {
            break;
        }
        if kind != Cut::Join {
            group += 1;
        }
        let verb = (from..to).find(|&i| !timed(i) && begs(words, i));
        let only_time = (from..to)
            .all(|i| timed(i) || any(&words[i], RIGHT_NOW) || any(&words[i], SECOND_THOUGHT));
        let same_group = found.last().is_some_and(|d| d.group == group);
        if verb.is_some() || kind != Cut::Join && !only_time {
            found.push(Deed {
                from: lead.take().unwrap_or(from),
                to,
                verb,
                group,
                next: kind == Cut::Next,
                due: Due::Now,
            });
        } else if same_group && !only_time {
            if let Some(last) = found.last_mut() {
                last.to = to;
            }
        } else if !same_group && kind == Cut::Join {
            // «Когда скачается фильм, закрой хром»: срок стоит перед своим делом.
            lead.get_or_insert(from);
        } else if kind != Cut::Join {
            // «…, но не сейчас»: это всё ещё о прошлом деле.
            group -= 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::Due::{Later, Now, Unsure};
    use super::shares;

    #[test]
    fn every_deed_has_its_own_time() {
        for (said, want) in [
            ("закрой хром и выключи звук", vec![]),
            (
                "закрой хром, а комп выключи через час",
                vec![("закрой хром", Now), ("комп выключи", Later)],
            ),
            (
                "закрой хром, а через час телеграм",
                vec![("закрой хром", Now), ("закрой телеграм", Later)],
            ),
            (
                "завтра закрой хром и выключи звук",
                vec![("закрой хром", Later), ("выключи звук", Later)],
            ),
            // Чей это час, по словам не видно.
            (
                "закрой хром и выключи звук через час",
                vec![("закрой хром", Unsure), ("выключи звук", Later)],
            ),
            (
                "выключи звук и через час включи",
                vec![("выключи звук", Now), ("включи", Later)],
            ),
            (
                "когда скачается фильм, закрой хром",
                vec![("закрой хром", Later)],
            ),
            // Передумал: это всё ещё о том же деле.
            (
                "удали файл отчёт, а нет, лучше завтра",
                vec![("удали файл отчёт", Later)],
            ),
        ] {
            let got = shares(said);
            let got: Vec<_> = got.iter().map(|s| (s.deed.as_str(), s.due)).collect();
            assert_eq!(got, want, "{said}");
        }
    }
}
