//! Дела по расписанию: «каждый день в 8 открывай телеграм», «что у меня по расписанию», «больше
//! не открывай телеграм по утрам».

use super::words::{TELL_FILLER, WHEN, Word, any, index, is_tell, joined};
use crate::parser::Parser;
use crate::parser::day::{Named, dated, without_repeat};
use crate::spoken;
use alfred_domain::{RemindDay, Target, WaitOp, WaitPick, WaitPlan, WaitThen, WaitUntil};

impl Parser {
    /// Дело на названный день или с повтором. `Some(None)`: повтор просят, но часа нет или дело
    /// коду незнакомо: решает мозг, а сейчас не делается ничего.
    #[allow(clippy::option_option)]
    pub(super) fn on_a_day(&mut self, text: &str, words: &[Word<'_>]) -> Option<Option<WaitPlan>> {
        // Напоминания, будильники и таймеры разбираются сами.
        let own = |w: &Word<'_>| {
            ["будильник", "напомин", "таймер"]
                .iter()
                .any(|s| w.folded.starts_with(s))
        };
        if words.iter().any(own) || words.iter().any(|w| WHEN.iter().any(|p| w.folded == p[0])) {
            return None;
        }
        let (on, body) = match dated(text) {
            Named::Absent => return None,
            Named::Unclear => (None, without_repeat(text)?),
            Named::Found(on) => (Some((on.minute, on.day)), on.text),
        };
        let deed = deed_of(&body)?;
        let Some((minute, day)) = on else {
            return Some(None);
        };
        let repeats = matches!(day, RemindDay::Every(_));
        // «Найди матч в пятницу в 21:00»: время в конце поиска это слова запроса, а не срок.
        let ends = words.last().map(|w| w.said) != body.split_whitespace().last();
        if ends && !repeats && self.last_is_search(&deed) {
            return None;
        }
        let until = WaitUntil::Day { minute, day };
        let then = match self.deed(&until, &deed) {
            // Одно «да» на все вечера вперёд не даётся: в свой срок Альфред напомнит и не выключит.
            Some(WaitThen::Power { .. }) if repeats => WaitThen::Ask(Target::new(&deed)),
            Some(then) => then,
            None => return repeats.then_some(None),
        };
        Some(Some(WaitPlan {
            until,
            say: None,
            then: Some(then),
        }))
    }
}

/// Дело без слов о сроке, с глаголом в обычном виде: «открывай мне телеграм» это «открой
/// телеграм». `None`: начинается не с дела («напоминай», «экзамен»).
fn deed_of(body: &str) -> Option<String> {
    let words = index(body);
    let lead = |w: &Word<'_>| spoken::is_lead(&w.folded) || any(w, &["мне", "нам"]);
    let start = words.iter().position(|w| !lead(w))?;
    let first = &words[start];
    let verb = spoken::imperative_of(&first.folded)?;
    if is_tell(first) || any(first, &["отмени", "останови"]) {
        return None;
    }
    let mut out = verb.to_owned();
    for (i, w) in words.iter().enumerate().skip(start + 1) {
        if i == start + 1 && any(w, TELL_FILLER) {
            continue;
        }
        // Без запятой «открывай хром, закрывай блокнот» стало бы одним странным названием.
        let last = &words[i - 1];
        let comma = body[last.from + last.said.len()..w.from].contains(',');
        if comma {
            out.push(',');
        }
        out.push(' ');
        // «… и закрывай хром».
        let next = (comma || any(last, &["и"]))
            .then(|| spoken::imperative_of(&w.folded))
            .flatten();
        out.push_str(next.unwrap_or(w.said));
    }
    Some(out)
}

/// Вопрос о расписании или просьба снять из него.
pub(super) fn asked(text: &str, words: &[Word<'_>]) -> Option<WaitOp> {
    const NOUN: &[&str] = &["расписании", "расписанию", "расписания"];
    const PLANNED: &[&str] = &[
        "запланировано",
        "запланированы",
        "запланированные",
        "запланированное",
    ];
    // «Что у меня сегодня», «какие планы на завтра»: в расписании стоят и дела, и напоминания.
    const DAYS: &[&str] = &["сегодня", "завтра", "послезавтра", "неделю", "неделе"];
    const PLANS: &[&str] = &["план", "планы", "дела"];
    const AT: &[&str] = &["на", "эту", "этой"];
    const ASK: &[&str] = &["что", "какие", "какой", "покажи", "перечисли", "скажи"];
    const STOP: &[&str] = &["отмени", "отмените", "отменить", "убери", "сними", "удали"];
    const ALL: &[&str] = &["все", "всё"];
    const AROUND: &[&str] = &[
        "у",
        "меня",
        "тебя",
        "мне",
        "мои",
        "мое",
        "там",
        "есть",
        "стоит",
        "сейчас",
        "в",
        "по",
        "из",
        "с",
        "дело",
        "дела",
        "ты",
        "делаешь",
        "сделать",
        "пожалуйста",
        "про",
    ];
    let words = &words[words
        .iter()
        .take_while(|w| spoken::is_lead(&w.folded))
        .count()..];
    let first = words.first()?;
    let has = |list: &[&str]| words.iter().any(|w| any(w, list));
    let planned = |about: &[&Word<'_>], all: bool| {
        WaitOp::Cancel(WaitPick::Planned {
            about: Target::new(&joined(about)),
            all,
        })
    };
    if any(first, STOP) {
        // «Удали расписание» может быть файлом, «убери телеграм из расписания» и «отмени
        // расписание» им не бывают.
        let whole = words
            .iter()
            .skip(1)
            .all(|w| any(w, ALL) || any(w, &["расписание"]));
        let cancels = any(first, &["отмени", "отмените", "отменить"]);
        let deed = cancels && words.get(1).is_some_and(|w| any(w, &["дело", "дела"]));
        if deed || has(NOUN) || has(PLANNED) || (cancels && whole && has(&["расписание"]))
        {
            let about: Vec<&Word<'_>> = words[1..]
                .iter()
                .enumerate()
                .filter(|(i, w)| {
                    // «В 8» называет время, «в расписании» нет.
                    let hour = any(w, &["в"])
                        && words.get(i + 2).is_some_and(|n| {
                            crate::parser::number_token(n.said).is_some() || n.said.contains(':')
                        });
                    hour || ![NOUN, PLANNED, ALL, AROUND, &["расписание"]]
                        .iter()
                        .any(|l| any(w, l))
                })
                .map(|(_, w)| w)
                .collect();
            return Some(planned(&about, has(ALL)));
        }
        return None;
    }
    let that_day = has(DAYS) && (has(PLANS) || has(&["меня"]));
    if any(first, ASK) && (has(NOUN) || has(PLANNED) || that_day) {
        let known = |w: &Word<'_>| {
            [NOUN, PLANNED, ASK, AROUND, DAYS, PLANS, AT]
                .iter()
                .any(|l| any(w, l))
        };
        return words.iter().all(known).then_some(WaitOp::Agenda);
    }
    no_more(text, words, planned)
}

/// «Больше не открывай телеграм каждый день», «хватит запускать хром по утрам».
fn no_more(
    text: &str,
    words: &[Word<'_>],
    planned: impl Fn(&[&Word<'_>], bool) -> WaitOp,
) -> Option<WaitOp> {
    const NEVER: &[&str] = &[
        "больше",
        "не",
        "хватит",
        "перестань",
        "прекрати",
        "надо",
        "нужно",
    ];
    const OPENS: &[&str] = &["открывай", "запускай", "включай", "заходи"];
    const STEMS: &[&str] = &[
        "открыва",
        "запуска",
        "закрыва",
        "включа",
        "выключа",
        "сворачива",
        "разворачива",
        "искать",
        "ищи",
        "заход",
    ];
    let verb = words.iter().position(|w| !any(w, NEVER))?;
    let repeat = without_repeat(text);
    let always = words[0].folded == "больше" && any(&words[verb], OPENS);
    if verb == 0
        || !STEMS.iter().any(|s| words[verb].folded.starts_with(s))
        || !(always || repeat.is_some())
    {
        return None;
    }
    let left = repeat.unwrap_or_else(|| text.to_owned());
    let left = index(&left);
    let after = left.iter().position(|w| w.folded == words[verb].folded)? + 1;
    let about: Vec<&Word<'_>> = left[after..]
        .iter()
        .filter(|w| !any(w, &["мне", "пожалуйста", "сам", "больше"]))
        .collect();
    (!about.is_empty()).then(|| planned(&about, false))
}
