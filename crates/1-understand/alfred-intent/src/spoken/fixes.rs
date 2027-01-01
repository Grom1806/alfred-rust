//! Поправка к уже сделанному: «нет, не так», «не хром, а блокнот».

use super::repair::replace;
use super::words::{
    CONTENT_VERBS, PREPOSITIONS, as_said, imperative_of, is_any, is_number, leading, starts_with,
    strip_lead, words,
};
use super::{MAX_OBJECT, MAX_WORDS};
use crate::compound::looks_imperative;
use crate::normalize::{fold, trim_edges};

/// Поправка к уже сделанному: «нет, не так, а вот так», «я сказал блокнот», «не хром, а блокнот».
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Correction {
    /// «Не так», «неправильно»: что именно исправить, не сказано.
    Bare,
    /// Сказано, как надо.
    Said {
        /// Как надо, словами хозяина: «на тридцать», «блокнот», «закрой хром».
        fix: String,
        /// Вместо чего («не хром, а блокнот» даёт «хром»).
        wrong: Option<String>,
        /// Фраза начата словами поправки («нет», «не то», «лучше»). Без них «открой блокнот, а не
        /// хром» поправка, только если `wrong` было в прошлой просьбе ([`mentions`]).
        marked: bool,
        /// Хозяин прямо назвал сделанное неверным. Без этого («нет, …», «лучше …») фраза может
        /// быть и новой просьбой.
        sure: bool,
        /// Понять может только мозг: «не так громко», «ещё чуть-чуть».
        vague: bool,
    },
}

/// Начала, которыми сделанное прямо называют неверным.
const WRONG: &[&[&str]] = &[
    &["ты", "не", "так", "понял"],
    &["ты", "не", "то", "сделал"],
    &["ты", "не", "понял"],
    &["я", "не", "это", "просил"],
    &["я", "не", "это", "просила"],
    &["я", "не", "это", "имел", "в", "виду"],
    &["я", "не", "это", "имела", "в", "виду"],
    &["я", "не", "об", "этом"],
    &["я", "сказал"],
    &["я", "сказала"],
    &["я", "имел", "в", "виду"],
    &["я", "имела", "в", "виду"],
    &["неправильно"],
    &["неверно"],
    &["не", "так"],
    &["не", "то"],
    &["не", "туда"],
    &["не", "тот"],
    &["не", "та"],
];

/// Начала, после которых бывает и поправка, и новая просьба.
const MAYBE_WRONG: &[&[&str]] = &[
    &["нет"],
    &["лучше"],
    &["а", "лучше"],
    &["вернее"],
    &["точнее"],
    &["то", "есть"],
    &["ой"],
    &["в", "смысле"],
];

/// Слова между «не так» и тем, как надо. «Я просил» само по себе поправкой не считается.
const BETWEEN: &[&[&str]] = &[
    &["вот", "так"],
    &["вот"],
    &["надо", "было"],
    &["надо"],
    &["нужно", "было"],
    &["нужно"],
    &["должно", "быть"],
    &["я", "просил"],
    &["я", "просила"],
    &["я", "хотел"],
    &["я", "хотела"],
    &["это"],
    &["а"],
    &["ну"],
    &["хотя"],
    &["э"],
    &["ээ"],
    &["эм"],
    &["альфред"],
    &["пожалуйста"],
    &["слушай"],
];

/// Меру («ещё», «поменьше») к прошлой просьбе приложит только мозг.
const DEGREE: &[&str] = &[
    "еще",
    "чуть",
    "немного",
    "больше",
    "меньше",
    "побольше",
    "поменьше",
    "слишком",
    "сильнее",
    "опять",
    "снова",
];

/// После «нет» это ответ или благодарность, а не поправка.
const NOT_A_FIX: &[&str] = &[
    "не",
    "надо",
    "нужно",
    "стоит",
    "спасибо",
    "все",
    "хорошо",
    "нормально",
    "ничего",
    "правильно",
    "верно",
    "так",
    "пойдет",
    "ладно",
];

/// Поправка ли это к тому, что только что сделано. Была ли прошлая просьба, знает вызывающий.
#[must_use]
pub fn correction(text: &str) -> Option<Correction> {
    let raw: Vec<&str> = text
        .split_whitespace()
        .filter(|w| !trim_edges(w).is_empty())
        .collect();
    let all: Vec<String> = raw.iter().map(|w| fold(trim_edges(w))).collect();
    let (mut at, mut sure, mut maybe, mut vague) = (0, false, false, false);
    while at < all.len() {
        let rest = &all[at..];
        if let Some(n) = leading(rest, WRONG) {
            // «Не так громко» это мера, а «не так, громко» и «не так, а громко» нет.
            // Слух знаков не ставит, поэтому «не то блокнот» остаётся поправкой.
            let runs_on = rest[0] == "не"
                && rest[1] != "то"
                && raw[at + n - 1].ends_with(char::is_alphanumeric)
                && rest.get(n).is_some_and(|w| !opens_a_fix(w));
            (at, sure, vague) = (at + n, true, runs_on);
        } else if let Some(n) = leading(rest, MAYBE_WRONG) {
            (at, maybe) = (at + n, true);
        } else if let Some(n) = leading(rest, BETWEEN) {
            at += n;
        } else {
            break;
        }
    }
    let mut said = &all[at..];
    // «Не так ли?», «не то чтобы», «нет ли у меня файла»: не поправка.
    if said.first().is_some_and(|w| is_any(w, &["ли", "чтобы"])) {
        return None;
    }
    let mut wrong = None;
    let mut span = at..all.len();
    if let Some((what, instead)) = instead_of(said) {
        span = at + instead.start..at + instead.end;
        (wrong, said) = (Some(what), &all[span.clone()]);
    }
    let marked = sure || maybe;
    if !marked && wrong.is_none() {
        return None;
    }
    if said.is_empty() {
        return sure.then_some(Correction::Bare);
    }
    if !sure && (said.iter().all(|w| is_any(w, NOT_A_FIX)) || said.len() > MAX_WORDS) {
        return None;
    }
    // «Нет, ещё тише» продолжает сделанное: код его не отменяет, а мозгу надо знать, о чём речь.
    vague |= said.iter().any(|w| is_any(w, DEGREE));
    Some(Correction::Said {
        fix: trim_edges(&raw[span].join(" ")).to_owned(),
        wrong,
        marked,
        sure,
        vague,
    })
}

/// Слово, с которого начинается «как надо», даже если перед ним не было паузы.
fn opens_a_fix(word: &str) -> bool {
    word == "а"
        || is_any(word, PREPOSITIONS)
        || is_number(word)
        || imperative_of(word).is_some()
        || BETWEEN.iter().any(|b| b[0] == word)
        || MAYBE_WRONG.iter().chain(WRONG).any(|b| b[0] == word)
}

/// «Не хром, а блокнот» и «блокнот, а не хром»: что неверно и как надо.
fn instead_of(said: &[String]) -> Option<(String, std::ops::Range<usize>)> {
    let plain = |w: &[String]| {
        !w.is_empty()
            && w.len() <= MAX_OBJECT
            && !w
                .iter()
                .any(|x| looks_imperative(x) || imperative_of(x).is_some())
    };
    if said.first().is_some_and(|w| w == "не") {
        let but = said.iter().position(|w| w == "а")?;
        let (what, instead) = (&said[1..but], but + 1..said.len());
        return (plain(what) && !instead.is_empty()).then(|| (what.join(" "), instead));
    }
    let but = (1..said.len()).find(|&i| starts_with(&said[i..], &["а", "не"]))?;
    let what = &said[but + 2..];
    plain(what).then(|| (what.join(" "), 0..but))
}

/// Названо ли в просьбе то, что поправка считает неверным.
#[must_use]
pub fn mentions(request: &str, wrong: &str) -> bool {
    let said = words(request);
    words(wrong).iter().all(|w| said.contains(w))
}

/// Одно ли это число («40», «на 40»): по нему одному не понять, о чём речь.
#[must_use]
pub fn only_number(text: &str) -> bool {
    words(text)
        .iter()
        .all(|w| is_number(w) || is_any(w, PREPOSITIONS))
}

/// Просит ли поправка только вернуть прежнее: «отмени», «верни как было».
#[must_use]
pub fn takes_back(fix: &str) -> bool {
    const BACK: &[&str] = &["отмени", "отменить", "верни", "вернуть", "откати", "убери"];
    const AROUND: &[&str] = &[
        "как",
        "было",
        "назад",
        "обратно",
        "все",
        "это",
        "сделанное",
        "пожалуйста",
        "и",
    ];
    let said = words(fix);
    (said.iter().any(|w| is_any(w, BACK)) || said.join(" ") == "как было")
        && said.iter().all(|w| is_any(w, BACK) || is_any(w, AROUND))
}

/// Прошлая просьба с поправкой на своём месте: «громкость на пятьдесят» и «на тридцать» дают
/// «громкость на тридцать». `None`, если место неясно (решает мозг) или поправка сама целая
/// просьба.
#[must_use]
pub fn amended(request: &str, fix: &str, wrong: Option<&str>) -> Option<String> {
    let all = words(request);
    let (said, _) = strip_lead(&all);
    // Две просьбы или свободный текст: что именно исправлено, по словам не решить.
    if said.len() > MAX_WORDS
        || said
            .iter()
            .any(|w| is_any(w, CONTENT_VERBS) || is_any(w, &["и", "потом", "затем", "что"]))
    {
        return None;
    }
    if wrong.is_some_and(|w| !mentions(request, w)) {
        return None;
    }
    let fixed = replace(said, &words(fix)).filter(|w| *w != words(fix))?;
    Some(as_said(&fixed.join(" "), &[fix, request]))
}
