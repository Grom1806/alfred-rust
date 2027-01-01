//! Что хозяин назвал источником: «собери из | записок, кто сколько платил», «посмотри в | счетах, сколько
//! всего платить», «сравни | сметы». Какие это файлы, знает только диск, а здесь видно, где стоит имя и
//! нужен ли просьбе сам текст: «перенеси из папки отчёты» его не требует.

use std::ops::Range;

use super::meant::{file_said, is_file};
use super::new_document::new_document;
use super::parts::{cuts, holds_deed, links, listens, looks, points, wondered};
use super::row::begs;
use super::waits::{Word, index};
use super::world::talk::OWN_WORDS;

/// Зачем просьбе то, что названо.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Только место: «в папке поездка».
    Place,
    /// Оно стоит в вопросе: «какой из маршрутов короче». Так же звучит и вопрос обо всём на свете.
    Asked,
    /// Туда просят посмотреть: «посмотри в счетах», «сравни сметы».
    Looked,
    /// Из него просят сделать новое: «собери из записок таблицу».
    Made,
}

/// Названный источник.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source<'a> {
    /// Просьба с первого слова имени и до вопроса о нём, до следующего дела или до конца. Пусто, если
    /// имени нет: «из всех записок», «в этой папке».
    pub said: &'a str,
    /// Зачем он нужен.
    pub need: Need,
    /// Перед именем стоит «папка»: «в папке | поездка».
    pub folder: bool,
}

/// Где просьба могла назвать папку хозяина: «из записок в папке | Поездка», «глянь в счетах в | Полке».
/// Есть ли такая, знает только диск.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderSaid<'a> {
    /// Просьба с первого слова имени до конца.
    pub said: &'a str,
    /// Перед именем стоит само слово «папка».
    pub sure: bool,
}

/// Все такие места просьбы `wish` по порядку.
#[must_use]
pub fn folders_said(wish: &str) -> Vec<FolderSaid<'_>> {
    const INTO: &[&str] = &["в", "во", "из", "на"];
    let words = index(wish);
    let is_folder = |w: &Word<'_>| ["папк", "папоч"].iter().any(|s| w.folded.starts_with(s));
    let said = |i: usize| {
        let before = words[..i].iter().rev().find(|w| !says_little(w))?;
        let sure = is_folder(before);
        // «Глянь в файле смета»: это не папка «Файлы».
        let kind = is_folder(&words[i]) || is_file(&words[i].folded);
        let named = sure || INTO.contains(&&*before.folded) && !kind;
        (named && !says_little(&words[i])).then(|| FolderSaid {
            said: &wish[words[i].from..],
            sure,
        })
    };
    (1..words.len()).filter_map(said).collect()
}

/// Просьбы, после которых появляется новый текст.
const MAKES: &[&str] = &[
    "сделай",
    "создай",
    "составь",
    "собери",
    "сведи",
    "напиши",
    "подготовь",
    "заполни",
    "оформи",
    "выпиши",
    "построй",
];
/// Начала слов о таком тексте.
const TEXTS: &[&str] = &[
    "таблиц",
    "списо",
    "списк",
    "сводк",
    "доклад",
    "реферат",
    "конспект",
    "письм",
    "отчет",
    "презентац",
    "слайд",
    "график",
    "диаграмм",
];
/// Начала слов, которые о самом файле ничего не говорят: «из всех записок», «по документам».
const ANY: &[&str] = &["файл", "документ", "запис", "заметк", "заметок", "конспект"];
/// С этими глаголами смотрят в сам файл; «объясни» и «расскажи» бывают и о предмете.
const CHECKS: &[&str] = &[
    "сравни",
    "прочитай",
    "прочти",
    "проверь",
    "посчитай",
    "подсчитай",
    "сосчитай",
];
/// За ними стоит то, из чего делают.
pub(super) const FROM: &[&str] = &["из", "по"];
/// За ними стоит то, куда смотрят: «в счетах», «сравни с прошлым».
const WITHIN: &[&str] = &["из", "с", "со", "в", "во", "по"];
/// Стоят перед именем и ничего о нём не говорят: «из всех отчётов», «наши сметы».
const AHEAD: &[&str] = &[
    "все",
    "всех",
    "всем",
    "всеми",
    "оба",
    "обе",
    "обоих",
    "обеих",
    "обоим",
    "обеим",
    "два",
    "две",
    "двух",
    "двум",
    "трех",
    "трем",
    "наш",
    "наша",
    "нашу",
    "нашей",
    "нашего",
    "нашем",
    "наши",
    "наших",
    "нашим",
    "моей",
    "моем",
    "мне",
    "еще",
];

/// Источники просьбы `wish` по порядку.
#[must_use]
pub fn sources(wish: &str) -> Vec<Source<'_>> {
    let words = index(wish);
    let at = |part: &str| part.as_ptr() as usize - wish.as_ptr() as usize;
    let files: Vec<usize> = file_said(wish).after.into_iter().map(at).collect();
    let mut found = Vec::new();
    for part in clauses(wish, &words) {
        // «Глянь в файле консультации по физике»: файл уже назван, и «физика» это не второй.
        let named = part.clone().find(|&i| files.contains(&words[i].from));
        let made = makes(&words, part.clone());
        // «Наши» звучит как «пиши», а просят здесь только сравнить.
        let little = |i: &usize| listens(&words, *i) || says_little(&words[*i]);
        let first = part.start + part.clone().take_while(little).count();
        let deed = !made && holds_deed(&words, first..part.end);
        for i in part.start + 1..part.end {
            let folder = is_folder(&words[i]);
            if says_little(&words[i])
                || !folder && (links(&words[i]) || named.is_some_and(|n| i + 1 >= n))
            {
                continue;
            }
            let led = (part.start..i).rev().find(|&at| !says_little(&words[at]));
            let need = led.and_then(|led| match words[led].folded.as_str() {
                by if made && FROM.contains(&by) => Some(Need::Made),
                _ if folder => Some(Need::Place),
                _ if made || deed => None,
                by if WITHIN.contains(&by) => Some(looked(&words, part.start..led)),
                _ if listens(&words, led) => Some(looked(&words, part.start..i)),
                _ => None,
            });
            if let Some(need) = need.filter(|_| !wondered(&words, i)) {
                let said = name(wish, &words, i, folder, need);
                found.push(Source { said, need, folder });
            }
        }
    }
    found
}

/// Имя источника, который стоит на месте `i`.
fn name<'a>(wish: &'a str, words: &[Word<'_>], i: usize, folder: bool, need: Need) -> &'a str {
    let ends = |at: &usize| {
        // «Собери из отчётов | таблицу»: таблица это уже то, что из них делают.
        let made = need == Need::Made && *at > i && is_text(words, *at);
        made || wondered(words, *at) || begs(words, *at)
    };
    let any = !folder && ANY.iter().any(|stem| words[i].folded.starts_with(stem));
    let from = i + usize::from(folder || any);
    let mut to = (from..words.len()).find(ends).unwrap_or(words.len());
    // «Какой из маршрутов | короче»: дальше сам вопрос.
    if need == Need::Asked && words[i - 1].folded == "из" {
        to = to.min(i + 1);
    }
    match words.get(from..to) {
        // «Из записок в папке поездка»: сами записки не названы, названо место.
        Some([next, ..]) if any && ["в", "во", "из", "и", "на"].contains(&&*next.folded) => {
            ""
        }
        Some([first, .., last]) => &wish[first.from..last.from + last.said.len()],
        Some([one]) => &wish[one.from..one.from + one.said.len()],
        _ => "",
    }
}

/// Просили ли посмотреть в сам файл или это стоит в вопросе: «посмотри в счетах» и «сколько в стакане».
fn looked(words: &[Word<'_>], before: Range<usize>) -> Need {
    let looks = |i: usize| looks(&words[i].folded) || CHECKS.contains(&&*words[i].folded);
    let last = before.rev().find(|&i| looks(i) || wondered(words, i));
    if last.is_some_and(looks) {
        Need::Looked
    } else {
        Need::Asked
    }
}

/// Части просьбы. Зачин без глагола относится к следующей: «из всех пожеланий | сделай таблицу», а хвост к
/// прошлой: «сравни отчёты за ноябрь | и декабрь».
pub(super) fn clauses(wish: &str, words: &[Word<'_>]) -> Vec<Range<usize>> {
    let acts = |i: usize| begs(words, i) || listens(words, i) || wondered(words, i);
    let mut all: Vec<Range<usize>> = Vec::new();
    let (mut from, mut lead) = (0, None);
    for to in cuts(wish, words).chain([words.len()]) {
        let part = std::mem::replace(&mut from, to)..to;
        let begins = lead.unwrap_or(part.start);
        let starts = |i: usize| FROM.contains(&&*words[i].folded);
        if part.clone().any(acts) {
            lead = None;
            all.push(begins..to);
        } else if let Some(last) = all.last_mut().filter(|_| lead.is_none())
            && !part.clone().take(2).any(starts)
        {
            last.end = to;
        } else {
            lead = Some(begins);
        }
    }
    all.extend(lead.map(|at| at..words.len()));
    all
}

/// Просят ли здесь сделать новый текст: «собери … кто сколько платил», «сделай … таблицу».
fn makes(words: &[Word<'_>], part: Range<usize>) -> bool {
    part.clone().any(|i| MAKES.contains(&&*words[i].folded))
        && part
            .clone()
            .any(|i| is_text(words, i) || wondered(words, i))
}

/// Просят ли в `wish` сделать новый текст: таблицу, список, документ Office.
#[must_use]
pub fn makes_text(wish: &str) -> bool {
    let words = index(wish);
    let mut parts = clauses(wish, &words).into_iter();
    parts.any(|part| makes(&words, part)) || new_document(wish).is_some()
}

/// Просьба ли это сделать новое. «Заполни» просят готовое.
pub(super) fn makes_it(word: &Word<'_>) -> bool {
    MAKES.contains(&&*word.folded) && word.folded != "заполни"
}

/// Новый ли это текст: «таблицу», «список», а «из списка» это то, из чего делают.
pub(super) fn is_text(words: &[Word<'_>], i: usize) -> bool {
    i > 0
        && TEXTS.iter().any(|stem| words[i].folded.starts_with(stem))
        && !FROM.contains(&&*words[i - 1].folded)
}

/// «В папке», «из папки». «В папку» это куда положить, а не где взять.
fn is_folder(word: &Word<'_>) -> bool {
    ["папке", "папки", "папочке", "папочки"].contains(&&*word.folded)
}

fn says_little(word: &Word<'_>) -> bool {
    let folded = word.folded.as_str();
    AHEAD.contains(&folded) || points(folded) || OWN_WORDS.contains(&folded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(wish: &str) -> Vec<String> {
        let shown = |s: Source<'_>| {
            let folder = if s.folder { "папка " } else { "" };
            format!("{:?} {folder}{}", s.need, s.said)
                .trim_end()
                .to_owned()
        };
        sources(wish).into_iter().map(shown).collect()
    }

    #[test]
    fn a_folder_may_be_named_with_the_word_and_without_it() {
        for (wish, found) in [
            (
                "глянь в записках в Полке когда стрижка",
                &["записках в Полке когда стрижка", "Полке когда стрижка"][..],
            ),
            (
                "сделай в этой папке Бравинка новый документ",
                &["папка Бравинка новый документ"],
            ),
            (
                "переложи это из моей Полки в папку Архив",
                &["Полки в папку Архив", "папка Архив"],
            ),
            ("найди работу поближе к дому", &[]),
            ("глянь в файле смета сколько за плитку", &[]),
        ] {
            let shown = |f: FolderSaid<'_>| {
                let sure = if f.sure { "папка " } else { "" };
                format!("{sure}{}", f.said)
            };
            let seen: Vec<String> = folders_said(wish).into_iter().map(shown).collect();
            assert_eq!(seen, found, "{wish}");
        }
    }

    #[test]
    fn a_source_is_known_by_what_he_wants_of_it() {
        for (wish, found) in [
            (
                "собери из записок в папке поездка кто сколько платил и сделай таблицу",
                &["Made", "Place папка поездка"][..],
            ),
            (
                "из всех пожеланий в папке сделай таблицу кому что дарить",
                &["Made пожеланий в папке", "Place папка"],
            ),
            (
                "по всем рецептам из восточной кухни составь один список покупок",
                &["Made рецептам из восточной кухни", "Made восточной кухни"],
            ),
            (
                "потом посмотри в счетах сколько всего платить",
                &["Looked счетах"],
            ),
            (
                "сравни наши отчёты за ноябрь и декабрь где дороже",
                &["Looked отчёты за ноябрь и декабрь"],
            ),
            (
                "какой из маршрутов короче и напиши почему",
                &["Asked маршрутов"],
            ),
            ("сколько грамм муки в стакане", &["Asked стакане"]),
            (
                "собери из наших отчётов за май таблицу кто сколько купил",
                &["Made отчётов за май"],
            ),
            // Файл назван, и «физика» это не второй.
            ("глянь в файле консультации по физике когда зачёт", &[]),
        ] {
            assert_eq!(seen(wish), found, "{wish}");
        }
        for other in [
            "перенеси фото из загрузок на рабочий стол",
            "положи отчёт в папку работа",
            "открой блокнот",
            "сделай потише",
        ] {
            assert!(
                sources(other).iter().all(|s| s.need == Need::Place),
                "{other}"
            );
        }
    }
}
