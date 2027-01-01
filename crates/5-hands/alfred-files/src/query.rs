//! Запрос к индексу: нечёткое имя, класс, папка, время, сортировка. И разбор русской фразы.
//!
//! Приватность: найденные имена - данные хозяина. `Debug` у [`Hit`] печатает только класс и длину.

use std::fmt;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::kind::Kind;
use clock::days_from_civil;
pub use clock::{Clock, utc_offset_at};
pub(crate) use clock::{civil_from_days, time_ok};
pub use parse::{Parsed, QueryParser};

/// Порог похожести слова запроса на слово имени.
const WORD_THRESHOLD: f32 = 0.72;
/// Два лучших результата ближе этого считаются неразличимыми.
const AMBIGUITY_MARGIN: f32 = 0.04;
/// Слова, которые не ищутся в именах.
const STOP: [&str; 60] = [
    "открой",
    "открыть",
    "покажи",
    "показать",
    "где",
    "дай",
    "запусти",
    "самый",
    "самую",
    "самое",
    "самые",
    "найти",
    "мне",
    "ещё",
    "пожалуйста",
    "за",
    "в",
    "на",
    "из",
    "и",
    "по",
    "мой",
    "моя",
    "моё",
    "мою",
    "мои",
    "моих",
    "найди",
    // Связки обычной речи: «презентация, которую я делал на прошлой неделе».
    "я",
    "мне",
    "меня",
    "у",
    "там",
    "все",
    "всё",
    "весь",
    "этот",
    "эту",
    "тот",
    "ту",
    "которая",
    "которую",
    "который",
    "которое",
    "которые",
    "делал",
    "делала",
    "делали",
    "скачал",
    "скачала",
    "сохранил",
    "сохранила",
    "про",
    "о",
    // «Файл с договором», «папка под названием отчёты».
    "с",
    "со",
    "под",
    "названием",
    "именем",
    "называется",
];

const DAY_MS: u64 = 86_400_000;

/// «Файл», «файлик», «файлом»: сказано, что ищут, а не как оно зовётся.
#[must_use]
pub fn is_file_word(word: &str) -> bool {
    let end = word.strip_prefix("файл");
    end.is_some_and(|end| {
        let end = end.strip_prefix("ик").unwrap_or(end);
        matches!(end, "" | "а" | "у" | "ом" | "е" | "и" | "ы")
    })
}

/// «Папка», «папочку», «папке».
#[must_use]
pub fn is_folder_word(word: &str) -> bool {
    let end = word
        .strip_prefix("папк")
        .or_else(|| word.strip_prefix("папочк"));
    end.is_some_and(|end| matches!(end, "а" | "и" | "у" | "е" | "ой"))
}

/// Слово фразы, а не имени.
fn is_stop(word: &str) -> bool {
    STOP.contains(&word) || is_file_word(word) || is_folder_word(word)
}

/// Фильтр по времени изменения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeFilter {
    /// Без ограничения.
    Any,
    /// С начала сегодняшнего дня (по местному времени).
    Today,
    /// Вчерашний день целиком.
    Yesterday,
    /// За последние N суток.
    LastDays(u32),
    /// Только самый свежий из подходящих («последний скачанный»).
    Latest,
    /// Позавчерашний день целиком.
    DayBeforeYesterday,
    /// Прошлая неделя: от четырнадцати до семи суток назад.
    LastWeek,
    /// С дня по день по местному времени, оба включительно; дни считаются от 1970-01-01.
    Days(i64, i64),
    /// Месяц `1..=12`: самый недавний такой, что уже начался («за март»).
    Month(u8),
}

/// Порядок результатов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// По похожести имени, при равенстве - новее выше.
    Relevance,
    /// Новее выше.
    Newest,
    /// Первым то, что появилось в папке последним («последний скачанный»), даже если старое с тех пор
    /// правили.
    Came,
    /// Больше выше.
    Largest,
    /// Меньше выше.
    Smallest,
}

/// Запрос.
#[derive(Debug, Clone)]
pub struct FileQuery {
    /// Слова имени (нечётко). Пусто - любое имя.
    pub name: String,
    /// Все сказанные слова, кроме места: вид и срок бывают частью имени («фото.txt», «программа
    /// праздника», «план на неделю»). Пусто: искать только по `name`.
    pub said: String,
    /// Просьба слово в слово, если в ней нашлось место: «фото на документы» это бывает и имя, а не
    /// картинка в «Документах».
    pub whole: String,
    /// Класс файла.
    pub kind: Option<Kind>,
    /// Класс просит само дело, а не слово: файл другого класса не подходит.
    pub only_kind: bool,
    /// Назван «документ», а не «ворд»: по имени сначала ищется текст, а нет его, то PDF, таблица или
    /// презентация. По времени выбирают сразу из всех.
    pub any_paper: bool,
    /// Только внутри этой папки.
    pub folder: Option<PathBuf>,
    /// Только внутри папок с таким именем, где бы они ни лежали.
    pub within: Option<Box<str>>,
    /// Фильтр времени.
    pub time: TimeFilter,
    /// Порядок.
    pub sort: Sort,
    /// Сколько результатов вернуть.
    pub limit: usize,
}

impl Default for FileQuery {
    fn default() -> Self {
        Self {
            name: String::new(),
            said: String::new(),
            whole: String::new(),
            kind: None,
            only_kind: false,
            any_paper: false,
            folder: None,
            within: None,
            time: TimeFilter::Any,
            sort: Sort::Relevance,
            limit: 10,
        }
    }
}

impl TimeFilter {
    /// С даты по дату включительно (год, месяц, число).
    #[must_use]
    pub fn between(from: (u16, u8, u8), to: (u16, u8, u8)) -> Self {
        let day = |(y, m, d): (u16, u8, u8)| days_from_civil(y.into(), m.into(), d.into());
        Self::Days(day(from), day(to))
    }
}

impl FileQuery {
    /// Запрос по имени.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }
}

/// Найденный файл.
#[derive(Clone, PartialEq)]
pub struct Hit {
    /// Полный путь.
    pub path: PathBuf,
    /// Размер в байтах (у папок 0).
    pub size: u64,
    /// Время изменения.
    pub modified: SystemTime,
    /// Класс.
    pub kind: Kind,
    /// Похожесть имени `0..=1`.
    pub score: f32,
}

impl fmt::Debug for Hit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = self.path.file_name().map_or(0, std::ffi::OsStr::len);
        f.debug_struct("Hit")
            .field("kind", &self.kind)
            .field("len", &len)
            .finish_non_exhaustive()
    }
}

/// Однозначен ли результат.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ambiguity {
    /// Лучший результат один (или результатов нет).
    Clear,
    /// Несколько почти одинаково похожих: лучше переспросить хозяина.
    Several(usize),
}

/// Итог поиска.
#[derive(Debug, Clone)]
pub struct Found {
    /// Результаты по порядку.
    pub hits: Vec<Hit>,
    /// Неоднозначность.
    pub ambiguity: Ambiguity,
}

impl Found {
    const fn none() -> Self {
        Self {
            hits: Vec::new(),
            ambiguity: Ambiguity::Clear,
        }
    }
}

mod clock;
mod find;
mod parse;
