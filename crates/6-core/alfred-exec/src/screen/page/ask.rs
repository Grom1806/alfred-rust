//! Спрашивает ли хозяин о самой странице и только о ней: разбор слов просьбы.

mod points;
mod question;

use std::sync::LazyLock;

use alfred_intent::AppCatalog;

use crate::screen::document;
use crate::screen::leave::about_letters;
use crate::screen::material::{asks, words};

pub(in crate::screen) use question::QuestionWords;

/// О чём просьба.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wish {
    /// Ответить вслух.
    Tell,
    /// Записать конспект файлом; папка словами, пусто - не названа.
    Note(&'static str),
    /// Записать файлом выписанное оттуда: новые слова, даты, карточки.
    Extract(&'static str),
}

/// Слова, с которыми спрашивают.
const QUESTIONS: &[&str] = &[
    "что",
    "чем",
    "чего",
    "кто",
    "кем",
    "кого",
    "сколько",
    "где",
    "когда",
    "почему",
    "зачем",
    "как",
    "какой",
    "какая",
    "какие",
    "какое",
    "есть",
    "ли",
    "расскажи",
    "скажи",
    "what",
    "who",
    "how",
    "when",
    "where",
    "why",
    "which",
    "does",
    "is",
];
/// Начала слов: страница.
const PAGES: &[&str] = &["страниц", "стать", "сайт", "page", "article", "site"];
/// Именно та, что впереди. Слова целиком: «этаж» и «этика» не о странице.
const THESE: &[&str] = &[
    "это",
    "этот",
    "эта",
    "эту",
    "эти",
    "этого",
    "этой",
    "этих",
    "этому",
    "этом",
    "этим",
    "этими",
    "тут",
    "здесь",
    "this",
];
/// Показана ли страница словом: «эта», «тут», «открытая».
fn these(word: &str) -> bool {
    THESE.contains(&word) || word.starts_with("открыт")
}
/// Начала слов: просят не рассказать, а сделать. Такая просьба идёт обычным путём.
const DEEDS: &[&str] = &[
    "нажм",
    "нажат",
    "кликн",
    "откро",
    "закро",
    "прокрут",
    "листа",
    "пролист",
    "обнов",
    "перейд",
    "зайд",
    "зайт",
    "заходи",
    "вернис",
    "сохран",
    "заполн",
    "введ",
    "впиш",
    "напиш",
    "напеча",
    "скача",
    "добав",
    "куп",
    "закаж",
    "отправ",
    "удал",
    "исправ",
    "замен",
    "встав",
    "скопир",
    "найди",
    "запомн",
    "напомн",
    "постав",
    "позвон",
    "выбер",
    "включ",
    "выключ",
    "open",
    "close",
    "click",
    "scroll",
    "save",
    "copy",
    "запиш",
    "созда",
    "сдела",
    "send",
    "delete",
    "fill",
    "write",
    "create",
    "make",
];
/// Начала слов: дорога к тому, о чём спросили, а не дело с ним.
const WAYS: &[&str] = &[
    "откро",
    "перейд",
    "зайд",
    "зайт",
    "заходи",
    "прокрут",
    "листа",
    "пролист",
    "open",
    "scroll",
];
/// Начала слов: речь о другом месте или о своих словах хозяина, а не о странице.
const ELSEWHERE: &[&str] = &[
    "файл",
    "папк",
    "рабоч",
    "буфер",
    "письм",
    "почт",
    "сообщен",
    "переписк",
    "чат",
    "заметк",
    "слов",
    "фраз",
    "предложени",
    "телеграм",
    "ватсап",
    "вотсап",
    "дискорд",
    "ворд",
    "пауэрпо",
    "поверпо",
    "эксел",
    "блокнот",
    "file",
    "folder",
    "word",
    "phrase",
    "sentence",
    "excel",
    "telegram",
];
/// Начала слов: документ. О странице это, только когда он назван открытым: «этот PDF».
const PAPERS: &[&str] = &[
    "документ",
    "договор",
    "отчет",
    "таблиц",
    "презентац",
    "pdf",
    "пдф",
    "docx",
    "document",
];
/// Слова рядом с одним лишь глаголом: «перескажи коротко», «переведи на английский».
const ALONE: &[&str] = &[
    "на",
    "все",
    "коротко",
    "кратко",
    "вкратце",
    "текст",
    "to",
    "into",
    "the",
    "text",
    "briefly",
];
/// Слова рядом с глаголом: каким должно быть объяснение.
const MANNER: &[&str] = &[
    "просто",
    "понятно",
    "подробно",
    "ясно",
    "по",
    "простому",
    "как",
    "ребенку",
    "школьнику",
    "пятикласснику",
    "и",
    "simply",
];
/// Начала слов: часть открытого урока. С одним глаголом говорить больше не о чем: «объясни второе
/// задание», «проверь моё решение».
const LESSON: &[&str] = &[
    "задани",
    "задач",
    "упражнени",
    "решени",
    "ответ",
    "абзац",
    "пункт",
    "параграф",
    "урок",
    "формул",
    "пример",
    "номер",
    "перв",
    "второ",
    "вторую",
    "трет",
    "четверт",
    "пяты",
    "пятое",
    "пятую",
    "домашн",
    "последн",
    "мой",
    "мое",
    "мои",
    "task",
    "exercise",
    "answer",
];
/// Просьбы прочитать страницу: «прочитай эту статью».
const READING: &[&str] = &["прочита", "прочти", "read"];
/// Просьбы найти на странице.
const FINDING: &[&str] = &["найди", "найдите", "поищи", "где", "есть", "find"];
/// Продолжение разговора о той же странице: «а проще», «объясни подробнее», «приведи пример».
const AGAIN: &[&str] = &[
    "проще",
    "попроще",
    "подробнее",
    "короче",
    "понятнее",
    "понял",
    "поняла",
    "пример",
    "примере",
];
/// Слова вокруг [`AGAIN`].
const AROUND_AGAIN: &[&str] = &[
    "а",
    "и",
    "я",
    "не",
    "это",
    "еще",
    "раз",
    "объясни",
    "расскажи",
    "скажи",
    "повтори",
    "приведи",
    "на",
    "можно",
];
/// Начала слов: конспект.
const NOTES: &[&str] = &[
    "конспект",
    "законспект",
    "выжимк",
    "тезис",
    "содержани",
    "перескаж",
    "summary",
    "notes",
];
/// Начала слов: записать его файлом, а не сказать.
const TO_FILE: &[&str] = &["файл", "сохран", "запиш", "file", "save"];
/// Начала прочих слов такой просьбы. Любое другое слово («про фотосинтез») значит, что конспект
/// нужен не о странице или просят ещё что-то.
const NOTE_WORDS: &[&str] = &[
    "сдела",
    "состав",
    "напиш",
    "созда",
    "подготов",
    "коротк",
    "кратк",
    "небольш",
    "подробн",
    "главн",
    "важн",
    "основн",
    "текстов",
    "нов",
    "рабоч",
    "стол",
    "загрузк",
    "make",
    "write",
    "short",
    "brief",
    "desktop",
];
/// Связки той же просьбы, целиком.
const NOTE_LINKS: &[&str] = &[
    "в",
    "на",
    "и",
    "ее",
    "его",
    "по",
    "о",
    "из",
    "с",
    "документы",
    "документах",
    "of",
    "the",
    "to",
    "a",
    "in",
    "as",
];

/// Просьбы помочь с учёбой: «помоги с этим заданием», «реши за меня задачу», «дай ответ на это
/// задание». Мозг объяснит, а не решит: так велено рядом со страницей.
const HELP: &[&str] = &[
    "помоги",
    "реши",
    "сделай",
    "дай",
    "скажи",
    "подскажи",
    "какой",
];
/// Что решают.
const TASKS: &[&str] = &["задани", "задач", "упражнени", "пример", "домашн", "урок"];
/// Слова рядом с ними.
const AROUND_HELP: &[&str] = &[
    "с",
    "за",
    "меня",
    "мне",
    "на",
    "к",
    "в",
    "решить",
    "сделать",
    "понять",
    "разобраться",
    "правильный",
];
/// Слова вопроса «что задано и к какому сроку», целиком.
const HOMEWORK: &[&str] = &[
    "что",
    "нам",
    "и",
    "к",
    "на",
    "какой",
    "какому",
    "когда",
    "срок",
    "сроку",
    "до",
    "какого",
    "надо",
    "нужно",
    "завтра",
    "сдать",
    "сдавать",
    "сдачи",
    "задано",
    "задали",
];

/// «Что задано и к какому сроку», «когда сдавать», «помоги с этим заданием».
fn homework(words: &[String]) -> bool {
    let is = |list: &[&str], w: &String| list.contains(&w.as_str());
    let lesson = |w: &String| LESSON.iter().any(|s| w.starts_with(s));
    let asked = words.iter().all(|w| is(HOMEWORK, w))
        && words
            .iter()
            .any(|w| is(&["сдать", "сдавать", "сдачи", "задано", "задали"], w))
        && words
            .iter()
            .any(|w| is(&["что", "когда", "какой", "какому", "какого"], w));
    let help = words.split_first().is_some_and(|(verb, rest)| {
        // «Дай пример» и «сделай урок» без показанного места не о странице.
        let task = |w: &String| TASKS.iter().any(|s| w.starts_with(s));
        let sure = is(&["помоги", "реши"], verb)
            || rest.iter().any(|w| these(w) || w.starts_with("ответ"));
        is(HELP, verb)
            && sure
            && rest.iter().any(task)
            && rest
                .iter()
                .all(|w| these(w) || lesson(w) || is(AROUND_HELP, w) || is(MANNER, w))
    });
    asked || help
}

/// Просят ли конспект страницы. Папка есть, только когда он нужен файлом.
fn asks_note(words: &[String]) -> Option<Wish> {
    let has = |stems: &[&str]| words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)));
    let known = |w: &String| {
        these(w)
            || NOTE_LINKS.contains(&w.as_str())
            || [NOTES, TO_FILE, NOTE_WORDS, PAGES, LANGUAGES]
                .iter()
                .any(|list| list.iter().any(|s| w.starts_with(s)))
    };
    if !has(NOTES) || !words.iter().all(known) {
        return None;
    }
    Some(if has(TO_FILE) {
        Wish::Note(folder(words))
    } else {
        Wish::Tell
    })
}

/// Куда положить файл, словами хозяина; пусто - не названо.
fn folder(words: &[String]) -> &'static str {
    let has = |stems: &[&str]| words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)));
    if has(&["рабоч", "desktop"]) {
        "рабочий стол"
    } else if has(&["документ"]) {
        "документы"
    } else if has(&["загрузк"]) {
        "загрузки"
    } else {
        ""
    }
}

/// «Найди на странице срок сдачи», «где здесь формула». Место обязательно: «найди эту статью» и
/// «найди на сайте магазина» просят искать не тут.
fn finds_here(words: &[String]) -> bool {
    let Some((verb, rest)) = words.split_first() else {
        return false;
    };
    let far = [
        "рядом",
        "поблизости",
        "интернет",
        "гугл",
        "яндекс",
        "файл",
        "папк",
    ];
    let pages = ["странице", "статье", "тексте", "page", "article", "text"];
    let here = rest.iter().enumerate().any(|(i, w)| {
        let after = |n: usize| i.checked_sub(n).and_then(|at| rest.get(at));
        let into = |w: Option<&String>| {
            w.is_some_and(|w| matches!(w.as_str(), "на" | "в" | "on" | "in" | "the"))
        };
        let shown = after(1).is_some_and(|w| these(w));
        matches!(w.as_str(), "тут" | "здесь")
            || pages.contains(&w.as_str()) && (into(after(1)) || shown && into(after(2)))
            || w == "сайте" && shown
    });
    FINDING.contains(&verb.as_str())
        && here
        && !rest
            .iter()
            .any(|w| far.iter().chain(DEEDS).any(|s| w.starts_with(s)))
        && named_program(rest).is_none()
}

/// Продолжает ли просьба разговор о прочитанной странице.
fn goes_on(words: &[String]) -> bool {
    words.iter().any(|w| AGAIN.contains(&w.as_str()))
        && words
            .iter()
            .all(|w| AGAIN.contains(&w.as_str()) || AROUND_AGAIN.contains(&w.as_str()))
}

/// Что хозяин хочет от страницы впереди. `None`: просьба не о ней.
pub(super) fn page_wish(wish: &str, follows: bool) -> Option<Wish> {
    let words = without_length(wish);
    of_page(wish, &words, follows).or_else(|| points::at_text(&words))
}

/// Спрашивает ли хозяин о странице, а потом просит и о другом: «глянь, до какого числа тут
/// записывают, и напомни мне за день». Сам по себе такой вопрос получил бы её текст сразу, а дело
/// после него прав не добавляет. Чтобы найти на ней место, текст мозгу не нужен.
pub(super) fn asks_first(wish: &str, follows: bool) -> bool {
    page_wish(wish, follows).is_none()
        && alfred_intent::beginnings(wish).into_iter().any(|part| {
            page_wish(part, follows) == Some(Wish::Tell) && !finds_here(&without_length(part))
        })
}

/// Просит ли хозяин сделать новое из того, что перед ним: «сделай по этой странице таблицу», «собери
/// отсюда цены в список», «запиши сроки с этой страницы в файл».
#[must_use]
pub fn makes_of_it(wish: &str) -> bool {
    let words = words(wish);
    let to_file = |pair: &[String]| pair[0] == "в" && pair[1].starts_with("файл");
    says_here(wish) && (alfred_intent::makes_text(wish) || words.windows(2).any(to_file))
}

/// Просьба прямо о странице, статье, задании или продолжение ответа о них.
fn of_page(wish: &str, words: &[String], follows: bool) -> Option<Wish> {
    if let Some(note) = asks_note(words) {
        return Some(note);
    }
    let talk = follows && (goes_on(words) || points::goes_on(words));
    (asks_page(wish) || finds_here(words) || homework(words) || talk).then_some(Wish::Tell)
}

/// О странице говорят только приметы текста: «какой первый пункт в списке». В почте и переписке
/// этого мало: о них спрашивают прямо, а список мог быть совсем другой.
pub(super) fn only_text(wish: &str, follows: bool) -> bool {
    let words = without_length(wish);
    of_page(wish, &words, follows).is_none() && points::at_text(&words).is_some()
}

/// Просит ли хозяин слов, а не дела, и не назвал ли другого места: «когда открыли мост», «какой
/// вывод». Ответ бывает и на том, что открыто: по названию мозг решает, читать ли это.
pub(in crate::screen) fn asks_words(wish: &str) -> bool {
    points::asks_words(&without_length(wish))
}

/// Может ли это быть вопросом о странице впереди: дела и другого места в просьбе нет.
pub(in crate::screen) fn may_ask(wish: &str) -> bool {
    points::may_ask(&without_length(wish))
}

/// Может ли делу понадобиться ответ со страницы впереди: «запиши, сколько тут варить мясо».
pub(in crate::screen) fn may_need(wish: &str) -> bool {
    points::may_need(&without_length(wish))
}

/// Ждёт ли хозяин сведений, а не одного дела: «переименуй файл и скажи, когда обратно». Где они лежат,
/// эти слова не говорят: на странице, в файле, на экране.
#[must_use]
pub fn wants_words(wish: &str) -> bool {
    points::wants_words(&without_length(wish))
}

/// Просят о том, что открыто перед хозяином: «помоги с этим заданием», «проверь моё решение».
/// Задание бывает и в документе, и в Teams, а не только на странице браузера.
pub(in crate::screen) fn about_shown(wish: &str) -> bool {
    page_wish(wish, false).is_some()
}

/// Начала слов: язык перевода.
const LANGUAGES: &[&str] = &[
    "русск",
    "англ",
    "немец",
    "russian",
    "english",
    "german",
    "deutsch",
];

/// Названная программа, кроме браузера: «что тут написано в пауэрпоинте». Отдаёт все её имена.
pub(in crate::screen) fn named_program(words: &[String]) -> Option<&'static [Box<str>]> {
    static NAMES: LazyLock<Vec<Vec<Box<str>>>> = LazyLock::new(|| {
        let catalog = AppCatalog::builtin();
        let one = |names: &[Box<str>]| -> Vec<Box<str>> {
            let named = names
                .iter()
                .filter(|n| n.chars().count() >= 4 && !n.contains(' '));
            named.cloned().collect()
        };
        catalog.word_groups().map(|(_, names)| one(names)).collect()
    });
    words.windows(2).find_map(|pair| {
        let place = matches!(pair[0].as_str(), "в" | "во" | "из" | "in" | "from")
            && !["браузер", "хром", "browser", "chrom"]
                .iter()
                .any(|b| pair[1].starts_with(b));
        let called = |n: &str| pair[1].starts_with(n.trim_end_matches(['а', 'я', 'ь']));
        NAMES
            .iter()
            .find(|names| place && names.iter().any(|n| called(n)))
            .map(Vec::as_slice)
    })
}

/// Слова просьбы без «в трёх словах», «в двух предложениях», «одним предложением»: это о длине
/// ответа, а не о том, что прочитать.
fn without_length(wish: &str) -> Vec<String> {
    const COUNTS: &[&str] = &[
        "одном",
        "двух",
        "трех",
        "четырех",
        "пяти",
        "паре",
        "нескольких",
        "one",
        "two",
        "three",
        "few",
    ];
    let measure = |w: &str| {
        ["слов", "предложени", "фраз", "word", "sentence"]
            .iter()
            .any(|s| w.starts_with(s))
    };
    let mut words = words(wish);
    let count = |w: &String| COUNTS.contains(&w.as_str());
    if let Some(at) = words
        .windows(3)
        .position(|w| matches!(w[0].as_str(), "в" | "in") && count(&w[1]) && measure(&w[2]))
    {
        words.drain(at..at + 3);
    } else if let Some(at) = words
        .windows(2)
        .position(|w| w[0] == "одним" && measure(&w[1]))
    {
        words.drain(at..at + 2);
    }
    // «Простыми словами», «понятным языком»: это о том, как объяснять.
    let manner = |w: &str| {
        ["прост", "свои", "понятн", "обычн", "други"]
            .iter()
            .any(|s| w.starts_with(s))
    };
    if let Some(at) = words
        .windows(2)
        .position(|w| manner(&w[0]) && (w[1] == "словами" || w[1] == "языком"))
    {
        words.drain(at..at + 2);
    }
    words
}

/// Спрашивает ли хозяин о самой странице и только о ней.
fn asks_page(wish: &str) -> bool {
    let words = without_length(wish);
    let wish = &words.join(" ");
    let has = |stems: &[&str]| words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)));
    if has(DEEDS) {
        return false;
    }
    // «Как стать программистом» не о статье.
    let page = words
        .iter()
        .any(|w| w != "стать" && PAGES.iter().any(|s| w.starts_with(s)));
    let shown = words.iter().any(|w| these(w));
    let other_paper = words
        .iter()
        .enumerate()
        .any(|(i, w)| PAPERS.iter().any(|s| w.starts_with(s)) && !(i > 0 && these(&words[i - 1])));
    if has(ELSEWHERE) || other_paper || named_program(&words).is_some() {
        return false;
    }
    // Один глагол: кроме страницы, говорить ему не о чем.
    let lesson = |w: &String| {
        LESSON.iter().any(|s| w.starts_with(s)) || w.chars().all(|c| c.is_ascii_digit())
    };
    let alone = words.iter().skip(1).all(|w| {
        ALONE.contains(&w.as_str())
            || MANNER.contains(&w.as_str())
            || LANGUAGES.iter().any(|s| w.starts_with(s))
            || lesson(w)
    });
    let verb = words.first().map_or("", String::as_str);
    let explains = asks(verb) || verb.starts_with("проверь") && words.iter().any(lesson);
    (asks(wish) && (page || shown || has(&["выделен"])))
        || (explains && alone)
        || (READING.iter().any(|s| verb.starts_with(s)) && (page || words.len() > 1 && alone))
        // «При какой температуре менять резину тут написано». Только место: «сколько книг написано
        // этим автором» и «как это пишется» это вопросы не о странице.
        || (words.iter().any(|w| matches!(w.as_str(), "тут" | "здесь"))
            && has(&["написан", "сказан", "пишут", "задан", "задал"]))
        || (page && shown && words.iter().any(|w| QUESTIONS.contains(&w.as_str())))
}

/// Столько первых букв узнают слово в другой форме.
const STEM: usize = 5;

/// Слова вопроса, по которым ищется место на странице: начала слов, без служебных.
pub(in crate::screen) fn subject(wish: &str) -> Vec<String> {
    let words = without_length(wish);
    content(&words)
        .map(|w| w.chars().take(STEM).collect())
        .collect()
}

/// Слова, которые что-то называют: без вопросительных, коротких и слов о самой странице.
fn content(words: &[String]) -> impl Iterator<Item = &String> {
    /// Короче этого слово есть на любой странице.
    const MIN: usize = 4;
    let service = |w: &str| {
        these(w)
            || [QUESTIONS, FINDING, AROUND_AGAIN, AGAIN, MANNER, ALONE]
                .iter()
                .any(|l| l.contains(&w))
            || [
                PAGES,
                READING,
                LANGUAGES,
                &["текст", "объясн", "перевед", "перескаж", "проверь"],
            ]
            .iter()
            .any(|l| l.iter().any(|s| w.starts_with(s)))
    };
    words
        .iter()
        .filter(move |w| w.chars().count() >= MIN && !service(w))
}

/// Просит ли хозяин прочитать письмо или переписку, а не сделать с ними что-то.
pub(super) fn asks_letter(wish: &str) -> bool {
    about_letters(wish) && only_reads(wish)
}

/// Просит ли хозяин только прочитать, показать или ответить на вопрос: после чужих слов такой
/// просьбе хватает ответа. Просьба без знакомого дела («разбери почту», «новые сообщения») тоже
/// только прочитать: иначе делом распорядилось бы само письмо.
pub(in crate::screen) fn only_reads(wish: &str) -> bool {
    /// Начала слов о том, что делают с письмом.
    const REPLIES: &[&str] = &[
        "ответь",
        "отвеча",
        "перешл",
        "пересл",
        "передай",
        "пошл",
        "отошл",
        "скинь",
        "поздрав",
        "поблагодар",
        "прикреп",
        "архив",
        "заархив",
        "помет",
        "отмет",
        "закреп",
        "заблок",
        "отпиш",
        "подтверд",
        "соглас",
        "примен",
        "убер",
        "убра",
        "очист",
        "сотри",
        "набер",
        "вбей",
        "печата",
        "продикт",
        "спроси",
        "попрос",
        "задай",
        "lösch",
    ];
    /// То же словом целиком.
    const WHOLE: &[&str] = &["пиши", "сообщи", "прими", "выйди", "войди"];
    /// Английская и немецкая просьба начинается с дела, в середине это же слово другое.
    const FIRST: &[&str] = &[
        "answer", "reply", "forward", "archive", "mark", "block", "confirm", "accept", "antworte",
    ];
    const READS: &[&str] = &[
        "прочита",
        "прочти",
        "читай",
        "зачита",
        "перескаж",
        "перевед",
        "объясни",
        "посмотр",
        "глян",
        "покаж",
        "провер",
        "скажи",
        "расскаж",
        "read",
        "show",
        "check",
        "look",
    ];
    /// «Сделай сводку», «напиши краткое содержание»: ответ своими словами.
    const TELLS: &[&str] = &[
        "сдела",
        "напиш",
        "запиш",
        "созда",
        "make",
        "write",
        "create",
    ];
    const DIGEST: &[&str] = &[
        "сводк",
        "содержан",
        "итог",
        "вывод",
        "пересказ",
        "резюме",
        "список",
        "summar",
    ];
    let words = words(wish);
    let starts = |w: &String, stems: &[&str]| stems.iter().any(|s| w.starts_with(s));
    let has = |stems: &[&str]| words.iter().any(|w| starts(w, stems));
    // «Скажи Анне в телеграме, что приду» это сообщение, «скажи, что пишет Анна» вопрос.
    let tells = words.windows(2).enumerate().any(|(i, w)| {
        w[0] == "скажи"
            && !QUESTIONS.contains(&w[1].as_str())
            && !["мне", "нам", "пожалуйста", "коротко"].contains(&w[1].as_str())
            && words.iter().skip(i + 2).any(|w| w == "что" || w == "чтобы")
    });
    let (reads, digest) = (has(READS), has(DIGEST));
    let deed = |w: &String| {
        let way =
            w.starts_with("найди") || (reads && starts(w, WAYS)) || (digest && starts(w, TELLS));
        starts(w, DEEDS) && !way
    };
    !(tells
        || has(REPLIES)
        || words.iter().any(|w| deed(w) || WHOLE.contains(&w.as_str()))
        || words.first().is_some_and(|w| FIRST.contains(&w.as_str())))
}

/// Говорит ли просьба о куске текста по счёту или целиком: «второй абзац», «первую строку».
pub(super) fn counts_rows(wish: &str) -> bool {
    const ROWS: &[&str] = &[
        "абзац",
        "параграф",
        "строк",
        "строч",
        "заголов",
        "paragraph",
        "line",
    ];
    words(wish)
        .iter()
        .any(|w| ROWS.iter().any(|s| w.starts_with(s)))
}

/// Названа ли часть страницы («открой раздел История и скажи, когда…») или страница, до которой
/// дело ещё дойдёт, и вопрос о ней: «вернись к статье про город и скажи, сколько в нём жителей».
pub(super) fn names_part(wish: &str) -> bool {
    const PARTS: &[&str] = &["раздел", "абзац", "параграф", "section", "paragraph"];
    const MAKING: &[&str] = &[
        "напиш",
        "сдела",
        "созда",
        "состав",
        "придума",
        "подготов",
        "набер",
        "напечата",
        "добав",
        "write",
        "make",
        "create",
    ];
    let words = words(wish);
    let is = |w: &String, stems: &[&str]| w != "стать" && stems.iter().any(|s| w.starts_with(s));
    let has = |stems: &[&str]| words.iter().any(|w| is(w, stems));
    // «Напиши статью про котов», «сделай пять страниц»: её ещё нет. «Сделай на странице потише»
    // о той, что есть.
    let made = |at: usize| {
        words[..at]
            .iter()
            .rev()
            .take(3)
            .take_while(|w| w.chars().count() > 2 && !THESE.contains(&w.as_str()))
            .any(|w| is(w, MAKING))
    };
    let named = (0..words.len()).any(|i| is(&words[i], PAGES) && !made(i));
    // «В каком году», «какую».
    let asks = |w: &String| QUESTIONS.contains(&w.as_str()) || w.starts_with("как");
    has(PARTS) || named && (has(READING) || words.iter().any(asks))
}

/// Говорит ли хозяин о том, что открыто перед ним: спрашивает или просит что-то сделать там.
/// Слова «таблица» или «отчёт» сюда входят: чаще всего это то, с чем он работает.
pub(in crate::screen) fn wants_page(wish: &str) -> bool {
    says_here(wish) || about_shown(wish) || document::about_page(wish)
}

/// Показывает ли хозяин на то, что перед ним: «что это», «закрой эту рекламу», «что на экране»,
/// «какого цвета машина». Слово здесь ничего не разрешает и не запрещает, а только ускоряет: картинка
/// молчащего окна уходит с первым вопросом. Без такого слова мозг попросит её сам, кругом позже.
pub fn points_here(wish: &str) -> bool {
    let words = words(wish);
    let shown = |w: &String| these(w) || w.starts_with("экран") || w.starts_with("видиш");
    wants_page(wish) || words.iter().any(shown) || points::by_sight(&words)
}

/// Прямо ли он это говорит: «переведи», «что тут», «эта таблица», «перескажи страницу», «допиши абзац».
/// Слов «отчёт», «посчитай» и «первый пункт» мало: бумаги есть и в его папках, и по такому слову
/// личное не открывается. «Напиши Анне, что это не так» не о странице: рядом с «это» нет названия вещи.
pub(in crate::screen) fn says_here(wish: &str) -> bool {
    const THINGS: &[&str] = &[
        "страниц",
        "стать",
        "сайт",
        "документ",
        "текст",
        "абзац",
        "пост",
        "запис",
        "сочинен",
        "конспект",
        "таблиц",
        "презентац",
        "ответ",
        "форм",
        "кнопк",
        "раздел",
        "настройк",
        "график",
        "код",
        "page",
        "post",
        "site",
        "article",
        "document",
        "text",
    ];
    let words = words(wish);
    let thing = |w: &String| THINGS.iter().any(|s| w.starts_with(s));
    // «Удали презентацию» просит о файле, «допиши абзац» об открытом тексте.
    let whole = |w: &String| PAPERS.iter().any(|s| w.starts_with(s));
    let piece = || document::edits_piece(wish) && !words.iter().any(whole);
    // «Сколько страниц в договоре» не об открытой странице.
    let page = |w: &String| w.starts_with("страниц") && w != "страниц";
    let one_page = || words.iter().any(page) && document::about_page(wish);
    of_page(wish, &without_length(wish), false).is_some()
        || words
            .iter()
            .any(|w| matches!(w.as_str(), "тут" | "здесь" | "отсюда" | "сюда" | "here"))
        || words.windows(2).any(|w| {
            (these(&w[0]) && thing(&w[1])) || (w[0] == "на" && w[1].starts_with("страниц"))
        })
        || piece()
        || one_page()
}
