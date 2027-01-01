//! Что лежит в папке хозяина и что в ней появилось: «что в загрузках», «что я скачал сегодня»,
//! «какие новые файлы на рабочем столе».
//!
//! Понятно, только когда знакомо каждое слово: «…и какой из них самый большой», «от Вани», «последним»
//! это уже другой вопрос, и его решает мозг.

use alfred_domain::{ActionKind, FolderAsk, Period, Target};

use super::number_token;
use crate::normalize::{fold, trim_edges};

/// Начала слов: скачано. Без названной папки речь о загрузках.
const TAKEN: &[&str] = &[
    "скачал",
    "скачан",
    "скачив",
    "закачал",
    "загрузил",
    "загружал",
    "загружен",
];
/// Начала слов: появилось в названной папке.
const CAME: &[&str] = &["новое", "нового", "новые", "новых", "появил", "добавил"];
/// Папки по началу слова. «Что на картинках» и «что в видео» спрашивают не о папке.
const FOLDERS: &[(&str, &str)] = &[
    ("загрузк", "downloads"),
    ("документах", "documents"),
    ("столе", "desktop"),
];
/// Слова, которые ничего не меняют.
const AROUND: &[&str] = &[
    "скажи",
    "покажи",
    "назови",
    "расскажи",
    "мне",
    "я",
    "мы",
    "у",
    "меня",
    "нас",
    "в",
    "во",
    "на",
    "за",
    "из",
    "интернета",
    "папке",
    "папку",
    "моей",
    "моих",
    "моем",
    "рабочем",
    "там",
    "сейчас",
    "все",
    "всего",
    "вообще",
    "лежит",
    "лежат",
    "есть",
    "находится",
    "хранится",
    "было",
    "последние",
    "последнюю",
    "последний",
    "файлы",
    "файлов",
    "файл",
];

/// Срок и сколько слов он занял.
fn period(words: &[String]) -> Option<(Period, usize)> {
    let days = |w: &String| matches!(w.as_str(), "дня" | "дней" | "день" | "суток");
    let first = words.first()?.as_str();
    match first {
        "сегодня" => Some((Period::Today, 1)),
        "вчера" => Some((Period::Yesterday, 1)),
        "неделю" => Some((Period::LastDays(7), 1)),
        "месяц" => Some((Period::LastDays(30), 1)),
        _ => {
            let n = number_token(first).filter(|n| *n > 0)?;
            let n = u16::try_from(n).ok()?;
            words
                .get(1)
                .is_some_and(days)
                .then_some((Period::LastDays(n), 2))
        }
    }
}

/// Вопрос о том, что в папке. `None`: спрашивают не об этом или не только об этом.
pub(super) fn inside_of(phrase: &str) -> Option<ActionKind> {
    let words: Vec<String> = phrase
        .split_whitespace()
        .map(|w| fold(trim_edges(w)))
        .filter(|w| !w.is_empty())
        .collect();
    let (mut asked, mut files) = (false, false);
    let (mut taken, mut came) = (false, false);
    let (mut folder, mut when) = (None, None);
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let w = word.as_str();
        let starts = |stems: &[&str]| stems.iter().any(|s| w.starts_with(s));
        at += 1;
        if matches!(w, "что" | "чего" | "какие") {
            asked = true;
        } else if w == "сколько" {
            // «Сколько в загрузках» спрашивает и о весе.
            asked = words.iter().any(|w| w == "файлов");
        } else if let Some((_, name)) = FOLDERS.iter().find(|(stem, _)| w.starts_with(stem)) {
            if folder.replace(*name).is_some() {
                return None;
            }
        } else if let Some((found, used)) = period(&words[at - 1..]) {
            if when.replace(found).is_some() {
                return None;
            }
            at += used - 1;
        } else if starts(TAKEN) {
            taken = true;
        } else if starts(CAME) {
            came = true;
        } else if !AROUND.contains(&w) {
            return None;
        } else {
            files |= w.starts_with("файл");
        }
    }
    let folder = folder.or_else(|| taken.then_some("downloads"))?;
    // «Что сегодня на рабочем столе» может быть и о самом экране.
    let screen = folder == "desktop" && when.is_some() && !(taken || came || files);
    if !asked || screen {
        return None;
    }
    // «Что нового» без срока это сегодня, а «что там лежит» и «что я скачал» это всё.
    let when = when.unwrap_or(if came { Period::Today } else { Period::Ever });
    Some(ActionKind::AskFolder {
        folder: Target::new(folder),
        ask: FolderAsk::Fresh(when),
    })
}
