//! Операции Office и их проверка. Неизвестная операция или поле отвергаются разбором, пределы,
//! ссылки и формулы проверяет [`parse_reply`].

use std::collections::HashSet;

use serde::Deserialize;

/// Больше операций в одном задании не принимается.
pub const MAX_OPS: usize = 1500;
/// Самый большой ответ мозга, байт.
pub const MAX_REPLY_BYTES: usize = 512 * 1024;
const MAX_TEXT_CHARS: usize = 4000;
const MAX_TOTAL_TEXT_CHARS: usize = 80_000;
const MAX_NAME_CHARS: usize = 80;
/// Ячеек во всех таблицах и диапазонах задания.
const MAX_CELLS: usize = 6000;
const MAX_POINTS: usize = 50;
const MAX_SERIES: usize = 8;
const MAX_SLIDES: usize = 60;

/// Программа Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// `PowerPoint`.
    PowerPoint,
    /// Word.
    Word,
    /// Excel.
    Excel,
}

impl App {
    /// По имени программы из плана или разбора фразы.
    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_lowercase().as_str() {
            "powerpoint" | "powerpnt" | "microsoft powerpoint" => Some(Self::PowerPoint),
            "word" | "winword" | "microsoft word" => Some(Self::Word),
            "excel" | "microsoft excel" => Some(Self::Excel),
            _ => None,
        }
    }

    /// Название для хозяина.
    pub const fn title(self) -> &'static str {
        match self {
            Self::PowerPoint => "PowerPoint",
            Self::Word => "Word",
            Self::Excel => "Excel",
        }
    }

    /// `ProgID` COM.
    pub const fn prog_id(self) -> &'static str {
        match self {
            Self::PowerPoint => "PowerPoint.Application",
            Self::Word => "Word.Application",
            Self::Excel => "Excel.Application",
        }
    }

    /// Как программа зовёт свои открытые документы и тот, что впереди.
    pub(crate) const fn documents(self) -> (&'static str, &'static str) {
        match self {
            Self::PowerPoint => ("Presentations", "ActivePresentation"),
            Self::Word => ("Documents", "ActiveDocument"),
            Self::Excel => ("Workbooks", "ActiveWorkbook"),
        }
    }

    /// Файл этой программы, судя по виду.
    pub fn owns(self, file: &str) -> bool {
        const KINDS: [(&str, App); 13] = [
            ("xlsx", App::Excel),
            ("xlsm", App::Excel),
            ("xlsb", App::Excel),
            ("xls", App::Excel),
            ("csv", App::Excel),
            ("docx", App::Word),
            ("docm", App::Word),
            ("doc", App::Word),
            ("rtf", App::Word),
            ("odt", App::Word),
            ("pptx", App::PowerPoint),
            ("pptm", App::PowerPoint),
            ("ppt", App::PowerPoint),
        ];
        let kind = file.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
        kind.is_some_and(|kind| KINDS.contains(&(kind.as_str(), self)))
    }

    /// Расширение для `--office-test`.
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext {
            "pptx" => Some(Self::PowerPoint),
            "docx" => Some(Self::Word),
            "xlsx" => Some(Self::Excel),
            _ => None,
        }
    }

    /// Годится ли просьба для родного драйвера: в `PowerPoint` можно нарисовать что угодно
    /// фигурами, а «нарисуй кота в ворде» остаётся картинкой. В `Excel` просят считать и
    /// записывать какими угодно словами («столбец цена на количество»), поэтому картинка там
    /// только по прямому слову или одному названию предмета.
    pub fn suits(self, topic: &str) -> bool {
        const NOUNS: [&str; 33] = [
            "документ",
            "сортир",
            "итог",
            "sort",
            "total",
            "отчет",
            "таблиц",
            "диаграмм",
            "график",
            "письм",
            "резюме",
            "инфографик",
            "план",
            "спис",
            "смет",
            "бюджет",
            "доклад",
            "реферат",
            "стать",
            "document",
            "report",
            "table",
            "chart",
            "spreadsheet",
            "letter",
            "budget",
            "list",
            "заявлен",
            "договор",
            "справк",
            "приказ",
            "инструкц",
            "contract",
        ];
        const PICTURES: [&str; 14] = [
            "картин",
            "рисун",
            "нарисуй",
            "логотип",
            "иллюстрац",
            "picture",
            "image",
            "drawing",
            "logo",
            "фото",
            "photo",
            "иконк",
            "icon",
            "стикер",
        ];
        let topic = topic.to_lowercase();
        // «Сохрани как пдф» — тоже дело программы с открытым документом.
        if topic.contains("пдф") || topic.contains("pdf") {
            return true;
        }
        let words = words(&topic);
        // Слово ищется с начала: «design» не «sign». «Планета» не план.
        let has = |list: &[&str]| {
            words
                .iter()
                .any(|w| begins(w, list) && !w.starts_with("планет"))
        };
        match self {
            Self::PowerPoint => true,
            // Подробное задание без слова о картинке это текст: «объяснительная директору о …».
            Self::Word => {
                has(&NOUNS)
                    || wants_change(&topic)
                    || (!has(&PICTURES)
                        && (about_text(&words) || topic.split_whitespace().nth(7).is_some()))
            }
            Self::Excel => {
                has(&NOUNS) || (!has(&PICTURES) && topic.split_whitespace().nth(1).is_some())
            }
        }
    }
}

/// Слова просьбы с маленькой буквы и без «ё».
fn words(topic: &str) -> Vec<String> {
    topic
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .collect()
}

fn begins(word: &str, list: &[&str]) -> bool {
    list.iter().any(|s| word.starts_with(s))
}

/// Правка готового текста или вопрос о нём: «шапку вправо», «перепиши вежливее», «подпиши снизу
/// Иван». Слова, которые бывают и в рисунке («кот с текстом привет», «солнце внизу»), считаются
/// только рядом с глаголом правки или когда просьба с них начинается.
fn about_text(words: &[String]) -> bool {
    // Само слово говорит о тексте.
    const EDIT: [&str; 46] = [
        "перепиш",
        "переформул",
        "перевед",
        "замен",
        "измен",
        "исправ",
        "поправ",
        "удал",
        "убер",
        "убра",
        "перенес",
        "допиш",
        "дополн",
        "продолж",
        "подпиш",
        "абзац",
        "строк",
        "строч",
        "предложен",
        "шрифт",
        "жирным",
        "курсив",
        "подчеркн",
        "прижм",
        "прижат",
        "выровн",
        "выравн",
        "отступ",
        "интервал",
        "короче",
        "длиннее",
        "подробнее",
        "вежлив",
        "официальн",
        "ошибк",
        "rewrite",
        "rephrase",
        "translate",
        "replace",
        "correct",
        "delete",
        "remove",
        "align",
        "paragraph",
        "polite",
        "mistake",
    ];
    const THING: [&str; 9] = [
        "текст",
        "слов",
        "заголов",
        "подзагол",
        "подпис",
        "text",
        "word",
        "heading",
        "font",
    ];
    // Шапка бывает и на голове: первым словом она ещё ничего не значит.
    const HEADER: [&str; 2] = ["шапк", "header"];
    const LOOK: [&str; 13] = [
        "центр",
        "вправо",
        "влево",
        "крупн",
        "мельч",
        "увелич",
        "уменьш",
        "сдвин",
        "подвин",
        "bold",
        "italic",
        "bigger",
        "smaller",
    ];
    const WRITE: [&str; 8] = [
        "сдела",
        "добав",
        "встав",
        "напиш",
        "впиш",
        "постав",
        "write",
        "add",
    ];
    const PLACE: [&str; 5] = ["внизу", "снизу", "конец", "конце", "начал"];
    const ASK: [&str; 11] = [
        "сколько",
        "какой",
        "какая",
        "какое",
        "какие",
        "кому",
        "кто",
        "когда",
        "где",
        "how",
        "what",
    ];
    let thing = |w: &String| begins(w, &THING) || begins(w, &HEADER);
    let has = |list: &[&str]| words.iter().any(|w| begins(w, list));
    let pair = |at: usize| {
        let word = |i: usize| words.get(at + i).map_or("", String::as_str);
        (word(0), word(1))
    };
    let first = pair(0);
    words
        .iter()
        .any(|w| begins(w, &EDIT) || w.strip_prefix("по").is_some_and(|w| begins(w, &EDIT)))
        || begins(first.0, &THING)
        || first.0 == "sign"
        || (words.iter().any(thing) && has(&LOOK))
        // «Сделай заголовок красным», «добавь текст о сроках», но не «добавь кота с текстом».
        || words
            .windows(2)
            .any(|w| begins(&w[0], &WRITE) && thing(&w[1]))
        // «Напиши внизу: Иван», «добавь в конец дату».
        || (has(&PLACE) && begins(first.0, &WRITE) && {
            let (next, after) = pair(1);
            begins(next, &PLACE) || begins(after, &PLACE)
        })
        // «Какой срок указан», но не «какой-нибудь герб».
        || (ASK.contains(&first.0) && !matches!(first.1, "нибудь" | "то" | "либо"))
        || matches!(first, ("о", "чем") | ("есть", "ли"))
}

/// «сделай новую презентацию»: хозяин просит отдельный документ, а не открытый. «Добавь новый
/// слайд» и «новый столбец» это часть открытого.
pub fn wants_new(topic: &str) -> bool {
    const PARTS: [&str; 20] = [
        "слайд",
        "строк",
        "строч",
        "столб",
        "колон",
        "ячейк",
        "лист",
        "страниц",
        "пункт",
        "абзац",
        "раздел",
        "заголов",
        "диаграм",
        "фигур",
        "картин",
        "slide",
        "row",
        "column",
        "sheet",
        "chart",
    ];
    // «Добавь», «вставь», «допиши»: речь об открытом документе.
    const ADDS: [&str; 9] = [
        "впиш",
        "добав",
        "встав",
        "допиш",
        "допол",
        "add",
        "insert",
        "append",
        "paste",
    ];
    // «новую тему в презентацию», «новую таблицу на третий слайд».
    const INTO: [&str; 6] = ["в", "на", "к", "to", "into", "on"];
    const WHOLE: [&str; 15] = [
        "презентац",
        "документ",
        "файл",
        "книг",
        "таблиц",
        "отчет",
        "письм",
        "резюме",
        "бюджет",
        "листовк",
        "presentation",
        "document",
        "file",
        "workbook",
        "table",
    ];
    let words = words(topic);
    let starts = |w: &String, list: &[&str]| list.iter().any(|s| w.starts_with(s));
    let known = |w: &String| starts(w, &PARTS) || starts(w, &WHOLE);
    let into = words.iter().enumerate().any(|(at, w)| {
        INTO.contains(&w.as_str())
            && (words.get(at + 1).is_some_and(known)
                || words.get(at + 2).is_some_and(|w| starts(w, &PARTS)))
    });
    let new = |w: &String| {
        matches!(
            w.as_str(),
            "новый" | "новую" | "новое" | "новая" | "новой" | "новом" | "new"
        )
    };
    if into {
        return false;
    }
    // «Впиши заказы в новую таблицу»: добавляют, но не в открытое.
    if words
        .windows(3)
        .any(|w| INTO.contains(&w[0].as_str()) && new(&w[1]) && starts(&w[2], &WHOLE))
    {
        return true;
    }
    if words.iter().take(3).any(|w| starts(w, &ADDS)) {
        return false;
    }
    words.iter().take(4).enumerate().any(|(at, w)| {
        // Новым бывает то, что названо сразу за словом: «новый красивый слайд для таблицы».
        let named = words[at + 1..].iter().take(3).find(|w| known(w));
        new(w) && named.is_none_or(|w| starts(w, &WHOLE))
    })
}

/// Хозяин прямо просит удалить: без этого ничего его не удаляется. Считаются только повеление
/// и неопределённая форма, и не под отрицанием в той же части фразы.
#[must_use]
pub fn wants_delete(topic: &str) -> bool {
    topic
        .to_lowercase()
        .replace('ё', "е")
        .split(['.', ',', ';', ':', '!', '?', '\n', '—'])
        .any(asks_to_delete)
}

fn asks_to_delete(part: &str) -> bool {
    const ASK: [&str; 27] = [
        "удали",
        "удалите",
        "удалить",
        "удаляй",
        "удаляйте",
        "удалять",
        "убери",
        "уберите",
        "убрать",
        "убирай",
        "убирайте",
        "сотри",
        "сотрите",
        "стереть",
        "стирай",
        "выкинь",
        "выкиньте",
        "выкинуть",
        "выброси",
        "выбросите",
        "выбросить",
        "снеси",
        "снесите",
        "снести",
        "delete",
        "remove",
        "erase",
    ];
    const NOT: [&str; 8] = [
        "не",
        "ни",
        "ничего",
        "нельзя",
        "not",
        "never",
        "don",
        "dont",
    ];
    let words: Vec<&str> = part
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    // «а»/«но» начинают новую часть: прежнее отрицание к ней не относится.
    words
        .split(|w| matches!(*w, "а" | "но" | "but"))
        .any(|words| {
            words.iter().enumerate().any(|(at, word)| {
                ASK.contains(word)
                && !words[..at].iter().any(|w| NOT.contains(w))
                && (at == 0 || words[at - 1] != "без")
                // «удалять не надо».
                && !words[at..]
                    .windows(2)
                    .any(|w| w[0] == "не" && matches!(w[1], "надо" | "нужно" | "стоит" | "смей"))
            })
        })
}

/// Хозяин просит переделать открытый документ, а не дописать в него: назвал сам документ
/// («в этом документе») или просьба начинается с оформления («поля 2 см»). «Отчёт шрифтом
/// Arial» это новый текст, чужой текст рядом он не перекрашивает.
#[must_use]
pub fn wants_change(topic: &str) -> bool {
    const LOOK: [&str; 11] = [
        "поля",
        "полей",
        "полям",
        "шрифт",
        "стил",
        "ориентац",
        "нумерац",
        "номер",
        "альбомн",
        "отступ",
        "margin",
    ];
    const THIS: [&str; 11] = [
        "этом",
        "этот",
        "этому",
        "открыт",
        "моем",
        "мой",
        "весь",
        "всем",
        "всего",
        "this",
        "whole",
    ];
    const DOC: [&str; 4] = ["документ", "файл", "текст", "document"];
    let words = words(topic);
    let starts = |w: &String, list: &[&str]| list.iter().any(|s| w.starts_with(s));
    let named = words
        .windows(2)
        .any(|w| starts(&w[0], &THIS) && starts(&w[1], &DOC));
    // «Прижми шапку вправо и пронумеруй страницы».
    let numbered = words.iter().any(|w| starts(w, &["пронумер", "number"]))
        && words.iter().any(|w| starts(w, &["страниц", "page"]));
    let look = |w: &String| starts(w, &LOOK) && !w.starts_with("стильн");
    named || numbered || words.iter().take(3).any(look)
}

mod check;
mod model;
mod stream;
#[cfg(test)]
mod tests;

pub(crate) use check::{
    OPEN_SHEET, address, cell_ref, on_sheets, safe_across_sheets, safe_answer, safe_formula,
    sheets_named,
};
pub use check::{OpsError, Verdict, parse_reply, parse_verdict};
pub use model::*;
pub use stream::Stream;

/// Исправления после проверки без того, что задвоилось бы: диаграммы, таблицы Excel и правила,
/// уже бывшие в первом ответе `first`, и любые вставки.
#[must_use]
pub fn mend(ops: Vec<Op>, first: &str) -> Vec<Op> {
    ops.into_iter()
        .filter(|op| match op {
            Op::Chart(_) => !first.contains("\"chart\""),
            Op::ListObject { .. } | Op::StyleTable { .. } => !first.contains("_object\""),
            Op::Conditional { .. } => !first.contains("\"conditional\""),
            Op::Summary { .. } => !first.contains("\"summary\""),
            Op::InsertRows { .. }
            | Op::InsertColumns { .. }
            | Op::AddColumn { .. }
            | Op::Change { .. }
            | Op::MoveColumn { .. }
            | Op::DeleteColumns { .. }
            | Op::DeleteRows { .. }
            | Op::CopySheet { .. }
            | Op::Title { .. }
            | Op::SplitSheets { .. }
            | Op::InsertParagraphs(_)
            | Op::DeleteParagraphs { .. }
            | Op::MoveParagraphs { .. }
            | Op::ReplaceText { .. } => false,
            _ => true,
        })
        .collect()
}
