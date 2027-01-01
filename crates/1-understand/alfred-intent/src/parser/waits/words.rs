//! Словари поручений с ожиданием и разбор фразы на слова.

use crate::compound::is_known_verb;
use crate::normalize::{fold, trim_edges};
use crate::spoken;

/// Длиннее это уже рассказ, слов.
pub(super) const MAX_WORDS: usize = 24;
/// Сколько просьб может быть в одном деле.
pub(super) const MAX_STEPS: usize = 4;

/// Начало условия. Первым проверяется длинное.
pub(in crate::parser) const WHEN: &[&[&str]] = &[
    &["после", "того", "как"],
    &["как", "только"],
    &["когда"],
    &["если"],
];
/// Глаголы «скажи мне».
pub(in crate::parser) const TELL: &[&str] = &[
    "скажи",
    "скажите",
    "сказать",
    "скажешь",
    "сообщи",
    "сообщите",
    "сообщить",
    "предупреди",
    "предупредить",
    "оповести",
    "оповестить",
    "уведоми",
    "уведомить",
    "напомни",
    "напомнить",
    "маякни",
    "свистни",
    "позови",
    "позвать",
];
/// Слова вокруг «скажи», которые ничего не добавляют.
pub(super) const TELL_FILLER: &[&str] = &[
    "мне",
    "об",
    "этом",
    "это",
    "пожалуйста",
    "сразу",
    "тогда",
    "то",
    "потом",
    "знать",
    "тоже",
    "голосом",
];
/// Слова условия, которые ничего не меняют.
pub(super) const FILLER: &[&str] = &[
    "у",
    "меня",
    "мой",
    "моя",
    "мое",
    "мои",
    "этот",
    "эта",
    "это",
    "эти",
    "там",
    "уже",
    "наконец",
    "полностью",
    "до",
    "конца",
    "сам",
    "сама",
    "само",
    "я",
    "ты",
    "программа",
    "программу",
    "программы",
    "приложение",
    "приложения",
    "вдруг",
    "он",
    "она",
    "оно",
    "они",
];
/// Что качается, когда имя не важно.
pub(super) const FILE_WORDS: &[&str] = &[
    "файл",
    "файлы",
    "файла",
    "файлов",
    "документ",
    "документы",
    "архив",
    "видео",
    "фильм",
    "картинка",
    "картинки",
    "установщик",
    "книга",
    "папка",
    "из",
    "интернета",
    "браузере",
    "хроме",
    "в",
];
pub(super) const ALL_WORDS: &[&str] = &["все", "всё", "весь"];
pub(super) const DOWNLOADED: &[&str] = &[
    "скачается",
    "скачаются",
    "скачаешь",
    "скачаю",
    "скачает",
    "докачается",
    "докачаются",
    "докачает",
    "догрузится",
    "догрузятся",
];
pub(super) const DOWNLOAD_NOUN: &[&str] = &[
    "загрузка",
    "загрузки",
    "скачивание",
    "скачиваться",
    "качаться",
    "загружаться",
    "закачка",
];
pub(super) const INSTALLED: &[&str] = &["установится", "установятся", "доустановится", "установлю"];
pub(super) const INSTALL_NOUN: &[&str] = &["установка", "установку", "устанавливаться"];
/// Начала слов о том, чего в списке программ не бывает: ждать такое программой значит не дождаться.
pub(super) const NOT_PROGRAMS: &[&str] = &[
    "обновл",
    "апдейт",
    "патч",
    "драйвер",
    "систем",
    "windows",
    "виндовс",
    "винд",
];
pub(super) const ENDS: &[&str] = &[
    "закончится",
    "закончатся",
    "закончит",
    "кончится",
    "завершится",
    "завершатся",
    "пройдет",
    "перестанет",
];
pub(super) const CLOSED: &[&str] = &["закроется", "закроются", "закрою", "закроешь", "завершится"];
pub(super) const OPENED: &[&str] = &[
    "откроется",
    "откроются",
    "открою",
    "откроешь",
    "запустится",
    "запущу",
];
/// «Открой её», «открой программу»: то, о чём было условие.
pub(super) const THAT: &[&str] = &["ее", "его", "программу", "приложение", "снова", "опять"];

/// Слово фразы: как сказано и в свёрнутом виде.
#[derive(Clone)]
pub(in crate::parser) struct Word<'a> {
    pub(in crate::parser) said: &'a str,
    pub(in crate::parser) folded: String,
    /// Место в исходной фразе, байт.
    pub(in crate::parser) from: usize,
}

pub(in crate::parser) fn index(text: &str) -> Vec<Word<'_>> {
    text.split_whitespace()
        .map(trim_edges)
        .filter(|w| !w.is_empty())
        .map(|w| Word {
            said: w,
            folded: fold(w),
            from: w.as_ptr() as usize - text.as_ptr() as usize,
        })
        .collect()
}

pub(in crate::parser) fn any(word: &Word<'_>, list: &[&str]) -> bool {
    list.contains(&word.folded.as_str())
}

pub(in crate::parser) fn at(words: &[Word<'_>], pattern: &[&str]) -> bool {
    words.len() >= pattern.len() && words.iter().zip(pattern).all(|(w, p)| w.folded == *p)
}

pub(super) fn is_tell(word: &Word<'_>) -> bool {
    any(word, TELL)
}

/// Слово начинает дело: «скажи», «открой», «выключи».
pub(in crate::parser) fn starts_deed(words: &[Word<'_>], i: usize) -> bool {
    let w = &words[i];
    is_tell(w)
        || at(&words[i..], &["дай", "знать"])
        || spoken::is_command_verb(w.said)
        || is_known_verb(w.said)
}

pub(super) fn joined(words: &[&Word<'_>]) -> String {
    words.iter().map(|w| w.said).collect::<Vec<_>>().join(" ")
}
