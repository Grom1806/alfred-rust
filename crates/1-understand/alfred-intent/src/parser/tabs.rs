//! Много вкладок сразу: «закрой все вкладки кроме этой», «закрой вкладки справа», «верни
//! вкладки», «закрой эту вкладку и верни прошлую».
//!
//! Каждое слово должно быть знакомым: «закрой все вкладки кроме ютуба» и «верни прошлую
//! страницу» просят о другом, их разбирает мозг.

use alfred_domain::{ActionKind, TabSide, WebTabOp};

use crate::normalize::fold;

const MAX_WORDS: usize = 14;
const POLITE: &[&str] = &["альфред", "пожалуйста", "мне", "ка", "теперь", "а", "ну"];
const CLOSE: &[&str] = &["закрой", "закройте", "закрыть"];
const BRING: &[&str] = &["верни", "верните", "вернуть", "восстанови", "восстановить"];
const OPEN: &[&str] = &["открой", "откройте"];
const MANY: &[&str] = &["вкладки", "вкладок"];
const ONE: &[&str] = &["вкладку"];
const THIS: &[&str] = &[
    "этой",
    "эта",
    "эту",
    "текущей",
    "текущую",
    "открытой",
    "активной",
    "нее",
    "данной",
];
const REST: &[&str] = &["остальные", "другие"];
const LAST: &[&str] = &["прошлую", "предыдущую", "прежнюю"];

/// Просьба о нескольких вкладках целиком; `None`: фраза не об этом.
pub(super) fn tabs_of(text: &str) -> Option<ActionKind> {
    let folded = fold(text);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !POLITE.contains(w))
        .collect();
    let (verb, rest) = words.split_first()?;
    if words.len() > MAX_WORDS {
        return None;
    }
    if asks_list(verb, rest) {
        return Some(ActionKind::WebTab { op: WebTabOp::List });
    }
    let op = if CLOSE.contains(verb) {
        swap(rest).or_else(|| close_many(rest).map(WebTabOp::CloseMany))
    } else if BRING.contains(verb) || OPEN.contains(verb) {
        bring_back(rest, BRING.contains(verb)).then_some(WebTabOp::Reopen)
    } else {
        None
    }?;
    Some(ActionKind::WebTab { op })
}

/// «Что в открытых вкладках», «какие вкладки открыты», «что у меня открыто в браузере».
fn asks_list(verb: &str, rest: &[&str]) -> bool {
    const ASK: &[&str] = &[
        "что",
        "какие",
        "какая",
        "сколько",
        "перечисли",
        "назови",
        "покажи",
        "прочитай",
        "расскажи",
    ];
    const TAB: &[&str] = &["вкладки", "вкладок", "вкладках", "вкладка"];
    const OPENED: &[&str] = &["открыто", "открыты", "открыта", "открытые", "открытых"];
    const BROWSER: &[&str] = &["браузере", "хроме", "chrome"];
    const AROUND: &[&str] = &[
        "в",
        "во",
        "у",
        "меня",
        "моих",
        "мои",
        "моем",
        "сейчас",
        "за",
        "есть",
        "все",
        "всех",
        "список",
        "названия",
        "там",
    ];
    let has = |list: &[&str]| rest.iter().any(|w| list.contains(w));
    ASK.contains(&verb)
        && (has(TAB) || has(OPENED) && has(BROWSER))
        && only(rest, &[TAB, OPENED, BROWSER, AROUND])
}

fn only(words: &[&str], lists: &[&[&str]]) -> bool {
    words.iter().all(|w| lists.iter().any(|l| l.contains(w)))
}

fn close_many(words: &[&str]) -> Option<TabSide> {
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if !has(MANY) {
        return None;
    }
    if let Some(at) = words.iter().position(|w| *w == "кроме") {
        let (before, after) = (&words[..at], &words[at + 1..]);
        let this = after.iter().any(|w| THIS.contains(w));
        return (this
            && only(before, &[MANY, REST, &["все"]])
            && only(after, &[THIS, &["вкладки"]]))
        .then_some(TabSide::Others);
    }
    let right = has(&["справа", "правее"]);
    let left = has(&["слева", "левее"]);
    let sides: &[&str] = &[
        "справа",
        "правее",
        "слева",
        "левее",
        "все",
        "от",
        "которые",
        "что",
    ];
    match (right, left) {
        (true, false) => only(words, &[MANY, THIS, sides]).then_some(TabSide::Right),
        (false, true) => only(words, &[MANY, THIS, sides]).then_some(TabSide::Left),
        (false, false) => {
            (has(REST) && only(words, &[MANY, REST, &["все"]])).then_some(TabSide::Others)
        }
        (true, true) => None,
    }
}

/// «… эту вкладку и верни прошлую [закрытую] [вкладку]».
fn swap(words: &[&str]) -> Option<WebTabOp> {
    let at = words.iter().position(|w| BRING.contains(w))?;
    let (before, after) = (&words[..at], &words[at + 1..]);
    let fits = only(before, &[THIS, ONE, &["и", "потом", "затем"]])
        && before.iter().any(|w| ONE.contains(w))
        && after.iter().any(|w| LAST.contains(w))
        && only(after, &[LAST, ONE, &["закрытую"]]);
    fits.then_some(WebTabOp::Swap)
}

/// «Верни [закрытые] вкладки»; «открой вкладки» без «закрытые» не об этом.
fn bring_back(words: &[&str], sure: bool) -> bool {
    let closed = words.contains(&"закрытые");
    words.contains(&"вкладки")
        && (sure || closed)
        && only(
            words,
            &[&[
                "вкладки",
                "закрытые",
                "эти",
                "те",
                "все",
                "обратно",
                "назад",
            ]],
        )
}
