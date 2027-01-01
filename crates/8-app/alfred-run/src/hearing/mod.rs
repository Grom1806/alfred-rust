//! Понимание плохо выговоренной речи: всё, что делается с текстом между слухом и ходом.
//!
//! Четыре слоя, от дешёвого к дорогому:
//! 1. выученные исправления (ключ звучания → слово), потом словарь горячих слов: слова фразы
//!    подтягиваются к тому, что Альфред умеет называть (микросекунды, без модели);
//! 2. второе мнение (whisper): если слух сомневается, берём и его текст, но ждём недолго;
//! 3. выбор из вариантов: каждый вариант прогоняется через разбор кода без исполнения, берётся
//!    первый понятый, но закрыть или стереть можно только по словам, которые правда прозвучали;
//!    мозгу при неудаче отдаются все варианты сразу («услышано: A / B»), дословный первым;
//! 4. переспрос вместо угадывания: два близких кандидата и нетривиальное действие — короткий
//!    вопрос «Блокнот или блог?», ответ одним словом.
//!
//! Обучение: если хозяин в течение 15 с повторил команду по-другому («нет, я сказал …») и она
//! удалась, запоминается пара «ключ звучания → слово словаря». Сырые фразы не хранятся.

use std::time::{Duration, Instant};

use alfred_ear::Pending;
use alfred_fuzzy::{Ambiguity, Hotwords, Learned, Matcher};
use alfred_memory::HeardStore;
use alfred_turn::Probe;

/// Сколько ждать второе мнение после финала основного слуха.
pub const SECOND_WAIT: Duration = Duration::from_millis(300);
/// Окно, в котором повтор команды считается исправлением предыдущей.
pub const CORRECTION_WINDOW: Duration = Duration::from_secs(15);
/// Сколько живёт вопрос «А или Б?».
pub const CLARIFY_WINDOW: Duration = Duration::from_secs(20);
/// Наименьшее сходство слов, при котором пара «услышано → имелось в виду» считается ошибкой слуха.
const LESSON_MIN_SIMILARITY: f32 = 0.5;
/// Порог, с которым ответ хозяина узнаётся как один из вариантов вопроса.
const PICK_THRESHOLD: f32 = 0.72;
/// Запас лучшего варианта над другим.
const PICK_MARGIN: f32 = 0.08;
/// Наибольшее число вариантов в одной фразе мозгу.
const MAX_VARIANTS: usize = 3;

/// Начала фраз-исправлений («нет, я сказал открой блокнот»), слова в свёрнутом виде.
const CORRECTION_PREFIXES: &[&[&str]] = &[
    &["нет", "не", "то", "я", "сказал"],
    &["нет", "я", "сказал"],
    &["не", "то", "я", "сказал"],
    &["нет", "не", "то"],
    &["я", "сказал"],
    &["не", "то"],
];

/// Слова-порядковые для выбора из двух вариантов.
const FIRST_WORDS: &[&str] = &["первый", "первое", "первую", "первая", "один", "раз", "1"];
const SECOND_WORDS: &[&str] = &["второй", "второе", "вторую", "вторая", "два", "2"];
/// Слова вокруг ответа на вопрос, которые ничего не меняют: «нет, я сказал второй вариант».
const REPLY_FILL: &[&str] = &[
    "да",
    "нет",
    "ну",
    "то",
    "тогда",
    "лучше",
    "пусть",
    "я",
    "сказал",
    "это",
    "давай",
    "вариант",
    "пожалуйста",
    "альфред",
];

/// Что решил слух по фразе.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Decision {
    /// Исполнять `text`; мозгу, если код не поймёт, отдать `said`.
    Run {
        /// Текст для кода (выбранный вариант).
        text: String,
        /// Текст для мозга: исходный или «услышано: A / B».
        said: String,
        /// Выученные пары, которые нужно запомнить, если ход удастся.
        lessons: Vec<Lesson>,
        /// Что произошло по дороге (для событий цикла).
        info: Info,
        /// Звук фразы и `text` говорят одно и то же: нет слов-исправления в начале и это не
        /// ответ на вопрос «А или Б?». Только такой фразе можно подписать запись голоса.
        own_words: bool,
        /// Фраза поправляет предыдущую: слова отличаются похожими на слух кусками.
        corrects: bool,
    },
    /// Спросить хозяина и ждать ответ одним словом.
    Ask {
        /// Вопрос вслух.
        question: String,
        /// Что произошло по дороге.
        info: Info,
    },
}

/// Что видно снаружи из работы слуха; текстов хозяина нет.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Info {
    /// Словарь или выученное исправление поменяли слова.
    pub(crate) corrected: bool,
    /// Второе мнение пришло вовремя; `Some(true)` — совпало с основным.
    pub(crate) second: Option<bool>,
}

/// Пара «ключ звучания → слово словаря».
type Lesson = (String, String);

/// Вариант вопроса.
#[derive(Debug)]
struct Choice {
    label: String,
    text: String,
    lesson: Option<Lesson>,
}

impl Choice {
    fn new(label: &str, text: &str, lesson: Option<Lesson>) -> Self {
        Self {
            label: label.to_owned(),
            text: text.to_owned(),
            lesson,
        }
    }
}

/// Фраза после правок слуха.
struct Fixed {
    text: String,
    /// С одними правками, которым научил хозяин, без догадок словаря.
    taught: String,
    changed: bool,
    ambiguity: Option<Ambiguity>,
    /// Догадка словаря, с которой код понял не больше: её увидит только мозг.
    guess: Option<String>,
}

/// Собранные кандидаты по одной фразе.
struct Gathered {
    list: Vec<String>,
    /// Запись основного слуха без догадок словаря: только по ней можно закрыть или стереть.
    spoken: Vec<String>,
    p_text: String,
    a_text: Option<String>,
    /// Слово словаря и вся фраза с ним, когда словарь не смог выбрать из двух.
    variants: Vec<(String, String)>,
    /// Услышанное окно неоднозначности (для выученной пары).
    heard: Option<Box<str>>,
    info: Info,
}

#[derive(Debug)]
struct Clarify {
    options: Vec<Choice>,
    at: Instant,
}

/// Прошлая фраза: нужна, чтобы отличить исправление от новой просьбы. Живёт в памяти 15 с.
#[derive(Debug)]
struct Last {
    raw: String,
    ok: bool,
    at: Instant,
}

/// Понимание речи.
pub struct Hearing {
    hot: Hotwords,
    learned: Learned,
    store: Option<HeardStore>,
    names: Vec<Box<str>>,
    epoch: Option<usize>,
    wait: Duration,
    last: Option<Last>,
    clarify: Option<Clarify>,
    matcher: Matcher,
}

impl std::fmt::Debug for Hearing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hearing")
            .field("hot", &self.hot.len())
            .field("learned", &self.learned.len())
            .finish_non_exhaustive()
    }
}

impl Default for Hearing {
    fn default() -> Self {
        Self::new()
    }
}

mod decide;
mod learn;
mod text;

pub(crate) use text::correction_start;
#[cfg(feature = "brain")]
pub(crate) use text::first_heard;
use text::{key_of_phrase, norm};

impl Hearing {
    /// Слух без словаря и без памяти исправлений (словарь наполняется на первой фразе).
    #[must_use]
    pub fn new() -> Self {
        Self {
            hot: Hotwords::new(),
            learned: Learned::new(),
            store: None,
            names: Vec::new(),
            epoch: None,
            wait: SECOND_WAIT,
            last: None,
            clarify: None,
            matcher: Matcher::new(),
        }
    }

    /// Подключить хранилище выученных исправлений: сохранённое загружается сразу.
    pub fn set_store(&mut self, store: HeardStore) {
        for (k, t) in store.iter() {
            self.learned.insert(k, t);
        }
        self.store = Some(store);
    }

    /// Имена и названия из памяти хозяина (контакты, проекты, места): попадают в словарь.
    pub fn set_names<S: AsRef<str>>(&mut self, names: &[S]) {
        self.names = names.iter().map(|n| n.as_ref().into()).collect();
        self.epoch = None;
    }

    /// Сколько ждать второе мнение.
    pub const fn set_second_wait(&mut self, wait: Duration) {
        self.wait = wait;
    }

    /// Слова словаря (для проверок и для подсказки второму распознавателю).
    #[must_use]
    pub fn hot(&self) -> &Hotwords {
        &self.hot
    }

    /// Сколько исправлений выучено.
    #[must_use]
    pub fn learned_len(&self) -> usize {
        self.learned.len()
    }

    /// Пересобрать словарь, если источники слов изменились (`epoch` от движка хода).
    pub(crate) fn refresh(&mut self, epoch: usize, fill: impl FnOnce(&mut Hotwords)) {
        if self.epoch == Some(epoch) {
            return;
        }
        self.hot.clear();
        fill(&mut self.hot);
        for n in &self.names {
            self.hot.add_one(alfred_fuzzy::HotKind::Name, n);
        }
        self.epoch = Some(epoch);
    }
}

#[cfg(test)]
mod tests;
