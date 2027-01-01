//! Чистые помощники над текстом фразы: свёртка слов, разница двух записей, замена окна.

use alfred_fuzzy::{Ambiguity, phonetic_key};

use super::{CORRECTION_PREFIXES, MAX_VARIANTS};

/// Слово в свёрнутом виде: нижний регистр, `ё` → `е`, без знаков по краям.
pub(super) use alfred_fuzzy::edge_fold as norm_word;

/// Фраза в свёрнутом виде: слова через пробел.
pub(super) fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split_whitespace() {
        let n = norm_word(w);
        if n.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&n);
    }
    out
}

pub(super) fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().chain(c).collect::<String>()
    })
}

pub(super) fn key_of_phrase(s: &str) -> String {
    let mut k = String::new();
    for w in s.split_whitespace() {
        phonetic_key(w, &mut k);
    }
    k
}

/// Фраза без начала-исправления: `(остаток, было ли начало)`. Пустой остаток — не исправление.
pub(super) fn strip_correction(text: &str) -> (&str, bool) {
    let words: Vec<(usize, &str)> = text
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w))
        .collect();
    for prefix in CORRECTION_PREFIXES {
        if words.len() <= prefix.len() {
            continue;
        }
        if prefix
            .iter()
            .zip(&words)
            .all(|(p, (_, w))| norm_word(w) == *p)
        {
            let at = words[prefix.len()].0;
            return (&text[at..], true);
        }
    }
    (text, false)
}

/// Срезаемое начало исправления («нет, не то, ») или пусто.
pub(crate) fn correction_start(text: &str) -> &str {
    let (body, _) = strip_correction(text);
    &text[..text.len() - body.len()]
}

/// Слова фразы по порядку, в свёрнутом виде.
pub(super) fn words_of(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(norm_word)
        .filter(|w| !w.is_empty())
        .collect()
}

/// Отличающиеся куски двух фраз: `(у первой, у второй)`. Равное число слов сравнивается
/// по позициям, разное — после отбрасывания общего начала и конца. Куски не длиннее трёх слов.
pub(super) fn diff_segments(a: &str, b: &str) -> Vec<(String, String)> {
    let (wa, wb) = (words_of(a), words_of(b));
    if wa.len() == wb.len() {
        return wa
            .iter()
            .zip(&wb)
            .filter(|(x, y)| x != y)
            .map(|(x, y)| (x.clone(), y.clone()))
            .collect();
    }
    let pre = wa.iter().zip(&wb).take_while(|(x, y)| x == y).count();
    let suf = wa[pre..]
        .iter()
        .rev()
        .zip(wb[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (ma, mb) = (&wa[pre..wa.len() - suf], &wb[pre..wb.len() - suf]);
    if (1..=3).contains(&ma.len()) && (1..=3).contains(&mb.len()) {
        vec![(ma.join(" "), mb.join(" "))]
    } else {
        Vec::new()
    }
}

/// Заменить в `text` окно слов `[start, start+used)` на `with`.
pub(super) fn replace_window(text: &str, a: &Ambiguity, with: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::with_capacity(words.len());
    out.extend(&words[..a.start.min(words.len())]);
    out.push(with);
    out.extend(words.iter().skip(a.start + a.used));
    out.join(" ")
}

/// Начало записи, в которой мозгу отданы несколько вариантов услышанного.
const HEARD: &str = "услышано: ";

/// Первый вариант из записи [`said_to_brain`]: фраза, как её расслышал основной слух.
#[cfg(feature = "brain")]
pub(crate) fn first_heard(said: &str) -> &str {
    said.strip_prefix(HEARD)
        .and_then(|v| v.split(" / ").next())
        .unwrap_or(said)
}

/// Текст для мозга: один вариант — как слышали; несколько — «услышано: A / B».
pub(super) fn said_to_brain(
    body: &str,
    p_text: &str,
    a_text: Option<&str>,
    list: &[String],
) -> String {
    let mut v: Vec<&str> = Vec::new();
    for t in std::iter::once(body)
        .chain(a_text)
        .chain(std::iter::once(p_text))
        .chain(list.iter().map(String::as_str))
    {
        if v.len() < MAX_VARIANTS && !v.iter().any(|x| norm(x) == norm(t)) {
            v.push(t);
        }
    }
    if v.len() <= 1 {
        body.to_owned()
    } else {
        format!("{HEARD}{}", v.join(" / "))
    }
}

/// Догадка словаря отличается от сказанного лишь окончаниями: «в телеге» и «телега». Мозгу она ничего
/// не говорит.
pub(super) fn only_endings(said: &str, guess: &str) -> bool {
    let (said, guess) = (norm(said), norm(guess));
    let (mut a, mut b) = (said.split(' '), guess.split(' '));
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if alfred_fuzzy::same_word(x, y) => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub(super) fn dedupe(list: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::with_capacity(list.len());
    list.retain(|t| {
        let n = norm(t);
        if seen.contains(&n) {
            false
        } else {
            seen.push(n);
            true
        }
    });
}
