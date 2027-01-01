//! Документ впереди (таблица, презентация, текст) уходит мозгу, только когда просьба о нём.
//!
//! Личное бывает и в «Книга1.xlsx», а вопросу о погоде лист не нужен: по прочим фразам мозг узнаёт
//! лишь, какая программа открыта. Ошибка отбора стоит одного круга, а не дела: мозг пишет `look` и
//! видит всё.

use super::material;
use super::page::about_shown;

/// Строка вместо имени файла, элементов и листа.
pub(super) const CLOSED: &str = "открыт документ, его имя и содержимое не показаны: если просьба о \
нём, напиши `look`";

/// Что из открытого документа видит мозг.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Paper {
    /// Только то, какая это программа.
    Closed,
    /// Имя, кнопки и лист.
    Shown,
    /// И сам текст: мозг попросил его словом `look`, а хозяин спрашивал, а не поручал дело.
    Asked,
}

impl Paper {
    /// Для экрана, о котором мозг не просил: просьба должна быть о документе.
    pub(super) fn of(wish: &str) -> Self {
        if about(wish) {
            Self::Shown
        } else {
            Self::Closed
        }
    }
}

/// Программа, в окне которой документ хозяина (id или имя файла).
pub(crate) fn holds(app: &str) -> bool {
    const PARTS: [&str; 9] = [
        "excel",
        "word",
        "powerp",
        "libreoffice",
        "soffice",
        "onlyoffice",
        "onenote",
        "notion",
        "obsidian",
    ];
    let low = app.to_lowercase();
    PARTS.iter().any(|p| low.contains(p))
}

/// Начала слов, которые говорят только о листе, слайде и тексте.
const PARTS: &[&str] = &[
    "таблиц",
    "табличк",
    "лист",
    "ячейк",
    "ячеек",
    "строк",
    "строч",
    "столб",
    "колон",
    "слайд",
    "презентац",
    "абзац",
    "заголов",
    "диаграм",
    "формул",
    "сумм",
    "шрифт",
    "жирн",
    "курсив",
    "рамк",
    "отступ",
    "нумерац",
    "выдел",
    "сортир",
    "отсорт",
    "фильтр",
    "отфильтр",
    "закрас",
    "раскрас",
    "покрас",
    "оформ",
    "формат",
    "отформат",
    "посчит",
    "подсчит",
    "рассчит",
    "вычисл",
    "эксел",
    "ворд",
    "пауэрпоинт",
    "повер",
];
/// Начала слов, которые бывают и о документе, и о другом.
const MAYBE: &[&str] = &[
    "документ",
    "текст",
    "отчет",
    "конспект",
    "смет",
    "бюджет",
    "список",
    "списк",
    "данны",
    "график",
    "цифр",
    "итог",
    "средн",
    "тут",
    "здесь",
    "запиш",
    "добав",
    "сложи",
];
/// То же о правке: правят обычно то, что открыто.
const EDITS: &[&str] = &[
    "увелич",
    "уменьш",
    "крупн",
    "встав",
    "допиш",
    "впиш",
    "объедин",
    "замен",
    "исправ",
    "измен",
    "помен",
    "удал",
    "убер",
    "убра",
    "улучш",
    "поправ",
    "заполн",
    "очист",
    "перенес",
    "перемест",
    "продолж",
    "цвет",
    "красив",
    "шапк",
];
/// Слова целиком, английские.
const ENGLISH: &[&str] = &[
    "table",
    "sheet",
    "spreadsheet",
    "cell",
    "cells",
    "row",
    "rows",
    "column",
    "columns",
    "slide",
    "slides",
    "presentation",
    "chart",
    "formula",
    "total",
    "sum",
    "sort",
    "bold",
    "font",
    "excel",
    "word",
    "powerpoint",
    "paragraph",
    "heading",
    "highlight",
];
/// Начала слов: речь о мире вокруг, и [`MAYBE`] с [`EDITS`] не считаются.
const WORLD: &[&str] = &["погод", "матч", "игр", "курс", "новост"];
/// То же о другом на компьютере хозяина и о его делах.
const OWN: &[&str] = &[
    "напомин",
    "напомн",
    "таймер",
    "будильник",
    "календар",
    "почт",
    "письм",
    "сообщен",
    "телеграм",
    "ватсап",
    "браузер",
    "сайт",
    "ютуб",
    "youtube",
    "интернет",
    "гугл",
    "google",
    "файл",
    "папк",
    "корзин",
    "громк",
    "ярк",
    "програм",
    "приложен",
    "вкладк",
    "замет",
    "памят",
    "найди",
    "открой",
    "закрой",
];

/// Слова фразы строчными и без «ё».
pub(super) fn words(wish: &str) -> Vec<String> {
    wish.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn has(words: &[String], stems: &[&str]) -> bool {
    words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)))
}

/// Просит ли фраза хозяина что-то об открытом документе.
pub(crate) fn about(wish: &str) -> bool {
    let words = words(wish);
    has(&words, PARTS)
        || words.iter().any(|w| ENGLISH.contains(&w.as_str()))
        || ((has(&words, MAYBE) || has(&words, EDITS)) && !elsewhere(wish))
        || material::asks(wish)
        || about_shown(wish)
}

/// Правит ли просьба то, чего сама не называет: «убери его», «исправь это». Перед текстом такая
/// бывает и о другом.
#[must_use]
pub fn edits_unnamed(wish: &str) -> bool {
    let words = words(wish);
    let named = has(&words, PARTS)
        || has(&words, MAYBE)
        || words.iter().any(|w| ENGLISH.contains(&w.as_str()));
    !named && alfred_intent::says_it(wish)
}

/// То же о документе на сайте. «Добавь молоко в список» и «запиши телефон» чаще просят Альфреда
/// запомнить, поэтому одних этих слов мало: «добавь строку», «запиши в документ».
pub(crate) fn about_page(wish: &str) -> bool {
    const LISTS: &[&str] = &["добав", "запиш", "список", "списк"];
    let rest: Vec<_> = words(wish)
        .into_iter()
        .filter(|w| !LISTS.iter().any(|s| w.starts_with(s)))
        .collect();
    about(&rest.join(" "))
}

/// Просит ли она поправить кусок текста, а в чём он, не говорит: «допиши абзац», «исправь ошибки».
/// «Допиши строку в смету» и «убери строку из списка» называют документ, и открыт ли он, неизвестно.
/// Одной правки мало: «убери звук», «поменяй обои».
pub(super) fn edits_piece(wish: &str) -> bool {
    /// Из чего состоит написанное: отдельной бумагой это не бывает.
    const TEXT: &[&str] = &[
        "текст",
        "абзац",
        "предложен",
        "слово",
        "ошибк",
        "опечат",
        "запят",
    ];
    let words = words(wish);
    let named = words
        .iter()
        .any(|w| matches!(w.as_str(), "в" | "во" | "из"));
    let edits = has(&words, EDITS);
    let piece = edits && has(&words, PARTS)
        || (edits || has(&words, &["добав", "выдел"])) && has(&words, TEXT);
    piece && !named && !elsewhere(wish)
}

/// Названо ли во фразе другое: погода, сайт, письмо.
pub(crate) fn elsewhere(wish: &str) -> bool {
    let words = words(wish);
    has(&words, WORLD) || has(&words, OWN)
}

/// Названо ли то, что есть у самого хозяина: лист, файл, письмо, напоминание, программа.
pub(super) fn of_owner(words: &[String]) -> bool {
    has(words, PARTS) || has(words, OWN) || words.iter().any(|w| ENGLISH.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::edits_unnamed;

    #[test]
    fn a_wish_about_it_names_nothing_in_the_document() {
        for wish in ["убери его", "а теперь исправь это", "поменяй их местами"]
        {
            assert!(edits_unnamed(wish), "{wish}");
        }
        for wish in [
            "убери эту строку",
            "исправь ошибки",
            "переведи этот документ",
        ] {
            assert!(!edits_unnamed(wish), "{wish}");
        }
    }
}
