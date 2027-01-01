//! Большие дела с файлами: только по прямой просьбе хозяина и только его словами в новых именах.

use alfred_domain::{EachRule, EachWork};

use super::{Sources, mentions, sort_asked, words};

const MOVING: &[&str] = &["перенес", "перемест", "перелож", "полож", "сложи", "move"];
const COPYING: &[&str] = &["скопир", "копир", "copy"];
const RENAMING: &[&str] = &["переимен", "назов", "пронумер", "rename", "number"];
const BINNING: &[&str] = &[
    "удал",
    "убер",
    "убра",
    "выкин",
    "выброс",
    "сотри",
    "стер",
    "стир",
    "очист",
    "почист",
    "избав",
    "delete",
    "remove",
    "erase",
    "trash",
    "clear",
    "clean",
];
const TABLING: &[&str] = &[
    "таблиц",
    "сводк",
    "сведи",
    "собер",
    "выпиш",
    "эксел",
    "table",
    "sheet",
    "excel",
    "collect",
];
/// Так зовут таблицу, когда имени ей хозяин не дал.
const TABLE_NAMES: &[&str] = &["таблиц", "сводка", "итог", "table", "summary", "данные"];

/// Слова образца, которых нет у самих файлов: всё вне скобок и новое в `{name:что>чем}`.
fn own_words(pattern: &str) -> String {
    let mut out = String::new();
    for (i, part) in pattern.split('{').enumerate() {
        let (inner, words) = match part.split_once('}') {
            Some(split) if i > 0 => split,
            _ => ("", part),
        };
        let new = inner.strip_prefix("name:").and_then(|r| r.split_once('>'));
        out.push_str(new.map_or("", |(_, new)| new));
        out.push(' ');
        out.push_str(words);
        out.push(' ');
    }
    out
}

/// Просил ли он это, и нет ли в новых именах слова, которое принёс чужой текст.
pub(super) fn his(rule: &EachRule, task: &str, sources: &Sources) -> bool {
    let clean = |text: &str, free: &[&str]| {
        words(text)
            .iter()
            .all(|w| free.iter().any(|f| w.starts_with(f)) || !sources.carried(w))
    };
    let folder = rule.folder.as_str().trim();
    let place = matches!(folder, "" | "here") || sources.file(folder);
    place
        && match &rule.work {
            EachWork::Move(to) => {
                (sort_asked(task) || mentions(task, MOVING)) && clean(&own_words(to.as_str()), &[])
            }
            EachWork::Copy(to) => mentions(task, COPYING) && clean(&own_words(to.as_str()), &[]),
            EachWork::Recycle(_) => mentions(task, BINNING),
            EachWork::Rename(to) => mentions(task, RENAMING) && clean(&own_words(to.as_str()), &[]),
            // Подписи и столбцы берутся из самих документов: они остаются внутри таблицы.
            EachWork::Table { name, .. } => {
                mentions(task, TABLING) && clean(name.as_str(), TABLE_NAMES)
            }
        }
}
