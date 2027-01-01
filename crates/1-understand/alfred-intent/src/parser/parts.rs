//! Сколько в просьбе частей: «какой файл я скачал последним и о чём он», «прочитай статью и сохрани
//! главное в файл».
//!
//! По этому числу видно, мог ли один шаг её исчерпать. Хватает слов: ошибка стоит лишнего ответа
//! мозга, а не дела, поэтому ни каталога программ, ни разбора здесь нет.

use std::ops::Range;

use alfred_fuzzy::same_word;

use super::is_connector;
use super::row::{QUOTES, begs, gap, orders, stops};
use super::waits::{TELL, Word, index, starts_deed};
use super::world::POINTING;
use crate::command::strip_polite;
use crate::normalize::{fold, trim_edges};
use crate::{numbers_said, spoken};

/// Просьбы, после которых хозяин только слушает: сказанное или прочитанное ничего не меняет.
const TELLS: &[&str] = &[
    "объясни",
    "поясни",
    "расскажи",
    "перескажи",
    "опиши",
    "назови",
    "подскажи",
    "прочитай",
    "прочти",
    "выпиши",
    "узнай",
    "проверь",
    "посмотри",
    "посчитай",
    "подсчитай",
    "сосчитай",
    "сравни",
];
/// Просьбы, для которых своей руки у кода нет: их делает мозг.
const ASKS: &[&str] = &[
    "исправь",
    "замени",
    "поменяй",
    "измени",
    "сократи",
    "отсортируй",
    "упорядочи",
    "составь",
    "придумай",
    "оформи",
    "заполни",
    "дополни",
    "допиши",
    "выдели",
    "выбери",
    "вырежи",
    "добавь",
    "вставь",
    "положи",
    "собери",
    "объедини",
    "сохрани",
    "скачай",
    "пришли",
    "отправь",
    "убери",
];
/// Слова, с которых начинается вопрос.
const WONDERS: &[&str] = &[
    "что",
    "чего",
    "чему",
    "чем",
    "кто",
    "кого",
    "кому",
    "кем",
    "ком",
    "где",
    "куда",
    "откуда",
    "когда",
    "сколько",
    "скольких",
    "скольки",
    "почем",
    "как",
    "почему",
    "зачем",
    "какой",
    "какая",
    "какое",
    "какие",
    "какого",
    "какую",
    "каких",
    "каким",
    "какими",
    "каком",
    "чей",
    "чья",
    "чье",
    "чьи",
];
/// Слова о том, что уже названо, кроме [`POINTING`].
const THERE: &[&str] = &["он", "она", "оно", "они", "там", "тут", "здесь", "внутри"];
/// Предлоги перед вопросом: «и о чём он», «и до какого числа».
const BEFORE: &[&str] = &[
    "о", "об", "про", "на", "в", "во", "за", "с", "со", "из", "от", "до", "к", "ко", "для", "по",
    "у",
];

/// Вопросительное ли слово: «где», «сколько».
pub(super) fn asks_what(word: &str) -> bool {
    WONDERS.contains(&fold(trim_edges(word)).as_str())
}

/// Глагол просьбы, чья бы рука её ни делала: «открой», «скажи», «объясните».
pub(super) fn asks(word: &str) -> bool {
    let folded = fold(word);
    let plain = folded.strip_suffix("те").unwrap_or(&folded);
    spoken::is_request_verb(word)
        || TELL.contains(&&*folded)
        || TELLS.contains(&plain)
        || ASKS.contains(&plain)
}

/// Слово фразы, с которого начинается часть просьбы.
#[derive(Clone, Copy)]
pub(super) struct Start {
    pub(super) at: usize,
    pub(super) question: bool,
}

impl Start {
    /// Хозяин ждёт только ответа: это вопрос или «расскажи».
    pub(super) fn listens(self, words: &[Word<'_>]) -> bool {
        self.question || tells(&words[self.at])
    }
}

/// Начинает ли слово `i` просьбу или вопрос. У вопроса впереди бывает предлог.
fn start(words: &[Word<'_>], i: usize) -> Option<Start> {
    let word = &words[i];
    if starts_deed(words, i) || asks(word.said) {
        return Some(Start {
            at: i,
            question: false,
        });
    }
    let folded = word.folded.as_str();
    let next = words.get(i + 1).map(|w| w.folded.as_str());
    // «Как только скачается» и «после того как» это время, а не вопрос.
    let when =
        folded == "как" && (next == Some("только") || i > 0 && words[i - 1].folded == "того");
    let asked = WONDERS.contains(&folded) && !when || next == Some("ли");
    let after = i > 0 && BEFORE.contains(&words[i - 1].folded.as_str());
    asked.then_some(Start {
        at: i - usize::from(after),
        question: true,
    })
}

/// Связка ли слово `i`: «и», «потом», а после них и «ещё», «заодно», «сразу».
pub(super) fn joins(words: &[Word<'_>], i: usize) -> bool {
    let joined = |i: usize| is_connector(words[i].said);
    let more = ["еще", "заодно", "сразу"].contains(&words[i].folded.as_str());
    joined(i) || i > 0 && more && joined(i - 1)
}

/// Продолжает ли фраза то, о чём хозяин только что просил: «и напиши привет», «а потом закрой хром»,
/// «и сколько там страниц». Без связки годится только дело: вопрос могли задать и не Альфреду.
#[must_use]
pub fn goes_on(text: &str) -> bool {
    let words = index(text);
    let at = (0..words.len()).take_while(|&i| joins(&words, i)).count();
    let linked = at > 0 && words.get(at).is_some_and(orders);
    linked || start_near(&words, at).is_some_and(|s| at > 0 || !s.question)
}

/// Просьба или вопрос с этого слова. Предлог перед вопросом не в счёт: «и на сколько».
fn start_near(words: &[Word<'_>], at: usize) -> Option<Start> {
    let near = |i: usize| (i < words.len()).then(|| start(words, i)).flatten();
    near(at).or_else(|| near(at + 1).filter(|s| s.at == at))
}

/// Отделена ли часть от сказанного раньше. «Скажи, сколько …»: после запятой вопрос продолжает ту же
/// просьбу.
fn apart(task: &str, words: &[Word<'_>], part: &Start) -> bool {
    let Some(at) = part.at.checked_sub(1) else {
        return false;
    };
    let before = &words[at];
    if ["не", "ни", "или"].contains(&before.folded.as_str()) {
        return false;
    }
    let gap = gap(task, words, part.at);
    joins(words, at)
        || if part.question {
            gap.contains(['.', ';', '!', '?'])
        } else {
            stops(gap)
        }
}

/// Из скольких частей состоит просьба хозяина; не меньше одной.
#[must_use]
pub fn parts(task: &str) -> usize {
    let found = starts(task, &index(task)).len();
    found.max(if conditional(task) { 2 } else { 1 })
}

/// Начала просьбы, за которыми хозяин мог попросить и о другом: до каждой связки, до каждого знака и до
/// каждого глагола просьбы. В живой речи знаков нет, а связку говорят не всегда: «как тут зовут кошку
/// запиши имя в блокнот».
#[must_use]
pub fn beginnings(task: &str) -> Vec<&str> {
    let words = index(task);
    let end = |i: usize| words[i - 1].from + words[i - 1].said.len();
    cuts(task, &words).map(|i| &task[..end(i)]).collect()
}

/// Перед какими словами просьба может делиться на части.
pub(super) fn cuts(task: &str, words: &[Word<'_>]) -> impl Iterator<Item = usize> {
    let asked = |i: usize| start(words, i).is_some_and(|part| !part.question);
    let begins = move |i: usize| !joins(words, i - 1) && (joins(words, i) || asked(i));
    (1..words.len()).filter(move |&i| begins(i) || stops(gap(task, words, i)))
}

/// Части просьбы, в которых хозяин только спрашивает: из «убавь яркость и подскажи, до которого часа
/// касса» это вопрос о кассе. Границы те же, что у [`beginnings`]. Часть без дела и без вопроса
/// продолжает прошлую: «сколько там, а то я забуду».
#[must_use]
pub fn questions(task: &str) -> Vec<&str> {
    let words = index(task);
    let asks = |i: usize| listens(&words, i) || wondered(&words, i);
    let mut found: Vec<Range<usize>> = Vec::new();
    let (mut from, mut open) = (0, false);
    for to in cuts(task, &words).chain([words.len()]) {
        let part = from..to;
        let asks = !holds_deed(&words, part.clone()) && (open || part.clone().any(asks));
        match found.last_mut().filter(|_| open) {
            Some(last) if asks => last.end = to,
            None if asks => found.push(part),
            _ => {}
        }
        (from, open) = (to, asks);
    }
    let text = |part: Range<usize>| {
        let last = &words[part.end - 1];
        &task[words[part.start].from..last.from + last.said.len()]
    };
    found.into_iter().map(text).collect()
}

/// Просят ли слова `part` что-то сделать. Дело узнаётся и незнакомое, если с него они начинаются:
/// «перекинь меня туда, где про корабль».
pub(super) fn holds_deed(words: &[Word<'_>], part: Range<usize>) -> bool {
    let empty = |i: usize| is_connector(words[i].said) || strip_polite(words[i].said).is_empty();
    // «В объявлении» после предлога, «дрожжи какие» и «вязаный шарф» просьбой быть не могут, хоть и
    // звучат похоже.
    let named = |i: usize| {
        let folded = words[i].folded.as_str();
        wondered(words, i)
            || wondered(words, i + 1)
            || points(folded)
            || ["ый", "ий"].iter().any(|end| folded.ends_with(end))
    };
    let mut known = part.clone().filter(|&i| !listens(words, i));
    let first = part.clone().find(|&i| !listens(words, i) && !empty(i));
    known.any(|i| begs(words, i)) || first.is_some_and(|i| !named(i) && orders(&words[i]))
}

/// Вопрос ли начинается со слова `i`.
pub(super) fn wondered(words: &[Word<'_>], i: usize) -> bool {
    i < words.len() && start(words, i).is_some_and(|part| part.question)
}

/// Глагол ли это, после которого хозяин ждёт ответа. «Назови его маятник» даёт имя, а не спрашивает.
pub(super) fn listens(words: &[Word<'_>], i: usize) -> bool {
    let said = words[i].folded.as_str();
    tells(&words[i]) && said != "назови" || looks(said) || recalls(words, i)
}

/// Ждёт ли хозяин одного ответа: каждое предложение начинается вопросом или «расскажи», и дела дальше
/// не видно. Всех глаголов здесь не знают, поэтому сомнение значит, что ждёт он дела: «засеки, сколько
/// тесту подниматься», «я всё, залил. Сколько ему тушиться, столько и засеки».
#[must_use]
pub fn only_listens(task: &str) -> bool {
    let words = index(task);
    let parts = starts(task, &words);
    let begins = |i: usize| i == 0 || gap(task, &words, i).contains(['.', ';', '!', '?']);
    let links = |w: &&Word<'_>| is_connector(w.said) || strip_polite(w.said).is_empty();
    let asked = |i: usize| {
        let first = i + words[i..].iter().take_while(links).count();
        parts.iter().any(|part| part.at == first)
    };
    !parts.is_empty()
        && parts.iter().all(|part| part.listens(&words))
        && (0..words.len()).filter(|&i| begins(i)).all(asked)
}

/// Одна ли это просьба и только ли о самом факте, слова которого `about`: «скажи, какая завтра погода
/// в Казани». «Что надеть завтра» и «брать ли зонт» ждут вывода, «в Берлине и в Уфе» двух ответов, и
/// одного факта им мало.
#[must_use]
pub fn asks_only(task: &str, about: &str) -> bool {
    let (words, about) = (index(task), index(about));
    let named = |w: &Word<'_>| about.iter().any(|a| same_word(&w.folded, &a.folded));
    // Слова самого вопроса, числа, «пожалуйста» и короткие «мне», «там», «в».
    let asking = |w: &Word<'_>| {
        let folded = w.folded.as_str();
        tells(w)
            || WONDERS.contains(&folded)
            || !numbers_said(w.said).is_empty()
            || strip_polite(w.said).is_empty()
            || folded.chars().count() < 4 && !["ли", "и", "или"].contains(&folded)
    };
    parts(task) == 1 && words.iter().any(named) && words.iter().all(|w| named(w) || asking(w))
}

/// Где в просьбе начинается каждая её часть.
pub(super) fn starts(task: &str, words: &[Word<'_>]) -> Vec<Start> {
    let (mut found, mut quotes, mut read) = (Vec::new(), 0, 0);
    for i in 0..words.len() {
        // Внутри кавычек слова хозяина дословно.
        quotes += task[read..words[i].from].matches(QUOTES).count();
        read = words[i].from;
        if quotes % 2 == 1 {
            continue;
        }
        let part = start(words, i).filter(|p| found.is_empty() || apart(task, words, p));
        found.extend(part);
    }
    found
}

/// Где кончается названный файл и начинается вопрос о нём самом: «файл смета и что в нём», «файл смета
/// и кратко перескажи». Без слова, которое на него показывает, это ещё имя: «кто виноват и что делать».
pub(super) fn asked_of_it(said: &str) -> Option<(&str, &str)> {
    let words = index(said);
    let at = (1..words.len()).find_map(|i| {
        let tells = tells(&words[i]);
        let part = start(&words, i).filter(|p| p.question || tells)?;
        // «И кратко перескажи»: между связкой и глаголом бывает слово о том, как.
        let how = usize::from(tells && i > 1 && !is_connector(words[i - 1].said));
        let at = part.at.checked_sub(how).filter(|at| *at > 0)?;
        let parted = is_connector(words[at - 1].said) || stops(gap(said, &words, at));
        let it = words[i..].iter().any(|w| points(&w.folded)) || tells && i + 1 == words.len();
        let quoted = said[..words[i].from].matches(QUOTES).count() % 2 == 1;
        (parted && it && !quoted).then_some(at)
    })?;
    let links = words[..at].iter().rev();
    let link = links.take_while(|w| is_connector(w.said)).last();
    let end = link.unwrap_or(&words[at]).from;
    Some((
        trim_edges(&said[..end]),
        trim_edges(&said[words[at].from..]),
    ))
}

/// После этого глагола хозяин ждёт только ответа.
pub(super) fn tells(word: &Word<'_>) -> bool {
    let plain = word.folded.strip_suffix("те").unwrap_or(&word.folded);
    ["скажи", "сообщи"].contains(&plain) || TELLS.contains(&plain)
}

/// Ждёт ли «напомни» ответа сейчас: «напомни, какой там цвет». «Напомни в шесть, что …» это дело.
fn recalls(words: &[Word<'_>], i: usize) -> bool {
    let me = |w: &&Word<'_>| w.folded == "мне" || strip_polite(w.said).is_empty();
    let next = i + 1 + words[i + 1..].iter().take_while(me).count();
    words[i].folded == "напомни" && start_near(words, next).is_some_and(|part| part.question)
}

/// Зовёт ли слово посмотреть или послушать: само по себе это ничего не меняет.
pub(super) fn looks(folded: &str) -> bool {
    const LOOKS: &[&str] = &[
        "глянь",
        "смотри",
        "посмотри",
        "взгляни",
        "загляни",
        "слушай",
        "послушай",
    ];
    LOOKS.contains(&folded)
}

/// Показывает ли слово на уже названное.
pub(super) fn points(folded: &str) -> bool {
    POINTING.contains(&folded) || THERE.contains(&folded)
}

/// Говорит ли просьба «его», «это» вместо имени: «убери его», «поменяй их местами».
#[must_use]
pub fn says_it(task: &str) -> bool {
    let mut words = task.split_whitespace();
    words.any(|w| POINTING.contains(&fold(w).as_str()))
}

/// Спрашивают ли эти слова о том, что уже названо: «о чём он», «скажи его дату», «кратко перескажи».
/// «Отправь его маме» просит сделать, а не рассказать.
pub(super) fn about_it(task: &str, words: &[Word<'_>]) -> bool {
    let parts = starts(task, words);
    let Some(first) = parts.first() else {
        return false;
    };
    parts.iter().all(|p| p.listens(words))
        && (words[first.at..].iter().any(|w| points(&w.folded)) || words.last().is_some_and(tells))
}

/// Предлог или связка: само слово ничего не называет.
pub(super) fn links(word: &Word<'_>) -> bool {
    is_connector(word.said) || BEFORE.contains(&word.folded.as_str())
}

/// Есть ли среди слов вопросительное.
pub(super) fn wonders(words: &[Word<'_>]) -> bool {
    words.iter().any(|w| WONDERS.contains(&w.folded.as_str()))
}

/// Решает ли ответ одной части, делать ли другую: «если будет дождь, напомни взять зонт».
#[must_use]
pub fn conditional(task: &str) -> bool {
    index(task).iter().any(|w| w.folded == "если")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_begins_before_every_link_and_every_mark() {
        for (task, begins) in [
            (
                "глянь, что тут, и калькулятор мне ещё открой",
                vec![
                    "глянь",
                    "глянь, что тут",
                    "глянь, что тут, и калькулятор мне ещё",
                ],
            ),
            ("о чём статья? И потом ещё закрой её", vec!["о чём статья"]),
            (
                "как зовут эту кошку запиши имя в блокнот",
                vec!["как зовут эту кошку"],
            ),
            ("закрой блокнот", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(beginnings(task), begins, "{task}");
        }
    }

    #[test]
    fn only_the_asking_parts_of_a_request_are_questions() {
        for (task, asked) in [
            (
                "убавь яркость и подскажи до которого часа работает касса",
                vec!["и подскажи до которого часа работает касса"],
            ),
            (
                "сколько воды туда лить, а то я забуду, и открой калькулятор",
                vec!["сколько воды туда лить, а то я забуду"],
            ),
            (
                "глянь в этом расписании когда последний автобус",
                vec!["глянь в этом расписании когда последний автобус"],
            ),
            (
                "в этом объявлении в каком кабинете отборочный запиши номер",
                vec!["в этом объявлении в каком кабинете отборочный"],
            ),
            ("дрожжи какие нужны", vec!["дрожжи какие нужны"]),
            (
                "листай ниже и напомни мне до какого числа сдавать",
                vec!["и напомни мне до какого числа сдавать"],
            ),
            // Дело с названным, имя для таймера и незнакомый глагол вначале вопросами не бывают.
            ("закрой вкладку где рецепт теста", vec![]),
            ("поставь таймер на час и назови его тесто", vec![]),
            ("перекинь меня на вкладку где про корабль", vec![]),
            ("напомни в шесть что сдавать", vec![]),
            ("напомни завтра что сдавать", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(questions(task), asked, "{task}");
        }
    }

    #[test]
    fn a_request_is_counted_by_what_it_asks_for() {
        for one in [
            "открой блокнот",
            "Альфред, открой ютуб",
            "скажи, сколько времени",
            "напиши в блокнот: молоко, хлеб и сахар",
            "напомни мне завтра в семь и в восемь",
            "напечатай «сохрани и закрой»",
            "что у меня по расписанию",
            "не забудь напомнить про цветы",
        ] {
            assert_eq!(parts(one), 1, "{one}");
        }
        for two in [
            "какой файл я скачал последним и о чём он",
            "что я скачал сегодня и какой из них самый большой",
            "найди файл договор и пришли мне его название и дату",
            "открой последний pdf и объясните первую страницу",
            "какие у меня напоминания и отмени те, что на сегодня",
            "открой файл отчёт и скажи, сколько в нём страниц",
            "найди цену. Сколько это в рублях",
            "напомни взять зонт, если будет дождь",
            "какая у меня видеокарта и хватит ли её для новой игры",
        ] {
            assert_eq!(parts(two), 2, "{two}");
        }
    }

    #[test]
    fn a_question_alone_waits_only_for_an_answer() {
        for asks in [
            "сколько стоит детский билет",
            "расскажи, что тут написано, и кто автор",
            "Во сколько они открываются? И по каким дням?",
        ] {
            assert!(only_listens(asks), "{asks}");
        }
        for does in [
            "почём у них детский билет? И закрой потом эту страницу",
            "какой тут вход, и открой калькулятор",
            "разгреби мне загрузки",
            "засеки, сколько у меня в рецепте на это отведено",
            "Откуда к ним заходить? А потом вернись туда, где у меня пирог.",
            "В черновиках помечено, какая речь не пойдёт. Выкинь её.",
        ] {
            assert!(!only_listens(does), "{does}");
        }
    }
}
