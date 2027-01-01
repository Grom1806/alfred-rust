//! Выбор результата поиска и прямое открытие известной страницы.
//!
//! «открой второй результат», «открой первое видео», «открой тот, что с википедии»,
//! «открой ту статью про rust с хабра», «открой ютуб настройки», «назад к результатам».
//! Результаты выбираются по списку на странице, известные страницы по истории посещённых:
//! разбор только отдаёт слова хозяина, угадывать адрес он не должен.
//!
//! Где и как открыть («на втором экране», «заново») к названию страницы не относится, а имя
//! программы («клод код») это не страница на сайте с похожим именем.

use alfred_domain::{ActionKind, ResultPick, Target};
use alfred_fuzzy::Lookup;

use super::draw::has_stem;
use super::{PREPS, Parser, TAB_WORDS, is_in, join, number_token, split_words, trim_edges};
use crate::parser::{MAX_TARGET_WORDS, is_connector};
use crate::sites::{SITES, known_site_url};
use crate::spoken::without_manner;

/// Порядковые слова (свёрнутые, `ё` → `е`): все падежи, что слышатся у «открой …».
const ORDINALS: &[(&str, u8)] = &[
    ("первый", 1),
    ("первое", 1),
    ("первую", 1),
    ("первая", 1),
    ("второй", 2),
    ("второе", 2),
    ("вторую", 2),
    ("вторая", 2),
    ("третий", 3),
    ("третье", 3),
    ("третью", 3),
    ("третья", 3),
    ("четвертый", 4),
    ("четвертое", 4),
    ("четвертую", 4),
    ("пятый", 5),
    ("пятое", 5),
    ("пятую", 5),
    ("шестой", 6),
    ("шестое", 6),
    ("шестую", 6),
    ("седьмой", 7),
    ("седьмое", 7),
    ("седьмую", 7),
    ("восьмой", 8),
    ("восьмое", 8),
    ("восьмую", 8),
    ("девятый", 9),
    ("девятое", 9),
    ("девятую", 9),
    ("десятый", 10),
    ("десятое", 10),
    ("десятую", 10),
];
/// Что открывают по номеру: результат, ссылку, вариант, сайт.
const RESULT_NOUNS: &[&str] = &[
    "результат",
    "результата",
    "ссылку",
    "ссылка",
    "вариант",
    "сайт",
];
/// Видео: номер считается среди видео.
const VIDEO_NOUNS: &[&str] = &["видео", "ролик", "ролика", "клип"];
/// Слова, которые не мешают номеру.
const FILL: &[&str] = &[
    "мне",
    "пожалуйста",
    "этот",
    "эту",
    "тот",
    "ту",
    "самый",
    "самую",
    "из",
    "в",
    "поиска",
    "выдачи",
    "результатов",
    "списка",
    "списке",
    "поиске",
    "выдаче",
];
/// «Тот», «ту», «этот»: указание на конкретное.
const DEMO: &[&str] = &["тот", "ту", "то", "этот", "эту", "та", "эта"];
/// Склейка «тот, что …».
const GLUE: &[&str] = &[
    "что",
    "который",
    "которая",
    "которое",
    "самый",
    "самую",
    "мне",
    "пожалуйста",
];
/// Предлоги «с википедии», «из хабра», «на ютубе».
const FROM: &[&str] = &["с", "со", "из", "на", "от"];
/// Что открывали раньше: статья, страница, видео…
const PAGE_NOUNS: &[&str] = &[
    "статью",
    "статья",
    "страницу",
    "страница",
    "пост",
    "видео",
    "ролик",
    "сайт",
    "заметку",
    "новость",
    "документацию",
    "тему",
    "обзор",
    "ветку",
];
/// «Про», «о», «об», «по»: дальше тема.
const ABOUT: &[&str] = &["про", "о", "об", "по", "насчет", "насчёт"];
/// Слова, после которых «назад» значит «к списку результатов».
const BACK_WORDS: &[&str] = &["назад", "вернись", "вернитесь", "вернуться", "обратно"];
/// «Вернись», «вернуться»: идти назад, а не вернуть сделанное.
const GO_BACK: &[&str] = &["вернись", "вернитесь", "вернуться"];
/// Слова про список результатов.
const LIST_WORDS: &[&str] = &[
    "результатам",
    "результаты",
    "результатов",
    "выдаче",
    "выдачу",
    "списку",
    "список",
    "поиску",
    "поиска",
];
/// Предлоги и вежливость в «назад к результатам».
const BACK_FILL: &[&str] = &["к", "на", "в", "обратно", "пожалуйста"];
/// Слова-пустышки после названия сайта, кроме тех, что говорят, как открыть ([`without_manner`]).
const SITE_FILL: &[&str] = &[
    // «Вацап веб»: это название сайта целиком, а не страница «веб» на нём.
    "веб",
    "web",
    "онлайн",
    "пожалуйста",
    "ка",
    // «Открой ютуб в браузере»: где открыть, а не страница.
    "в",
    "браузере",
    "интернете",
];
/// После предлога это место, куда открыть, а не страница: «в новом окне», «на экране справа».
const PLACE_STEMS: &[&str] = &["экран", "монитор", "диспле", "окн", "окош", "вкладк"];
/// Где относительно экрана или другого окна; предлог перед ними не нужен.
const BESIDE: &[&str] = &[
    "слева",
    "справа",
    "влево",
    "вправо",
    "налево",
    "направо",
    "сверху",
    "снизу",
    "рядом",
    "поверх",
];
/// С этим словом название сайта становится именем программы: «клод код», «гитхаб десктоп».
const PROGRAM_MARKS: &[&str] = &[
    "код",
    "code",
    "десктоп",
    "desktop",
    "браузер",
    "browser",
    "приложение",
    "программа",
    "программу",
];
/// «В новой вкладке»: какая она.
const NEW_TAB: &[&str] = &["новой", "отдельной", "другой", "соседней"];

/// Номер из слов («второй», «номер 3», «2-й»): номер и сколько слов он занял.
fn ordinal(words: &[&str]) -> Option<(usize, usize, u8)> {
    for (i, w) in words.iter().enumerate() {
        if let Some(&(_, n)) = ORDINALS.iter().find(|(o, _)| is_in(w, &[o])) {
            return Some((i, 1, n));
        }
        let digits = w.trim_end_matches(|c: char| !c.is_ascii_digit());
        if !digits.is_empty()
            && digits.len() < w.len()
            && let Some(n) = number_token(digits).and_then(|n| u8::try_from(n).ok())
            && (1..=20).contains(&n)
        {
            return Some((i, 1, n));
        }
        if is_in(w, &["номер"])
            && let Some(n) = words
                .get(i + 1)
                .and_then(|x| number_token(x))
                .and_then(|n| u8::try_from(n).ok())
            && (1..=20).contains(&n)
        {
            return Some((i, 2, n));
        }
    }
    None
}

/// Хост сайта из таблицы: `https://www.youtube.com/` → `youtube.com`.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let host = rest.split('/').next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Сказано, где или как открыть, а не что: «в хроме», «на ноутбуке», «без звука», «слева», «рецепты
/// в новом окне». Без предлога те же слова бывают названием: «озон мониторы».
fn names_place(tail: &[&str]) -> bool {
    let at = |w: &str| is_in(w, &["в", "во", "на"]);
    tail.first().is_some_and(|w| at(w) || is_in(w, &["без"]))
        || tail.iter().enumerate().any(|(i, w)| {
            // Между предлогом и местом до двух слов: «в той же вкладке».
            is_in(w, BESIDE)
                || (at(w)
                    && tail[i + 1..]
                        .iter()
                        .take(3)
                        .any(|n| has_stem(n, PLACE_STEMS)))
        })
}

/// «Новой вкладке», «отдельной вкладке».
pub(super) fn is_new_tab(which: &str, tab: &str) -> bool {
    is_in(which, NEW_TAB) && is_in(tab, TAB_WORDS)
}

/// Сказано ли где-нибудь «в новой вкладке».
pub(super) fn names_new_tab(body: &str) -> bool {
    let words: Vec<&str> = body.split_whitespace().map(trim_edges).collect();
    words
        .windows(3)
        .any(|w| is_in(w[0], PREPS) && is_new_tab(w[1], w[2]))
}

/// Место, куда открывают: «экране», «окне».
pub(super) fn is_place(word: &str) -> bool {
    has_stem(word, PLACE_STEMS)
}

/// «Ютуб в новой вкладке», «в новой вкладке ютуб»: что там открыть. `None`: о новой вкладке речи нет.
pub(super) fn beside_new_tab(body: &str) -> Option<String> {
    let (words, n) = split_words::<10>(body)?;
    let words = &words[..n];
    let at = words
        .windows(3)
        .position(|w| is_in(w[0], PREPS) && is_new_tab(w[1], w[2]))?;
    let mut named = without_manner(&[&words[..at], &words[at + 3..]].concat());
    named.retain(|w| !is_in(w, SITE_FILL) && !is_in(w, &["браузера"]));
    Some(join(&named))
}

/// «Назад к результатам»: `head` — первое слово, `rest` — остаток.
pub(super) fn back_to_results(head: &str, rest: &str) -> bool {
    if !is_in(head, BACK_WORDS) {
        return false;
    }
    if is_go_back(head) && is_in(rest, &["назад", "обратно"]) {
        return true;
    }
    let Some((words, n)) = split_words::<5>(rest) else {
        return false;
    };
    let words = &words[..n];
    words.iter().any(|w| is_in(w, LIST_WORDS))
        && words
            .iter()
            .all(|w| is_in(w, LIST_WORDS) || is_in(w, BACK_FILL))
}

/// Слово «вернись» во всех его видах.
pub(in crate::parser) fn is_go_back(word: &str) -> bool {
    is_in(word, GO_BACK)
}

impl Parser {
    /// Фразы про результаты поиска и известные страницы после «открой». Вторая часть — самое
    /// слабое сходство слов внутри (названия сайтов узнаются по звучанию).
    pub(super) fn result_phrase(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        let (words, n) = split_words::<10>(body)?;
        let words = &words[..n];
        if let Some(pick) = Self::numbered(words) {
            return Some((ActionKind::OpenResult { pick }, 1.0));
        }
        self.that_from(words)
            .or_else(|| self.visited_phrase(words))
            .map(|(pick, score)| (ActionKind::OpenResult { pick }, score))
    }

    /// «Второй результат», «первое видео», «номер три».
    fn numbered(words: &[&str]) -> Option<ResultPick> {
        let (at, len, n) = ordinal(words)?;
        let rest: Vec<&&str> = words
            .iter()
            .enumerate()
            .filter(|(i, _)| *i < at || *i >= at + len)
            .map(|(_, w)| w)
            .collect();
        let video = rest.iter().any(|w| is_in(w, VIDEO_NOUNS));
        let noun = video || rest.iter().any(|w| is_in(w, RESULT_NOUNS));
        let clean = rest
            .iter()
            .all(|w| is_in(w, FILL) || is_in(w, RESULT_NOUNS) || is_in(w, VIDEO_NOUNS));
        (noun && clean).then_some(if video {
            ResultPick::NthVideo(n)
        } else {
            ResultPick::Nth(n)
        })
    }

    /// Слова сайта: из таблицы хост, иначе слова как сказаны. Сходство по звучанию.
    fn site_words(&mut self, tail: &[&str]) -> Option<(String, f32)> {
        let first = tail.first()?;
        let rest = &tail[1..];
        let (host, score) = match Self::world_lookup(&mut self.world.sites, &[first]) {
            Some((i, score)) => (host_of(SITES.get(i)?.url).to_owned(), score),
            None => ((*first).to_owned(), 1.0),
        };
        let mut text = host;
        for w in rest {
            text.push(' ');
            text.push_str(w);
        }
        Some((text, score))
    }

    /// «Тот, что с википедии», «результат с хабра».
    fn that_from(&mut self, words: &[&str]) -> Option<(ResultPick, f32)> {
        let p = words.iter().position(|w| is_in(w, FROM))?;
        let (head, tail) = (&words[..p], &words[p + 1..]);
        if head.is_empty() || tail.is_empty() || tail.len() > 3 {
            return None;
        }
        let demo = head.iter().any(|w| is_in(w, DEMO));
        let noun = head
            .iter()
            .any(|w| is_in(w, &RESULT_NOUNS[..4]) || is_in(w, VIDEO_NOUNS));
        let clean = head.iter().all(|w| {
            is_in(w, DEMO)
                || is_in(w, GLUE)
                || is_in(w, &RESULT_NOUNS[..4])
                || is_in(w, VIDEO_NOUNS)
        });
        if !(demo || noun) || !clean {
            return None;
        }
        let (text, score) = self.site_words(tail)?;
        Some((ResultPick::Words(Target::new(&text)), score))
    }

    /// «Ту статью про rust с хабра», «ютуб настройки»: страница из истории посещённых.
    fn visited_phrase(&mut self, words: &[&str]) -> Option<(ResultPick, f32)> {
        // «Ютуб и телеграм»: дальше ещё одна цель, а не название страницы.
        if words.len() < 2 || names_place(&words[1..]) || is_connector(words[1]) {
            return None;
        }
        if is_in(words[0], DEMO) {
            return self.remembered(words);
        }
        // Название сайта и слова страницы: «ютуб настройки».
        let (_, score) = Self::world_lookup(&mut self.world.sites, &[words[0]])?;
        let mut topic = without_manner(&words[1..]);
        topic.retain(|w| !is_in(w, SITE_FILL));
        if topic.is_empty()
            || topic.len() > 4
            || is_in(topic[0], PROGRAM_MARKS)
            // «Яндекс карты»: это сам сайт, а не его страница.
            || known_site_url(&words.join(" ")).is_some()
            || self.is_program(words)
        {
            return None;
        }
        let (mut text, _) = self.site_words(&words[..1])?;
        for w in topic {
            text.push(' ');
            text.push_str(w);
        }
        Some((ResultPick::Visited(Target::new(&text)), score))
    }

    /// Так целиком называется программа из каталога: её откроет разбор по звучанию.
    fn is_program(&mut self, words: &[&str]) -> bool {
        words.len() <= MAX_TARGET_WORDS
            && matches!(self.lexicon.lookup(words),
                Lookup::Found(m) if m.start == 0 && m.words_used == words.len())
    }

    /// «Ту статью про rust с хабра»: указание, существительное, тема и сайт.
    fn remembered(&mut self, words: &[&str]) -> Option<(ResultPick, f32)> {
        let mut i = 1;
        while words
            .get(i)
            .is_some_and(|w| is_in(w, &["самую", "же", "самый"]))
        {
            i += 1;
        }
        if !words.get(i).is_some_and(|w| is_in(w, PAGE_NOUNS)) {
            return None;
        }
        let rest = &words[i + 1..];
        // Сайт в конце: «… с хабра».
        let from = rest.iter().rposition(|w| is_in(w, FROM));
        let (topic, site) = match from {
            Some(p) if p + 1 < rest.len() => (&rest[..p], Some(&rest[p + 1..])),
            _ => (rest, None),
        };
        let topic: Vec<&str> = match topic.split_first() {
            Some((first, more)) if is_in(first, ABOUT) => more.to_vec(),
            Some(_) if site.is_none() => return None,
            Some((_, _)) | None => topic.to_vec(),
        };
        if topic.is_empty() && site.is_none() {
            return None;
        }
        let (mut text, score) = match site {
            Some(s) => self.site_words(s)?,
            None => (String::new(), 1.0),
        };
        for w in topic {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(w);
        }
        Some((ResultPick::Visited(Target::new(&text)), score))
    }
}
