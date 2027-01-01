//! Законченное начало просьбы, которую хозяин ещё договаривает: «найди рейсы в Казань и покажи …».
//!
//! Раз дальше уже идёт другая просьба, первую можно начинать. Ошибки стоят разного: не узнали границу,
//! и просьба дождётся конца фразы, как раньше; узнали зря, и хозяин увидит лишнее. Поэтому любое
//! сомнение (срок, «если», поправка, вопрос, который может быть частью названия) оставляет всё на конец.

use alfred_fuzzy::same_word;

use super::parts::{Start, asks, conditional, joins, points, starts, tells};
use super::put_off::due_now;
use super::waits::{WHEN, Word, at, index, starts_deed};
use crate::normalize::trim_edges;
use crate::spoken::{forbids, imperative_of, is_lead, turns_back};

/// Открыть, показать, найти: с этого мозг может начать, пока хозяин ещё говорит. Список только
/// разрешает. Глагола в нём нет, и просьба ждёт конца фразы, больше ничего.
const SHOWS: &[&str] = &[
    "открой",
    "запусти",
    "включи",
    "покажи",
    "найди",
    "поищи",
    "загугли",
    "перейди",
    "зайди",
    "переключись",
    "прокрути",
    "пролистай",
    "разверни",
    "сверни",
];

/// Фраза, в которой хозяин договорил одну просьбу и уже говорит следующую.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished<'a> {
    /// Законченное: «найди рейсы в Казань».
    pub part: &'a str,
    /// Что он говорит дальше, без связки: «покажи самый дешёвый».
    pub rest: &'a str,
    /// Законченное просит только показать или ответить.
    pub shows: bool,
}

/// Законченное начало фразы, которая ещё звучит.
#[must_use]
pub fn finished(said: &str) -> Option<Finished<'_>> {
    let words = index(said);
    let all = starts(said, &words);
    let (last, before) = all.split_last().filter(|(_, before)| !before.is_empty())?;
    // Одного глагола мало: следующее слово ещё может всё поменять.
    if last.at + 1 >= words.len() {
        return None;
    }
    let end = (0..last.at).rev().find(|&i| !joins(&words, i))?;
    if bare(&words, end) {
        return None;
    }
    let part = trim_edges(&said[..words[end].from + words[end].said.len()]);
    if doubtful(said, words[end].from) || forbids(part) {
        return None;
    }
    let first = before[0].at;
    if first > 0 && ["не", "ни"].contains(&words[first - 1].folded.as_str()) {
        return None;
    }
    let listens = |s: &Start| s.listens(&words);
    // «Найди фильм кто виноват и что делать»: без «там» или «он» вопрос может быть частью названия.
    let named = last.question
        && !before.iter().all(listens)
        && !words[last.at..].iter().any(|w| points(&w.folded));
    if named {
        return None;
    }
    Some(Finished {
        part,
        rest: trim_edges(&said[words[last.at].from..]),
        shows: (0..=end).all(|i| shows(&words, i)),
    })
}

/// Кончается ли часть словом `end`, глаголом, при котором ещё не сказано, что с ним делать: «найди и
/// покажи рейсы», «открой почту найди и прочитай письмо». «Калькулятор открой» сказано целиком.
fn bare(words: &[Word<'_>], end: usize) -> bool {
    let verb = |i: usize| starts_deed(words, i) || asks(words[i].said);
    let own = (0..end).rev().take_while(|&i| !joins(words, i));
    let own = own.filter(|&i| !is_lead(&words[i].folded));
    let (verbs, named): (Vec<_>, Vec<_>) = own.partition(|&i| verb(i));
    verb(end) && (named.is_empty() || !verbs.is_empty())
}

/// Просьба ли показать или ответить, если слово `i` вообще просьба.
fn shows(words: &[Word<'_>], i: usize) -> bool {
    let word = &words[i];
    let plain = word.folded.strip_suffix("те").unwrap_or(&word.folded);
    let plain = imperative_of(plain).unwrap_or(plain);
    !(starts_deed(words, i) || asks(word.said)) || SHOWS.contains(&plain) || tells(word)
}

/// Может ли сказанное раньше места `end` оказаться не тем, что просят сделать сейчас.
fn doubtful(said: &str, end: usize) -> bool {
    let words = index(said);
    let waits = (0..words.len()).any(|i| WHEN.iter().any(|when| at(&words[i..], when)));
    waits || conditional(said) || turns_back(said) || !due_now(said, end)
}

/// Место, где в `said` кончились слова начатой просьбы `part`. `None`: сказано другое.
fn past(words: &[Word<'_>], part: &str) -> Option<usize> {
    let part = index(part);
    let same = |(a, b): (&Word<'_>, &Word<'_>)| {
        let digits = a.said.contains(|c: char| c.is_ascii_digit());
        a.folded == b.folded || !digits && same_word(&a.folded, &b.folded)
    };
    (!part.is_empty() && words.len() >= part.len() && words.iter().zip(&part).all(same))
        .then_some(part.len())
}

/// В силе ли просьба `part`, начатая раньше конца фразы, когда хозяин сказал уже `said` и говорит
/// дальше. Нет, если он передумал, назвал срок или в начале теперь слышно другое.
#[must_use]
pub fn still_meant(said: &str, part: &str) -> bool {
    let words = index(said);
    // «… а потом»: срок это или следующее дело, покажут слова после него.
    let told = (0..words.len()).rev().find(|&i| !joins(&words, i));
    told.is_some_and(|i| stands(&said[..words[i].from + words[i].said.len()], part))
}

/// То же о словах, после которых ничего уже не будет.
fn stands(said: &str, part: &str) -> bool {
    let words = index(said);
    past(&words, part).is_some_and(|n| !doubtful(said, words[n - 1].from))
}

/// Что осталось от договорённой фразы `said` после начатой просьбы `part`; пусто, если ничего. `None`:
/// хозяин просил другого, и решать надо по всей фразе.
#[must_use]
pub fn rest_after<'a>(said: &'a str, part: &str) -> Option<&'a str> {
    if !stands(said, part) {
        return None;
    }
    let words = index(said);
    let begun = past(&words, part)?;
    let Some(next) = (begun..words.len()).find(|&i| !joins(&words, i)) else {
        return Some("");
    };
    // «… в Казань и Уфу»: это всё ещё первая просьба, только длиннее.
    let apart = starts(said, &words).iter().any(|s| s.at == next);
    apart.then(|| trim_edges(&said[words[next].from..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(said: &str) -> Option<(&str, &str)> {
        finished(said).map(|f| (f.part, f.rest))
    }

    #[test]
    fn a_request_is_finished_when_the_next_one_has_begun() {
        for (said, want) in [
            (
                "найди рейсы в Казань и покажи самый",
                ("найди рейсы в Казань", "покажи самый"),
            ),
            (
                "открой последний файл из загрузок, потом скажи сколько",
                ("открой последний файл из загрузок", "скажи сколько"),
            ),
            (
                "Альфред, открой почту и что там нового",
                ("Альфред, открой почту", "что там нового"),
            ),
            (
                "какая погода в Казани и что надеть",
                ("какая погода в Казани", "что надеть"),
            ),
            // Живой слух запятых не ставит.
            (
                "открой телеграм а ещё закрой хром",
                ("открой телеграм", "закрой хром"),
            ),
            (
                "найди отель в берлине и ещё поставь таймер",
                ("найди отель в берлине", "поставь таймер"),
            ),
            // Границ две, законченного больше.
            (
                "открой ютуб, найди рецепт борща и включи первый",
                ("открой ютуб, найди рецепт борща", "включи первый"),
            ),
            (
                "калькулятор открой и заодно поставь таймер",
                ("калькулятор открой", "поставь таймер"),
            ),
            // Срок у второй просьбы первой не мешает.
            (
                "открой ютуб, потом выключи звук через час",
                ("открой ютуб", "выключи звук через час"),
            ),
            (
                "какая погода в казани и выключи компьютер через час",
                ("какая погода в казани", "выключи компьютер через час"),
            ),
        ] {
            assert_eq!(cut(said), Some(want), "{said}");
        }
    }

    #[test]
    fn a_doubt_leaves_it_all_for_the_end() {
        for said in [
            "найди рейсы в Казань",
            "найди рейсы в Казань и",
            "найди рейсы в казань и ещё",
            "найди рейсы в казань и ещё отели",
            // Глагол один: дальше может быть что угодно.
            "найди рейсы в Казань и покажи",
            "найди рейсы в Казань и Уфу",
            "завтра открой почту и найди письмо от Маши",
            "открой почту и включи звук через час",
            "открой почту и через час закрой хром, потом выключи звук",
            "открой почту и скажи, когда придёт письмо",
            "если будет дождь, найди зонт и покажи цены",
            "открой хром, нет, блокнот и напиши привет",
            "не открывай хром и найди блокнот",
            "найди фильм кто виноват и что делать",
            "открой «найди и покажи меня»",
            "найди и покажи рейсы в Казань",
            "открой почту найди и прочитай письмо от Маши",
        ] {
            assert_eq!(cut(said), None, "{said}");
        }
    }

    #[test]
    fn only_showing_may_go_to_the_brain_before_the_end() {
        for (said, want) in [
            ("найди рейсы в Казань и покажи самый дешёвый", true),
            ("скажи, сколько стоит айфон, и открой магазин", true),
            ("закрой хром и открой почту", false),
            ("напиши маме привет и открой почту", false),
            ("удали старый отчёт и открой новый", false),
            // Глаголы подряд, без связки.
            ("открой почту напиши Маше и покажи ответ", false),
        ] {
            assert_eq!(finished(said).map(|f| f.shows), Some(want), "{said}");
        }
    }

    #[test]
    fn what_was_begun_stands_until_the_owner_says_otherwise() {
        let part = "найди рейс в Казань на 15 января";
        for (said, want) in [
            ("найди рейс в Казань на 15 января", Some("")),
            ("найди рейс в Казань на 15 января и", Some("")),
            ("найди рейс в казань на 15 января а ещё", Some("")),
            (
                "найди рейсы в Казань на 15 января и покажи самый дешёвый",
                Some("покажи самый дешёвый"),
            ),
            // Просьба оказалась длиннее.
            ("найди рейс в Казань на 15 января и 16", None),
            ("найди рейс в Казань на 15 января утром", None),
            // Услышано другое.
            ("найди рейс в Рязань на 15 января и покажи цены", None),
            ("найди рейс в Казань на 16 января и покажи цены", None),
            // Передумал или назвал срок.
            (
                "найди рейс в Казань на 15 января и покажи нет не надо",
                None,
            ),
            ("найди рейс в Казань на 15 января, нет, на 20", None),
        ] {
            assert_eq!(rest_after(said, part), want, "{said}");
        }
        assert!(still_meant("открой почту и найди пись", "открой почту"));
        // Срок это или следующее дело, покажет слово после «потом».
        assert!(still_meant(
            "открой почту и найди письмо а потом",
            "открой почту"
        ));
        assert!(!still_meant(
            "открой почту и найди письмо стоп",
            "открой почту"
        ));
        assert!(!still_meant(
            "открой почту и найди письмо, если",
            "открой почту"
        ));
        assert!(!still_meant(
            "открой почту и найди письмо подожди",
            "открой почту"
        ));
        assert!(!still_meant("открой по", "открой почту"));
    }
}
