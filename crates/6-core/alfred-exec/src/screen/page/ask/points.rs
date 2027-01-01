//! На что показывает просьба об учёбе: «что значит это слово», «вопросы по тексту», «где у меня
//! ошибка», «а когда его построили».
//!
//! Здесь не список фраз, а приметы: указание рядом с тем, что читают; место в конце; свой ответ;
//! вопрос об одном смысле. 24.12 из ста двадцати таких просьб больше половины мозг делал, не видя
//! текста, а в документе не мог его и попросить.

use super::{
    DEEDS, ELSEWHERE, LANGUAGES, MANNER, PAGES, PAPERS, QUESTIONS, READING, THESE, TO_FILE, WAYS,
    Wish, folder, named_program, these,
};
use crate::screen::about_world::{costs, names_nothing};

/// Начала слов: то, что читают и решают. Рядом с «этот» это текст перед хозяином.
const TEXTS: &[&str] = &[
    "слов",
    "фраз",
    "предложени",
    "выражени",
    "строк",
    "строч",
    "абзац",
    "текст",
    "отрыв",
    "цитат",
    "формул",
    "термин",
    "поняти",
    "правил",
    "параграф",
    "пункт",
    "раздел",
    "урок",
    "задани",
    "задач",
    "упражнени",
    "пример",
    "вопрос",
    "уравнени",
    "стих",
    "определени",
    "word",
    "sentence",
    "phrase",
    "paragraph",
    "text",
    "passage",
    "question",
    "task",
    "exercise",
];
/// То же словом целиком: «температура» и «главный» о другом.
const TEXT_WORDS: &[&str] = &[
    "тема",
    "тему",
    "теме",
    "темы",
    "глава",
    "главу",
    "главе",
    "главы",
    "тест",
    "тесту",
    "тесте",
    "topic",
];
/// «По тексту», «из статьи», «в задании»: место, откуда брать ответ.
const PLACES: &[&str] = &[
    "тексту",
    "текста",
    "тексте",
    "статье",
    "статьи",
    "странице",
    "страницы",
    "отрывку",
    "отрывка",
    "отрывке",
    "абзацу",
    "абзаца",
    "абзаце",
    "заданию",
    "задания",
    "задании",
    "text",
    "page",
    "article",
];
/// Предлоги перед местом.
const FROM: &[&str] = &[
    "по", "из", "в", "на", "к", "from", "in", "on", "about", "the",
];
/// Начала слов: просят слов, а не дела.
const ASKING: &[&str] = &[
    "объясн",
    "поясн",
    "перевед",
    "перескаж",
    "расскаж",
    "подскаж",
    "растолк",
    "сократи",
    "состав",
    "придума",
    "выпиш",
    "сравни",
    "разбер",
    "разбей",
    "опиши",
    "назови",
    "перечисл",
    "посчита",
    "определи",
    "провер",
    "реши",
    "докаж",
    "помоги",
    "приведи",
    "задай",
    "дай",
    "ответь",
    "прочита",
    "прочти",
    "понима",
    "понял",
    "понятн",
    "непонят",
    "explain",
    "translat",
    "tell",
    "describe",
    "compare",
    "solve",
    "summar",
];
/// Начала слов: сделать новое. Вместе с [`PRODUCTS`] это ответ словами, иначе дело в программе.
const MAKING: &[&str] = &[
    "сдела",
    "напиш",
    "созда",
    "запиш",
    "make",
    "write",
    "create",
];
/// Начала слов: то, что мозг отдаёт словами.
const PRODUCTS: &[&str] = &[
    "вопрос",
    "карточ",
    "тест",
    "викторин",
    "шпаргал",
    "список",
    "списк",
    "план",
    "вывод",
    "резюме",
    "словар",
    "пересказ",
    "перевод",
    "синоним",
    "антоним",
    "пример",
    "предложени",
    "разбор",
    "объяснени",
    "слова",
    "даты",
    "термин",
    "question",
    "card",
    "quiz",
    "list",
];
/// Начала слов: дела с самим текстом, которых нет в [`DEEDS`].
const EDITS: &[&str] = &[
    "увелич",
    "уменьш",
    "подчеркн",
    "закрас",
    "убери",
    "верни",
    "сотри",
];
/// Начала слов: спрашивают о программе или о месте вокруг, а не о тексте.
const NOT_TEXT: &[&str] = &[
    "погод",
    "градус",
    "рядом",
    "поблизост",
    "недалек",
    "кафе",
    "магазин",
    "програм",
    "приложен",
    "кнопк",
    "ссылк",
    "меню",
    "вкладк",
    "окн",
    "звук",
    "громк",
    "weather",
    "nearby",
    "button",
];
/// Начала слов: спрашивают о том, что видно глазами, а не о тексте.
const SEEN: &[&str] = &[
    "происход",
    "нарисов",
    "изображ",
    "видно",
    "картин",
    "рисун",
    "фото",
    "видео",
    "цвет",
    "выгляд",
    "picture",
];
/// Начала слов: разговор ушёл от страницы.
const ANOTHER_TALK: &[&str] = &[
    "курс",
    "евро",
    "доллар",
    "рубл",
    "новост",
    "матч",
    "сегодня",
    "завтра",
    "вчера",
    "сейчас",
];
/// Начала слов: вопрос о смысле, строе и авторе текста.
const MEANING: &[&str] = &[
    "знач",
    "перевод",
    "перевед",
    "подразум",
    "относ",
    "автор",
    "мысл",
    "смысл",
    "вывод",
    "главн",
    "иде",
    "читает",
    "произнос",
    "артикл",
    "падеж",
    "склонени",
    "спряжени",
    "наклонени",
];
/// Слова вокруг них, целиком.
const AROUND_MEANING: &[&str] = &[
    "а",
    "и",
    "ли",
    "в",
    "во",
    "к",
    "на",
    "о",
    "об",
    "по",
    "из",
    "с",
    "у",
    "не",
    "все",
    "самое",
    "такое",
    "вообще",
    "еще",
    "раз",
    "там",
    "меня",
    "я",
    "он",
    "она",
    "можно",
    "нужно",
    "надо",
    "хотел",
    "хотела",
    "сказать",
    "сделать",
    "имеется",
    "имел",
    "имела",
    "виду",
    "написал",
    "вслух",
    "дальше",
    "целиком",
    "полностью",
    "сначала",
    "коротко",
    "текст",
    "текста",
];
/// Свой ответ хозяина: чей он.
const OWN: &[&str] = &[
    "мой",
    "мое",
    "моя",
    "мою",
    "мои",
    "моего",
    "моем",
    "моей",
    "моих",
    "меня",
];
/// Начала слов: что проверить.
const ANSWERS: &[&str] = &[
    "ответ",
    "вариант",
    "решени",
    "решил",
    "перевод",
    "перевел",
    "предложени",
    "сочинени",
    "эссе",
    "написал",
    "сделал",
    "заполнил",
    "посчитал",
    "задани",
    "текст",
];
/// Верно ли, целиком: «верни» о другом.
const RIGHT: &[&str] = &["верно", "верный", "верная", "верное", "верные", "неверно"];
/// Начала слов: верно ли.
const RIGHT_STEMS: &[&str] = &["правильн", "неправильн", "ошиб"];

/// Говорят ли о том, что видно глазами.
pub(super) fn by_sight(words: &[String]) -> bool {
    has(words, SEEN)
}

fn has(words: &[String], stems: &[&str]) -> bool {
    words.iter().any(|w| starts(w, stems))
}

fn starts(word: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| word.starts_with(s))
}

/// Слово вопроса: «какую», «куда», «чей» тоже.
fn question(word: &str) -> bool {
    QUESTIONS.contains(&word)
        || word.starts_with("как") && word != "какао"
        || matches!(
            word,
            "куда" | "откуда" | "чей" | "чья" | "чье" | "кому" | "чему" | "ком"
        )
}

/// Просят не ответить, а сделать. «Что нужно сделать» это вопрос, «сделай карточки» это слова.
fn orders(words: &[String]) -> bool {
    let asked = words.iter().any(|w| question(w));
    let product = has(words, PRODUCTS);
    words.iter().any(|w| {
        let deed =
            starts(w, DEEDS) || starts(w, EDITS) || matches!(w.as_str(), "выдели" | "выделить");
        let said = asked && (w.ends_with("ть") || w.ends_with("ти"));
        deed && !said && !(product && starts(w, MAKING))
    })
}

/// Названо другое место: файл, переписка, программа, чужой документ.
pub(super) fn far(words: &[String], to_file: bool) -> bool {
    const SAID: &[&str] = &["слов", "фраз", "предложени", "word", "phrase", "sentence"];
    let elsewhere = |w: &String| {
        starts(w, ELSEWHERE)
            && !starts(w, SAID)
            && !(to_file && starts(w, &["файл", "рабоч", "file"]))
    };
    let paper = |i: usize| starts(&words[i], PAPERS) && !(i > 0 && these(&words[i - 1]));
    words.iter().any(elsewhere)
        || !to_file && (0..words.len()).any(paper)
        || named_program(words).is_some()
}

/// Начала слов: какое по счёту.
const WHICH: &[&str] = &[
    "перв",
    "второ",
    "вторую",
    "вторым",
    "трет",
    "четверт",
    "пятый",
    "пятое",
    "пятую",
    "последн",
    "следующ",
    "предыдущ",
];

/// Число, срок, цена, сравнение, погода и само вопросительное слово есть на любой странице и не говорят,
/// что спросили о ней.
pub(super) fn is_weak(word: &str) -> bool {
    question(word)
        || names_nothing(word)
        || costs(word)
        || [WHICH, ANOTHER_TALK, NOT_TEXT, SEEN]
            .iter()
            .any(|of| starts(word, of))
        || !alfred_intent::numbers_said(word).is_empty()
        || alfred_intent::is_calendar(word)
        || alfred_intent::time_named(word)
        || alfred_intent::names_time(word)
}

/// «Это слово», «этот длинный текст», «первое предложение», «задачу номер три»: указание и то, что
/// читают, рядом.
fn shown_text(words: &[String]) -> bool {
    let text = |w: &String| {
        starts(w, TEXTS) || starts(w, PAGES) && w != "стать" || TEXT_WORDS.contains(&w.as_str())
    };
    (0..words.len()).any(|i| {
        let near = |n| i.checked_sub(n).map(|at| &words[at]);
        text(&words[i])
            && (near(1).is_some_and(|w| these(w) || starts(w, WHICH))
                || near(2).is_some_and(|w| these(w))
                || words.get(i + 1).is_some_and(|w| w == "номер"))
    })
}

/// «Составь вопросы по тексту»: место в конце, дальше только манера ответа или файл.
fn place_named(words: &[String]) -> bool {
    let tail = |w: &String| {
        MANNER.contains(&w.as_str())
            || AROUND_MEANING.contains(&w.as_str()) && !PLACES.contains(&w.as_str())
            || starts(w, &["коротк", "кратк", "подробн", "файл", "рабоч", "стол"])
    };
    let end = words.iter().rposition(|w| !tail(w)).unwrap_or(0);
    end > 0
        && PLACES.contains(&words[end].as_str())
        && (FROM.contains(&words[end - 1].as_str()) || these(&words[end - 1]))
}

/// «Какие здесь глаголы», «почему тут дательный падеж», «выпиши новые слова».
fn asks_here(words: &[String]) -> bool {
    let here = |w: &String| matches!(w.as_str(), "тут" | "здесь" | "отсюда" | "here");
    // «Выпиши рецепт» не говорит, откуда: впереди может стоять переписка, и она ушла бы целиком.
    let from_text = has(words, PRODUCTS) || has(words, TEXTS);
    has(words, &["выпиш"]) && from_text
        || words.iter().any(here) && (words.iter().any(|w| question(w)) || has(words, ASKING))
}

/// «Проверь мой перевод», «правильно ли я ответил», «где у меня ошибка»: и больше ни о чём.
fn own_answer(words: &[String]) -> bool {
    let right = |w: &String| starts(w, RIGHT_STEMS) || RIGHT.contains(&w.as_str());
    let known = |w: &String| {
        question(w)
            || these(w)
            || right(w)
            || starts(w, ANSWERS)
            || w.starts_with("провер")
            || OWN.contains(&w.as_str())
            || AROUND_MEANING.contains(&w.as_str())
            || w == "чем"
    };
    let own = words.iter().any(|w| OWN.contains(&w.as_str())) && has(words, ANSWERS);
    let asked = words
        .iter()
        .any(|w| question(w) || w == "это" || w.starts_with("провер"));
    asked && (own || words.iter().any(right)) && words.iter().all(known)
}

/// «Что это значит», «как это читается», «какая главная мысль», «прочитай вслух»: и больше ни о чём.
fn only_meaning(words: &[String]) -> bool {
    let about = |w: &String| starts(w, MEANING) || starts(w, READING);
    let known = |w: &String| {
        about(w)
            || question(w)
            || these(w)
            || AROUND_MEANING.contains(&w.as_str())
            || MANNER.contains(&w.as_str())
            || starts(w, LANGUAGES)
    };
    words.len() > 1 && words.iter().any(about) && words.iter().all(known)
}

/// Показывает ли просьба на текст перед хозяином, и хватит ли в ответ слов.
pub(super) fn at_text(words: &[String]) -> Option<Wish> {
    let to_file = (has(words, TO_FILE) || has(words, &["рабоч"]))
        && (has(words, PRODUCTS) || has(words, &["выпиш"]));
    let rest: Vec<String> = if to_file {
        // «Запиши … в файл», «сохрани список»: файл создаст код.
        let own = |w: &&String| !w.starts_with("сохран") && !w.starts_with("запиш");
        words.iter().filter(own).cloned().collect()
    } else {
        words.to_vec()
    };
    let shows = shown_text(words)
        || place_named(words)
        || asks_here(words)
        || own_answer(words)
        || only_meaning(words);
    let text = !has(words, NOT_TEXT) && !by_sight(words);
    let said = shows && text && !orders(&rest) && !far(words, to_file);
    let asks = words.iter().any(|w| question(w)) || has(words, ASKING) || has(words, PRODUCTS);
    match said && (asks || own_answer(words)) {
        false => None,
        true if to_file => Some(Wish::Extract(folder(words))),
        true => Some(Wish::Tell),
    }
}

/// Прошлый ответ был о странице, и вопрос о ней же: «а когда его построили», «сколько там жителей».
pub(super) fn goes_on(words: &[String]) -> bool {
    /// Слова, за которыми стоит уже сказанное.
    const SAME: &[&str] = &[
        "он",
        "она",
        "оно",
        "они",
        "его",
        "ее",
        "их",
        "ему",
        "ей",
        "им",
        "них",
        "нем",
        "ней",
        "нее",
        "него",
        "ними",
        "там",
        "тогда",
        "туда",
        "оттуда",
    ];
    let first = words.first().is_some_and(|w| w == "а" || w == "и");
    let same = |w: &String| SAME.contains(&w.as_str()) || THESE.contains(&w.as_str());
    (first || words.iter().any(same)) && only_words(words) && !has(words, ANOTHER_TALK)
}

/// Просят слов, а не дела, и другого места не назвали: ответ может лежать на странице или в документе
/// впереди. Нужен ли он, решит мозг по названию.
pub(super) fn asks_words(words: &[String]) -> bool {
    // «Зайди на гитхаб и скажи, о чём этот проект»: первое только дорога к ответу.
    let asked = words.iter().any(|w| question(w));
    let rest = words.iter().filter(|w| !starts(w, WAYS)).cloned();
    only_words(words) || asked && only_words(&rest.collect::<Vec<_>>())
}

/// Ни дела, ни другого места хозяин не назвал, а вопроса код не узнал: «почём билет для школьника»,
/// «в понедельник туда пустят». Спросить можно любыми словами, поэтому о странице ли это, решает мозг.
pub(super) fn may_ask(words: &[String]) -> bool {
    asks_words(words) || open_to_brain(words) && !orders(words) && !far(words, false)
}

/// Дело, для которого нужен ответ, а он бывает и на странице впереди: «запиши в файл, сколько нужно
/// говядины», «поставь таймер на столько, сколько это варить». 24.12 мозг просил текст открытого
/// рецепта и не получал: хозяин слышал встречный вопрос.
pub(super) fn may_need(words: &[String]) -> bool {
    wants_words(words) && orders(words) && open_to_brain(words)
}

/// Ждёт ли хозяин сведений, а не одного дела: «… и скажи, когда обратно».
pub(super) fn wants_words(words: &[String]) -> bool {
    words.iter().any(|w| question(w)) || has(words, ASKING)
}

/// Не закрыл ли хозяин страницу сам: «не подглядывай» закрывает её прямо, а «войди в аккаунт» и
/// «оплати счёт» обходятся без её текста.
pub(super) fn open_to_brain(words: &[String]) -> bool {
    const LOOKING: &[&str] = &["смотр", "чита", "подгляд", "подсматр", "look", "read"];
    const BUSINESS: &[&str] = &["войди", "войти", "залогин", "авториз", "оплат", "заплат"];
    let shut = words
        .windows(2)
        .any(|pair| matches!(&*pair[0], "не" | "not" | "dont") && starts(&pair[1], LOOKING));
    !words.is_empty() && !shut && !words.iter().any(|w| starts(w, BUSINESS))
}

/// То же, если до ответа ничего не надо ни открыть, ни пролистать.
fn only_words(words: &[String]) -> bool {
    // «Найди определение фотосинтеза»: искать можно и на открытой странице.
    let seeks = words.first().is_some_and(|w| w == "найди" || w == "поищи");
    let rest = &words[usize::from(seeks)..];
    (seeks || words.iter().any(|w| question(w)) || has(words, ASKING))
        && !orders(rest)
        && !far(words, false)
}
