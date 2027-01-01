//! Просят ли сделать новый документ Office и в какой программе: «собери из записок в экселе таблицу»,
//! «сделай презентацию про сон». По этим словам мозг макета берётся за него, пока первый мозг думает.

use std::ops::Range;

use alfred_domain::AppId;

use super::parts::points;
use super::sources::{FROM, clauses, is_text, makes_it};
use super::waits::{Word, index};
use super::world::draw::spoken_app;

/// Новый документ, который просят сделать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDocument {
    /// `excel`, `word` или `powerpoint`.
    pub app: AppId,
    /// Программа названа. Иначе она видна только по слову «таблица», а таблицу делают и в тексте.
    pub named: bool,
    /// Прямо сказано «новый»: открытая бумага не в счёт.
    pub new: bool,
    /// Показывают на открытое: «сделай тут доклад», «сделай из этого таблицу».
    pub here: bool,
}

/// Начала слов о бумаге, которая уже может быть: «сделай в таблице итог», «сделай на листе график».
const PAPERS: &[&str] = &[
    "таблиц",
    "документ",
    "презентац",
    "книг",
    "лист",
    "слайд",
    "доклад",
    "отчет",
];

/// Новый документ Office, который просят сделать в `wish`. «Сделай в таблице итог» это правка готового.
#[must_use]
pub fn new_document(wish: &str) -> Option<NewDocument> {
    let words = index(wish);
    clauses(wish, &words)
        .into_iter()
        .find_map(|part| asked_in(&words, part))
}

fn asked_in(words: &[Word<'_>], part: Range<usize>) -> Option<NewDocument> {
    let before = |i: usize| i.checked_sub(1).map_or("", |i| &*words[i].folded);
    let paper = |i: usize| PAPERS.iter().any(|s| words[i].folded.starts_with(s));
    let is_new = |i: usize| {
        let named = paper(i) || words[i].folded.starts_with("файл");
        named && ["новый", "новую", "новом", "новой"].contains(&before(i))
    };
    // «Сделай в таблице» это готовая, а «собери в таблицу» новая.
    let ready = |i: usize| {
        paper(i)
            && (["на", "к"].contains(&before(i))
                || ["в", "во"].contains(&before(i)) && words[i].folded.ends_with(['е', 'и']))
    };
    if !part.clone().any(|i| makes_it(&words[i])) || part.clone().any(ready) {
        return None;
    }
    let new = part.clone().any(is_new);
    let here = part.clone().any(|i| points(&words[i].folded));
    // «Из экселя сделай презентацию»: эксель здесь то, из чего делают.
    let named = part.clone().find_map(|i| {
        let app = spoken_app(words[i].said).filter(|_| !FROM.contains(&before(i)))?;
        ["excel", "word", "powerpoint"]
            .contains(&app.as_str())
            .then_some(app)
    });
    if let Some(app) = named {
        return Some(NewDocument {
            app,
            named: true,
            new,
            here,
        });
    }
    let kind = |i: usize| {
        let of = |stems: &[&str]| stems.iter().any(|s| words[i].folded.starts_with(s));
        match () {
            // «Окошко с таблицей» просят не в Office.
            () if !is_text(words, i) || ["с", "со"].contains(&before(i)) => None,
            () if of(&["таблиц", "сводк"]) => AppId::new("excel"),
            () if of(&["доклад", "реферат"]) => AppId::new("word"),
            () if of(&["слайд"]) => AppId::new("powerpoint"),
            () => None,
        }
    };
    let app = part.clone().find_map(kind)?;
    Some(NewDocument {
        app,
        named: false,
        new,
        here,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(wish: &str) -> String {
        new_document(wish).map_or_else(String::new, |doc| {
            let named = if doc.named { "" } else { "?" };
            let new = if doc.new { " новый" } else { "" };
            let here = if doc.here { " тут" } else { "" };
            format!("{}{named}{new}{here}", doc.app.as_str())
        })
    }

    #[test]
    fn a_new_document_is_told_from_an_open_one() {
        for (wish, want) in [
            (
                "собери из записок в папке сад кто сколько собрал сделай в экселе таблицу с итогом",
                "excel",
            ),
            ("сделай презентацию про сон на пять слайдов", "powerpoint"),
            ("напиши в ворде заявление на отпуск", "word"),
            ("из экселя сделай презентацию", "powerpoint"),
            (
                "создай новую таблицу в экселе по файлу смета",
                "excel новый",
            ),
            ("сделай из слов в файле улов таблицу в экселе", "excel"),
            ("сделай таблицу по записям о рыбалке", "excel?"),
            ("подготовь доклад по файлу ледники", "word?"),
            ("сделай мне тут доклад по файлу ледники", "word? тут"),
            ("сделай по этой странице таблицу в экселе", "excel тут"),
            ("собери из отчётов цены в таблицу", "excel?"),
            // Готовое, другое дело и другая бумага.
            ("сделай в таблице итог по продажам", ""),
            ("сделай в презентации слайд про цены", ""),
            ("добавь в эксель столбец сумма", ""),
            ("открой эксель", ""),
            ("создай в папке отчёты файл декабрь", ""),
            ("сделай окошко с таблицей умножения", ""),
            ("сделай звук тише", ""),
        ] {
            assert_eq!(asked(wish), want, "{wish}");
        }
    }
}
