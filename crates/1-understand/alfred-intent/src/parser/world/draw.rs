//! «Нарисуй …», «сделай инфографику …»: рисунок, который вставится в названную программу.

use alfred_domain::{ActionKind, AppId, Target};

use super::number_token;
use crate::normalize::{eq_fold, split_word, trim_edges};

/// Самая длинная тема рисунка, символов: дальше это уже не просьба, а чужой текст.
const MAX_TOPIC: usize = 300;

/// Вещь, по которой узнаётся программа, когда сама она не названа.
const PRESENTATION: &str = "презентаци";

/// Программы по основе слова: склонения и программы, которых каталог может не знать.
const SPOKEN: &[(&str, &[&str])] = &[
    ("paint", &["пейнт", "паинт", "paint", "mspaint"]),
    ("figma", &["фигм", "figma"]),
    ("illustrator", &["иллюстратор", "illustrator"]),
    ("inkscape", &["инкскейп", "inkscape"]),
    (
        "powerpoint",
        &["пауэрпоинт", "поверпоинт", "powerpoint", PRESENTATION],
    ),
    ("word", &["ворд", "word"]),
    ("excel", &["эксел", "excel"]),
    ("onenote", &["уаннот", "ваннот", "onenote"]),
    ("photoshop", &["фотошоп", "photoshop"]),
    ("gimp", &["гимп", "gimp"]),
    ("whatsapp", &["ватсап", "вотсап", "вацап", "whatsapp"]),
    ("canva", &["канв", "canva"]),
    ("penpot", &["пенпот", "penpot"]),
];

/// Основы слов того, что «делают» как рисунок: картинка, логотип, баннер… Любой падеж и число.
/// Слово вне этих классов не считается рисунком: фраза уходит мозгу, а не угадывается.
const MADE_STEMS: &[&str] = &[
    "картин",
    "рисун",
    "изображ",
    "инфографик",
    "логотип",
    "баннер",
    "постер",
    "плакат",
    "иллюстрац",
    "открытк",
    "афиш",
    "эмблем",
    "обложк",
    "миниатюр",
    "иконк",
    "аватар",
    "значок",
    "стикер",
    "коллаж",
    "эскиз",
    "набросок",
    "скетч",
];

/// Окончание существительного: пустое, с гласной или «-к-» («картинка», «картинками»); «картинг» и
/// «плакать» сюда не подходят.
fn noun_ending(end: &str) -> bool {
    end.chars()
        .next()
        .is_none_or(|c| "аеёиойуыэюяк".contains(c))
}

/// Слово начинается с одной из основ и дальше только окончание (до 4 букв).
pub(super) fn has_stem(word: &str, stems: &[&str]) -> bool {
    let w = trim_edges(word).to_lowercase().replace('ё', "е");
    stems.iter().any(|s| {
        let s = s.replace('ё', "е");
        w.strip_prefix(&s)
            .is_some_and(|end| end.chars().count() <= 4 && noun_ending(end))
    })
}

/// То же по-английски: мозг пересказывает просьбу и так.
const PICTURES_EN: &[&str] = &[
    "picture",
    "image",
    "illustration",
    "logo",
    "banner",
    "poster",
    "icon",
    "infographic",
    "drawing",
    "sketch",
    "photo",
    "sticker",
    "avatar",
    "emblem",
    "cover",
];

/// Части документа: таблицы, текста, презентации.
const DOCUMENT_STEMS: &[&str] = &[
    "таблиц",
    "колонк",
    "столбц",
    "столбец",
    "строк",
    "ячейк",
    "ячеек",
    "лист",
    "заголовк",
    "заголовок",
    "абзац",
    "документ",
    "презентаци",
    "слайд",
    "диаграмм",
    "формул",
];

/// То же по-английски.
const DOCUMENT_EN: &[&str] = &[
    "table",
    "column",
    "row",
    "cell",
    "sheet",
    "worksheet",
    "header",
    "heading",
    "paragraph",
    "document",
    "presentation",
    "slide",
    "chart",
    "formula",
];

fn english(word: &str, known: &[&str]) -> bool {
    let w = trim_edges(word).to_lowercase();
    known.contains(&w.strip_suffix('s').unwrap_or(&w))
}

/// Просят картинку: «нарисуй …», «логотип», «infographic about sleep».
#[must_use]
pub fn wants_picture(phrase: &str) -> bool {
    phrase
        .split_whitespace()
        .any(|w| is_draw_verb(w) || has_stem(w, MADE_STEMS) || english(w, PICTURES_EN))
}

/// Может ли фраза без слов о документе просить картинку: «нарисуй солнце», «вставь кота».
/// «Плата теперь пять тысяч» и «поставщик теперь другой» её не просят, поэтому слова целиком.
#[must_use]
pub fn may_want_picture(phrase: &str) -> bool {
    const PUTS: &[&str] = &[
        "добавь",
        "добавьте",
        "добавить",
        "вставь",
        "вставьте",
        "вставить",
        "помести",
        "поместите",
        "сделай",
        "сделайте",
        "поставь",
        "поставьте",
        "хочу",
        "хочется",
        "нужен",
        "нужна",
        "add",
        "insert",
        "put",
        "place",
        "want",
        "make",
    ];
    let puts = |w: &str| PUTS.contains(&trim_edges(w).to_lowercase().as_str());
    wants_picture(phrase) || phrase.split_whitespace().any(puts)
}

/// Просит ли хозяин обновить страницу: сама по себе эта клавиша стёрла бы набранное в форме.
#[must_use]
pub fn asks_refresh(phrase: &str) -> bool {
    phrase
        .split_whitespace()
        .any(|w| has_stem(w, &["обнови", "перезагрузи"]) || english(w, &["refresh", "reload"]))
}

/// Речь о частях документа: столбцах, строках, абзацах, слайдах.
#[must_use]
pub fn about_document(phrase: &str) -> bool {
    phrase
        .split_whitespace()
        .any(|w| has_stem(w, DOCUMENT_STEMS) || english(w, DOCUMENT_EN))
}

/// Речь о всей системе («текст в Windows», «шрифт на экране»), а не о документе впереди.
#[must_use]
pub fn about_whole_screen(phrase: &str) -> bool {
    phrase.split_whitespace().any(|w| {
        has_stem(
            w,
            &["экран", "систем", "интерфейс", "виндо", "windows", "везде"],
        )
    })
}

/// Сказано «запиши»: записать можно и в память, и на открытый лист; «запомни» — только память.
/// Решает первое из этих слов: «запомни: запишись к врачу» — в память.
#[must_use]
pub fn says_write_down(phrase: &str) -> bool {
    phrase
        .split_whitespace()
        .find(|w| has_stem(w, &["запиш", "запомн"]))
        .is_some_and(|w| has_stem(w, &["запиш"]))
}

/// Слова про уже существующее: «на этом скриншоте», «тут», «выше», «вокруг».
const CONTEXT_STEMS: &[&str] = &[
    "эт",
    "тут",
    "здесь",
    "выше",
    "ниже",
    "рядом",
    "поверх",
    "вокруг",
    "внутри",
    "скриншот",
    "экран",
    "страниц",
    "предыдущ",
    "прежн",
    "прошл",
    "такую",
    "такой",
    "такое",
    "так",
];

/// То, что не картина, а данные или структура: таблица, график, схема, формула.
const DATA_STEMS: &[&str] = &[
    "таблиц",
    "диаграмм",
    "схем",
    "формул",
    "уравнен",
    "график",
    "слайд",
    "чертеж",
    "чертёж",
];

/// Рисунок зависит от того, что уже есть на экране, или это не картина: код не гадает, решает мозг.
/// Просьба «нарисуй что-нибудь» сюда не относится: тему выберет сам рисующий ход.
/// `named_app`: программа названа, тогда таблицы и слайды понятны в ней.
fn needs_context(topic: &str, named_app: bool) -> bool {
    topic
        .split_whitespace()
        .any(|w| has_stem(w, CONTEXT_STEMS) || (!named_app && has_stem(w, DATA_STEMS)))
}

/// Слова, с которыми «таблица» без названной программы не обязательно новый лист Excel: она в
/// открытом окне, на сайте или в документе, в чужом сервисе. Такая фраза остаётся мозгу.
const NOT_A_NEW_SHEET: &[&str] = &[
    "открыт",
    "сайт",
    "страниц",
    "гугл",
    "google",
    "ноушн",
    "notion",
    "документ",
    "ворд",
    "word",
    "почт",
    "письм",
    "чат",
    "сообщен",
    "вкладк",
    "браузер",
    "слайд",
];

/// Слова на месте темы, которые кончаются как родительный падеж, но темой не бывают.
const NOT_A_TOPIC: &[&str] = &[
    // «таблицу три на четыре»: размер.
    "три",
    "пожалуйста",
    "сначала",
    "снова",
    "слева",
    "справа",
    "сперва",
    "иногда",
    "всегда",
    "туда",
    "сюда",
    "чтобы",
    "или",
    "если",
    "почти",
    "внутри",
    "его",
    "синей",
    "меня",
    "тебя",
    "себя",
    "сама",
    "слегка",
    "печати",
    "наглядности",
    "удобства",
    "красоты",
];

/// Свойства вида: «синего цвета», «другого размера» это правка готовой таблицы, а не тема.
const LOOKS: &[&str] = &[
    "цвета",
    "оттенка",
    "размера",
    "шрифта",
    "ширины",
    "высоты",
    "формата",
    "вида",
    "стиля",
];

/// Родительный множественного без окончания: «таблицу продаж».
const BARE_GENITIVE: &[&str] = &[
    "продаж",
    "дел",
    "задач",
    "цен",
    "стран",
    "встреч",
    "сумм",
    "групп",
    "книг",
    "смен",
    "ставок",
    "глаголов",
];

/// Слова правки готовой таблицы, которые не сравнительная степень на «-ее».
const CHANGE_WORDS: &[&str] = &[
    "шире",
    "пошире",
    "уже",
    "поуже",
    "выше",
    "повыше",
    "ниже",
    "пониже",
    "больше",
    "побольше",
    "меньше",
    "поменьше",
    "короче",
    "покороче",
    "проще",
    "попроще",
    "ярче",
    "поярче",
    "крупнее",
    "алфавиту",
    "снова",
    "заново",
    "опять",
];

/// После «таблицу» названа тема: существительное в родительном падеже («бюджета», «моих
/// расходов») или «для …». «Шире», «по алфавиту», «жирным шрифтом» это правка таблицы, что уже
/// открыта, а может, и не в Excel: такое решает мозг, который видит экран.
fn names_table_topic(after: &str) -> bool {
    let words: Vec<String> = after
        .split_whitespace()
        .map(|w| trim_edges(w).to_lowercase().replace('ё', "е"))
        .collect();
    let Some(first) = words.first() else {
        return false;
    };
    let changed = words.iter().any(|w| {
        CHANGE_WORDS.contains(&w.as_str()) || (w.chars().count() > 4 && w.ends_with("ее"))
    });
    // «в 1С», «в Airtable»: названа программа, которой код не знает.
    let elsewhere = words.windows(2).any(|p| {
        p[0] == "в"
            && p[1].chars().any(char::is_alphabetic)
            && p[1]
                .chars()
                .any(|c| c.is_ascii_alphabetic() || c.is_ascii_digit())
    });
    let looks = (words.iter().take(3)).any(|w| LOOKS.contains(&w.as_str()));
    if changed || elsewhere || looks {
        return false;
    }
    if first == "для" {
        return words
            .get(1)
            .is_some_and(|w| w.chars().count() > 3 && !NOT_A_TOPIC.contains(&w.as_str()));
    }
    let genitive = |w: &str| {
        w.chars().count() >= 3
            && !NOT_A_TOPIC.contains(&w)
            && !w.starts_with("по-")
            && !w.ends_with("ми")
            && (BARE_GENITIVE.contains(&w)
                || [
                    "а", "я", "ы", "и", "ов", "ев", "ей", "ий", "ок", "ек", "ого", "его", "ых",
                    "их",
                ]
                .iter()
                .any(|end| w.ends_with(end)))
    };
    genitive(first)
}

/// Слова обращения в начале темы: «мне котика», «нам», «ка».
fn strip_addressee(topic: &str) -> &str {
    let mut t = topic.trim();
    loop {
        let (first, rest) = split_word(t);
        let f = trim_edges(first).to_lowercase();
        if ["мне", "нам", "пожалуйста", "ещё", "еще", "ка"].contains(&f.as_str())
            && !rest.is_empty()
        {
            t = rest.trim_start();
        } else {
            return t;
        }
    }
}

/// Программа по известному названию в любом падеже: «в фигме», «поверпоинт».
pub(crate) fn spoken_app(phrase: &str) -> Option<AppId> {
    let joined: String = phrase
        .split_whitespace()
        .map(|w| trim_edges(w).to_lowercase())
        .collect();
    SPOKEN
        .iter()
        .find(|(_, stems)| {
            stems.iter().any(|s| {
                joined
                    .strip_prefix(s)
                    .is_some_and(|end| end.chars().count() <= 2)
            })
        })
        .and_then(|(id, _)| AppId::new(id))
}

/// Слово называет вещь, а не программу.
pub(crate) fn names_a_thing(word: &str) -> bool {
    trim_edges(word).to_lowercase().starts_with(PRESENTATION)
}

/// Слова «нарисуй».
pub(super) fn is_draw_verb(word: &str) -> bool {
    ["нарисуй", "нарисуйте", "нарисовать", "дорисуй", "изобрази"]
        .iter()
        .any(|v| eq_fold(trim_edges(word), v))
}

/// Как по словам хозяина найти программу (каталог и известные названия).
pub(super) type Resolve<'a> = dyn FnMut(&str) -> Option<AppId> + 'a;

/// Байтовые границы слов.
fn words(text: &str) -> Vec<(usize, usize)> {
    let base = text.as_ptr() as usize;
    text.split_whitespace()
        .map(|w| {
            let at = w.as_ptr() as usize - base;
            (at, at + w.len())
        })
        .collect()
}

fn is_in(word: &str) -> bool {
    eq_fold(trim_edges(word), "в") || eq_fold(trim_edges(word), "на")
}

/// «в <программа>» в начале: программа и остаток.
fn leading_app<'a>(text: &'a str, resolve: &mut Resolve<'_>) -> (Option<AppId>, &'a str) {
    let spans = words(text);
    if spans.len() > 1 && is_in(&text[spans[0].0..spans[0].1]) {
        for n in (1..=3.min(spans.len() - 1)).rev() {
            if let Some(app) = resolve(&text[spans[1].0..spans[n].1]) {
                return (Some(app), text[spans[n].1..].trim_start());
            }
        }
    }
    (None, text)
}

/// «… в <программа>» в конце: программа и начало.
fn trailing_app<'a>(text: &'a str, resolve: &mut Resolve<'_>) -> (Option<AppId>, &'a str) {
    let spans = words(text);
    for n in 1..=3 {
        let Some(at) = spans.len().checked_sub(n + 1) else {
            break;
        };
        if is_in(&text[spans[at].0..spans[at].1])
            && let Some(app) = resolve(&text[spans[at + 1].0..])
        {
            return (Some(app), text[..spans[at].0].trim_end());
        }
    }
    (None, text)
}

/// Программы, в которых Альфред строит настоящие объекты.
const OFFICE: [&str; 3] = ["powerpoint", "word", "excel"];

/// «баннер в фигме про скидки», «таблицу в экселе расходов»: программа сразу после того, что
/// делают. Вернуть её и тему без неё.
fn middle_app(topic: &str) -> Option<(AppId, String)> {
    let w: Vec<&str> = topic.split_whitespace().collect();
    let (at, app) = (1..=2).find_map(|i| {
        if !w.get(i).is_some_and(|x| is_in(x)) {
            return None;
        }
        let app = w.get(i + 1).and_then(|x| spoken_app(x))?;
        let native = app.as_str() == "figma" || OFFICE.contains(&app.as_str());
        // «в презентацию» — не название программы.
        let noun = w[i + 1].to_lowercase().starts_with("презентаци");
        (native && !noun).then_some((i, app))
    })?;
    Some((app, [&w[..at], &w[at + 2..]].concat().join(" ")))
}

/// Убрать «мышью», «мышкой», «от руки» с начала или конца. `true` — они были.
fn by_hand(text: &str) -> (bool, &str) {
    let spans = words(text);
    let word = |i: usize| trim_edges(&text[spans[i].0..spans[i].1]).to_lowercase();
    let n = spans.len();
    let mouse = |w: &str| w == "мышью" || w == "мышкой";
    if n > 1 && mouse(&word(0)) {
        return (true, &text[spans[1].0..]);
    }
    if n > 2 && word(0) == "от" && word(1) == "руки" {
        return (true, &text[spans[2].0..]);
    }
    if n > 1 && mouse(&word(n - 1)) && word(n - 2) != "с" {
        return (true, text[..spans[n - 1].0].trim_end());
    }
    if n > 2 && word(n - 2) == "от" && word(n - 1) == "руки" {
        return (true, text[..spans[n - 2].0].trim_end());
    }
    (false, text)
}

/// Остаток фразы после «нарисуй»: `[мышью] [в <программа>] <тема> [в <программа>]`.
pub(super) fn draw_of(rest: &str, resolve: &mut Resolve<'_>) -> Option<ActionKind> {
    draw_in(rest, resolve, None)
}

/// То же, но без названной программы берётся `fallback` (для «таблицу»: Excel).
fn draw_in(rest: &str, resolve: &mut Resolve<'_>, fallback: Option<&str>) -> Option<ActionKind> {
    let (hand_before, rest) = by_hand(rest.trim());
    let (mut app, mut topic) = leading_app(rest, resolve);
    if app.is_none() {
        (app, topic) = trailing_app(topic, resolve);
    }
    let middle;
    if app.is_none()
        && let Some((found, without)) = middle_app(topic)
    {
        middle = without;
        (app, topic) = (Some(found), &middle);
    }
    let (hand_after, topic) = by_hand(topic);
    let by_hand = hand_before || hand_after;
    if app.is_none()
        && !by_hand
        && let Some(name) = fallback
    {
        app = AppId::new(name);
    }
    let topic = topic.trim_matches(|c: char| c.is_whitespace() || ",.!?".contains(c));
    let topic = strip_addressee(topic);
    if needs_context(topic, app.is_some()) {
        return None;
    }
    (!topic.is_empty() && topic.chars().count() <= MAX_TOPIC).then(|| ActionKind::Draw {
        app: if by_hand { None } else { app },
        by_hand,
        topic: Target::new(topic),
    })
}

/// Это «делают» только в Figma: в других программах слова значат другое.
const MADE_IN_FIGMA: [&str; 4] = ["слайд", "макет", "дизайн", "презентацию"];

/// Что «делают» в `PowerPoint`, Word и Excel, когда программа названа.
const MADE_IN_OFFICE: [&str; 12] = [
    "слайд",
    "слайды",
    "презентацию",
    "документ",
    "отчёт",
    "отчет",
    "таблицу",
    "диаграмму",
    "график",
    "доклад",
    "бюджет",
    "смету",
];

/// Говорит ли слово только о том, какая вещь: «красивую инфографику», «две картинки», «быстро баннер».
/// Существительное сюда не подходит, хотя «описание» кончается, как «синее» и «синие».
fn describes(word: &str) -> bool {
    const NOUNS: &[&str] = &["ание", "ение", "тие", "рий"];
    const ENDS: &[&str] = &[
        "ую", "юю", "ою", "ый", "ий", "ой", "ое", "ее", "ые", "ие", "ых", "их", "о",
    ];
    let w = trim_edges(word).to_lowercase().replace('ё', "е");
    let ends = |list: &[&str]| list.iter().any(|end| w.ends_with(end));
    w == "еще" || number_token(&w).is_some() || ends(ENDS) && !ends(NOUNS)
}

/// «сделай инфографику про сон», «создай в фигме красивый баннер …», «сделай в ворде отчёт …».
/// Не про рисунок — `None`.
pub(super) fn make_of(verb: &str, rest: &str, resolve: &mut Resolve<'_>) -> Option<ActionKind> {
    let verbs = [
        "сделай",
        "сделайте",
        "создай",
        "создайте",
        "сгенерируй",
        "сгенерируйте",
    ];
    if !verbs.iter().any(|v| eq_fold(trim_edges(verb), v)) {
        return None;
    }
    let mut body = rest.trim();
    let (first, tail) = split_word(body);
    if eq_fold(trim_edges(first), "мне") {
        body = tail.trim_start();
    }
    let (_, after_app) = leading_app(body, resolve);
    let figma = body
        .split_whitespace()
        .any(|w| spoken_app(w).is_some_and(|a| a.as_str() == "figma"));
    let office = body.split_whitespace().any(|w| {
        !w.to_lowercase().starts_with("презентаци")
            && spoken_app(w).is_some_and(|a| OFFICE.contains(&a.as_str()))
    });
    // Существительное — первое или второе слово («красивую инфографику»), для Office третье тоже
    // («новый большой отчёт»). «Презентацию» понятно и без программы: это PowerPoint.
    let mut presentation = false;
    // «Таблицу» без программы и в первых двух словах («сделай таблицу бюджета на месяц») это тоже
    // не рисунок и не вопрос мозгу: таблица делается в Excel, и круг основного мозга ради строки
    // `draw @ excel` не нужен. Дальше слов тема уже чужая («таблицу из этого окна» — к мозгу).
    let mut table = false;
    let mut described = true;
    let made = after_app
        .split_whitespace()
        .take(if office { 3 } else { 2 })
        .any(|w| {
            // «Папку рисунки», «описание картинки»: делают то, что названо раньше.
            if !std::mem::replace(&mut described, describes(w)) {
                return false;
            }
            let fits = |m: &&str| eq_fold(trim_edges(w), m);
            presentation |= fits(&"презентацию");
            table |= !office && !figma && fits(&"таблицу");
            has_stem(w, MADE_STEMS)
                || (figma && MADE_IN_FIGMA.iter().any(fits))
                || (office && MADE_IN_OFFICE.iter().any(fits))
                || presentation
                || table
        });
    // Без явной темы («сделай таблицу», «сделай таблицу шире») решает мозг: возможно, это про
    // открытую таблицу хозяина.
    let topic_named = || {
        words(after_app)
            .iter()
            .find(|(a, b)| eq_fold(trim_edges(&after_app[*a..*b]), "таблицу"))
            .is_some_and(|(_, end)| names_table_topic(&after_app[*end..]))
    };
    let table = table
        && topic_named()
        && !after_app
            .split_whitespace()
            .any(|w| has_stem(w, NOT_A_NEW_SHEET));
    // «Смету и отправь Маше»: второе дело строитель не сделает, поэтому решает мозг.
    let budget = after_app.split_whitespace().take(3).any(|w| {
        ["бюджет", "смету"]
            .iter()
            .any(|m| eq_fold(trim_edges(w), m))
    });
    if budget && crate::compound::split(after_app).1.is_some() {
        return None;
    }
    let mut kind = made
        .then(|| draw_in(body, resolve, table.then_some("excel")))
        .flatten()?;
    if presentation
        && let ActionKind::Draw {
            app: app @ None,
            by_hand: false,
            ..
        } = &mut kind
    {
        *app = AppId::new("powerpoint");
    }
    Some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(rest: &str) -> Option<(Option<String>, bool, String)> {
        match draw_of(rest, &mut |p| spoken_app(p))? {
            ActionKind::Draw {
                app,
                by_hand,
                topic,
            } => Some((
                app.map(|a| a.as_str().to_owned()),
                by_hand,
                topic.as_str().to_owned(),
            )),
            _ => None,
        }
    }

    #[test]
    fn a_change_of_the_document_is_not_a_picture() {
        for doc in [
            "увеличь все цены в таблице на 10 процентов",
            "rename the column header",
        ] {
            assert!(about_document(doc) && !wants_picture(doc), "{doc}");
        }
        for picture in [
            "нарисуй кота",
            "логотип для кофейни",
            "infographic about tables",
        ] {
            assert!(wants_picture(picture), "{picture}");
        }
        assert!(!about_document("cute cat in a hat"));
        assert!(!names_table_topic("три на четыре"));
    }

    #[test]
    fn draw_phrases_find_the_app_and_the_mouse_request() {
        let got = |app: Option<&str>, hand, topic: &str| {
            Some((app.map(str::to_owned), hand, topic.to_owned()))
        };
        assert_eq!(of("закат над морем"), got(None, false, "закат над морем"));
        assert_eq!(
            of("в фигме инфографику про сон"),
            got(Some("figma"), false, "инфографику про сон")
        );
        assert_eq!(
            of("баннер в фигме про скидки"),
            got(Some("figma"), false, "баннер про скидки")
        );
        assert_eq!(of("кота в ворде"), got(Some("word"), false, "кота"));
        assert_eq!(of("мышью кота"), got(None, true, "кота"));
        assert_eq!(of("кота в доме от руки"), got(None, true, "кота в доме"));
        assert_eq!(of("кота с мышкой"), got(None, false, "кота с мышкой"));
        assert_eq!(of("   "), None);
    }
}
