//! Файл хозяина, о содержимом которого он спросил: «какой файл я скачал последним и о чём он», «глянь в
//! файле консультации, во сколько физика». Код находит и читает его раньше, чем мозг попросит, и круги
//! «найди» и «прочитай» не нужны.

use std::slice::from_ref;

use super::is_connector;
use super::parts::{about_it, holds_deed, links, looks, points, questions, starts, tells, wonders};
use super::row::orders;
use super::waits::{TELL, Word, index};
use super::world::talk::{CLASS_WORDS, OWN_WORDS};

const LAST: &str = "последний";
/// Начала слов, с которых после файла начинается вопрос о нём самом.
const ASIDE: &[&str] = &["как", "скольк", "когда", "чем"];

/// Что искать, словами, которые знает `alfred-files`: «последний скачанный файл». `None`: спрашивают
/// не о том, что внутри последнего файла, или сначала просят что-то сделать.
#[must_use]
pub fn last_file_asked(wish: &str) -> Option<String> {
    let words = index(wish);
    let parts = starts(wish, &words);
    // «Последний скачанный файл и о чём он»: слова до первой части тоже просьба.
    let mut from = 0;
    for end in parts.iter().map(|p| p.at).chain([words.len()]) {
        // «И кратко перескажи»: слово о том, как рассказать, к файлу не относится.
        let said = match &words[from..end] {
            [file @ .., link, _] if end < words.len() && is_connector(link.said) => file,
            said => said,
        };
        if let Some(query) = last_file(said) {
            let rest = words.get(end).map_or("", |w| &wish[w.from..]);
            let listens = parts.iter().all(|p| p.at < end || p.listens(&words));
            let own = governed(said) || told(said) && !wonders(said);
            let own = own && listens && !elsewhere(&words[end..]);
            return (own || asks_inside(rest)).then_some(query);
        }
        // Дальше вопроса о другом смотреть можно, а дело сначала надо сделать.
        if elsewhere(said) || parts.iter().any(|p| p.at == end && !p.listens(&words)) {
            return None;
        }
        from = end;
    }
    None
}

/// Где в просьбе искать имя файла, из которого хозяин ждёт ответа. Само имя знает только диск.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileSaid<'a> {
    /// Сказанное после «в файле», «из файла», «прочитай файл», а у записки и вместе с ней самой: имя
    /// стоит первым.
    pub after: Vec<&'a str>,
    /// Вопросы просьбы: то, что лежит в открытой перед ним папке, зовут и без слова «файл».
    pub asked: Vec<&'a str>,
}

/// Где стоит имя файла, если просьбе нужно то, что в нём написано: «глянь в файле консультации, во
/// сколько физика», «сколько человек в списке гостей». «Допиши в файл», «отправь с файлом» и «где лежит
/// файл» текста не требуют.
#[must_use]
pub fn file_said(wish: &str) -> FileSaid<'_> {
    const SOURCE: &[&str] = &["из", "с", "со", "в", "во", "по"];
    let words = index(wish);
    let from = |part: &str| part.as_ptr() as usize - wish.as_ptr() as usize;
    let mut asked = questions(wish);
    // «Мне Симон что-то написал, прочитай»: о чём речь, сказано до самого вопроса.
    if let Some(first) = asked.first_mut() {
        let at = from(first);
        let before = words.iter().take_while(|w| w.from < at).count();
        if !holds_deed(&words, 0..before) {
            *first = &wish[..at + first.len()];
        }
    }
    let led = |i: usize| (words[..i].iter().rev().take(2)).any(|w| SOURCE.contains(&&*w.folded));
    // «В записке», «из заметки», но не «допиши в заметку».
    let note = |word: &Word<'_>| {
        ["записк", "заметк"]
            .iter()
            .any(|s| word.folded.starts_with(s))
    };
    let bent = |i: usize| {
        let ends: &[char] = if note(&words[i]) {
            &['е', 'и']
        } else {
            &['а', 'е', 'у']
        };
        words[i].folded.ends_with(ends)
    };
    // «Загляни в файл со списком»: туда только смотрят, а «допиши в файл» это дело.
    let looked = |i: usize| (words[..i].iter().rev().skip(1).take(2)).any(|w| looks(&w.folded));
    // «Прочитай файл договор» это просьба о тексте, а «узнай, сколько весит файл договор» нет.
    let told = |i: usize| {
        let part = asked.iter().map(|part| from(part)..from(part) + part.len());
        part.filter(|part| part.contains(&words[i].from))
            .any(|part| {
                let before = words[..i].iter().filter(|w| w.from >= part.start);
                !before.map(from_ref).any(wonders)
            })
    };
    // «Открой загрузки, там файл правила турнира, сколько минут тайм»: вопрос идёт прямо за именем.
    let shown = |i: usize| {
        let mut name = words[i + 1..].iter();
        let first = name.find(|w| wonders(from_ref(w)) || is_connector(w.said) || orders(w));
        i > 0 && points(&words[i - 1].folded) && first.is_some_and(|w| wonders(from_ref(w)))
    };
    let names = |word: &Word<'_>| matches!(about_file(&word.folded), Some("файл" | "документ"));
    let called = |word: &Word<'_>| names(word) || note(word) || word.folded.starts_with("конспект");
    let needed = |i: usize| {
        if led(i) {
            bent(i) || looked(i)
        } else {
            told(i) || shown(i)
        }
    };
    // «Записка от Нины»: слово «записка» бывает и началом самого имени, а «файл» нет.
    let after = (0..words.len().saturating_sub(1))
        .filter(|&i| called(&words[i]) && needed(i))
        .flat_map(|i| i + usize::from(names(&words[i]))..=i + 1)
        .map(|i| &wish[words[i].from..])
        .collect();
    // «Где лежит файл договор», «сколько тут файлов»: спрашивают о самих файлах, а не о том, что в них.
    asked.retain(|part| !index(part).iter().any(names));
    FileSaid { after, asked }
}

/// Просит ли хозяин прочитать: «мне Симон что-то написал, прочитай».
#[must_use]
pub fn asks_to_read(said: &str) -> bool {
    const READ: &[&str] = &["прочитай", "прочитать", "прочти", "почитай", "зачитай"];
    let words = index(said);
    let read = |w: &Word<'_>| READ.iter().any(|stem| w.folded.starts_with(stem));
    words.iter().any(read)
}

/// Спрашивает ли остаток просьбы о самом файле, который нашёл код.
#[must_use]
pub fn asks_inside(rest: &str) -> bool {
    about_it(rest, &index(rest))
}

/// Последний файл, названный этими словами. Любое уточнение при нём («на рабочем столе», «от Вани»,
/// «смета», «за вчера») значит другой файл: его найдёт мозг.
fn last_file(said: &[Word<'_>]) -> Option<String> {
    let mut query = Vec::new();
    for word in said {
        let folded = word.folded.as_str();
        query.push(match about_file(folded) {
            // «Последние файлы» это несколько, а сколько, решит мозг.
            Some(LAST) if folded.ends_with("ие") || folded.ends_with("их") => return None,
            Some(known) => known,
            None if CLASS_WORDS.contains(&folded) => folded,
            None if OWN_WORDS.contains(&folded) && !folded.starts_with("мо") => return None,
            // «В последнем документе какая сумма»: дальше вопрос о нём самом.
            None if !query.is_empty() && ASIDE.iter().any(|s| folded.starts_with(s)) => break,
            None if !query.is_empty() && names(word) => return None,
            None => continue,
        });
    }
    // «Последнее видео» бывает и на сайте, а «последний файл» и «скачанное» всегда на диске.
    let on_disk = |w: &&str| ["файл", "документ", "скачанный"].contains(w);
    let last = query.iter().any(on_disk) && query.contains(&LAST);
    (last && !elsewhere(said)).then(|| query.join(" "))
}

/// Общее слово для всех форм: «последним», «последнем» это «последний».
fn about_file(folded: &str) -> Option<&'static str> {
    const FORMS: &[(&str, &str)] = &[
        ("последн", LAST),
        ("недавн", LAST),
        ("скачал", "скачанный"),
        ("скачан", "скачанный"),
        ("загружен", "скачанный"),
        ("загрузк", "скачанный"),
        ("загрузок", "скачанный"),
        ("файл", "файл"),
        ("документ", "документ"),
    ];
    let form = FORMS.iter().find(|(stem, _)| folded.starts_with(stem));
    form.map(|(_, whole)| *whole)
}

pub(super) fn is_file(folded: &str) -> bool {
    matches!(about_file(folded), Some("файл" | "документ")) || CLASS_WORDS.contains(&folded)
}

/// Уточняет ли слово, о чём речь: «смета», «Вани», «столе». «Который я скачал» ничего не уточняет.
fn names(word: &Word<'_>) -> bool {
    let folded = word.folded.as_str();
    let plain = about_file(folded).is_some()
        || OWN_WORDS.contains(&folded)
        || CLASS_WORDS.contains(&folded)
        || folded.starts_with("котор")
        || ["я", "мы", "меня", "мне", "мной", "альфред", "пожалуйста"].contains(&folded);
    !(plain || links(word) || points(folded) || tells(word) || wonders(from_ref(word)))
}

/// Названо ли место, где искать: «на рабочем столе», «из телеграма», «у Вани».
fn elsewhere(words: &[Word<'_>]) -> bool {
    let after = |pair: &[Word<'_>]| links(&pair[0]) && !is_connector(pair[0].said);
    words.windows(2).any(|pair| after(pair) && names(&pair[1]))
}

/// «О чём последний файл», «сколько страниц в последнем документе».
fn governed(said: &[Word<'_>]) -> bool {
    said.iter().enumerate().any(|(i, w)| {
        let mut next = said[i + 1..].iter().map(|n| n.folded.as_str());
        match w.folded.as_str() {
            "о" | "об" | "про" => next.next().is_some_and(|n| ["чем", "что"].contains(&n)),
            // «Какой последний файл в загрузках» спрашивает не о том, что внутри.
            "в" | "во" | "из" => next
                .find(|n| is_file(n) || !matches!(about_file(n), Some(LAST | "скачанный")))
                .is_some_and(is_file),
            _ => false,
        }
    })
}

/// «Перескажи последний файл». «Назови последний файл» просит только имя.
fn told(said: &[Word<'_>]) -> bool {
    let names_it = |w: &Word<'_>| ["назови", "подскажи"].contains(&&*w.folded);
    said.iter()
        .any(|w| tells(w) && !TELL.contains(&&*w.folded) && !names_it(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_file_is_read_before_the_brain_asks() {
        for (wish, query) in [
            (
                "Альфред, какой файл я скачал последним и о чём он",
                "файл скачанный последний",
            ),
            (
                "последний скачанный файл и кратко перескажи",
                "последний скачанный файл",
            ),
            (
                "сколько времени и о чём последний скачанный файл",
                "последний скачанный файл",
            ),
            (
                "сколько страниц в последнем документе",
                "последний документ",
            ),
            (
                "прочитай последний скачанный pdf, пожалуйста, и скажи сумму",
                "последний скачанный pdf",
            ),
            ("что я последним скачал и о чём это", "последний скачанный"),
            (
                "какой у меня последний файл из загрузок и о чём он",
                "последний файл скачанный",
            ),
            ("в последнем документе какая сумма", "последний документ"),
        ] {
            assert_eq!(last_file_asked(wish).as_deref(), Some(query), "{wish}");
        }
        for other in [
            "какой файл я скачал последним",
            "назови последний скачанный файл",
            "какой последний файл в загрузках",
            "о чём последний файл и отправь его маме",
            "открой блокнот и скажи о чём последний файл",
            "о чём последние файлы",
            "о чём последний файл смета",
            "о чём последний файл за вчера",
            "о чём последний файл на рабочем столе",
            "на рабочем столе последний файл и о чём он",
            "последний файл в этой папке и о чём он",
            "посмотри на рабочем столе и скажи о чём последний файл",
            "о чём последний файл, посмотри на рабочем столе",
            "о чём последний документ, который прислал ваня",
            "о чём последняя скачанная статья",
            "о чём последнее видео",
            "о чём последний фильм нолана",
        ] {
            assert_eq!(last_file_asked(other), None, "{other}");
        }
    }

    #[test]
    fn a_name_is_looked_for_where_the_text_of_the_file_is_needed() {
        for (wish, after) in [
            (
                "глянь в файле консультации во сколько физика",
                "консультации во сколько физика",
            ),
            (
                "загони меня по словам из файла немецкий слова",
                "немецкий слова",
            ),
            (
                "прочитай файл договор и скажи сумму",
                "договор и скажи сумму",
            ),
            (
                "загляни в файлик со стрижкой овец когда приедет мастер",
                "со стрижкой овец когда приедет мастер",
            ),
            (
                "открой загрузки там файл правила турнира сколько длится тайм",
                "правила турнира сколько длится тайм",
            ),
        ] {
            assert_eq!(file_said(wish).after, [after], "{wish}");
        }
        for (wish, after) in [
            (
                "сделай по конспекту про вулканы доклад",
                ["конспекту про вулканы доклад", "про вулканы доклад"],
            ),
            (
                "глянь в записке от мастера когда он придёт",
                [
                    "записке от мастера когда он придёт",
                    "от мастера когда он придёт",
                ],
            ),
        ] {
            assert_eq!(file_said(wish).after, after, "{wish}");
        }
        for other in [
            "допиши в файл покупки молоко",
            "допиши в заметку покупки молоко",
            "сделай конспект по физике",
            "отправь письмо с файлом договор",
            "где лежит файл договор",
            "узнай сколько весит файл договор",
            "выпиши продукты отсюда в новый файл список для борща",
            "перенеси файл договор в документы",
            "найди в документах договор",
            "переименуй там файл договор и скажи сколько времени",
            "запиши в файл ужин сколько нужно свёклы а потом прочитай",
            "открой файл",
        ] {
            assert!(file_said(other).after.is_empty(), "{other}");
        }
        let about_files = file_said("сколько файлов в папке договор");
        assert_eq!(about_files.asked, [""; 0]);
        for (wish, asked) in [
            (
                "сколько человек в списке гостей и открой блокнот",
                "сколько человек в списке гостей",
            ),
            (
                "мне симон что-то написал прочитай и сделай что он хочет",
                "мне симон что-то написал прочитай",
            ),
            (
                "закинь сундук в папку и скажи сколько там монет",
                "и скажи сколько там монет",
            ),
            (
                "вязаный шарф напомни какой цвет ниток",
                "вязаный шарф напомни какой цвет ниток",
            ),
        ] {
            assert_eq!(file_said(wish).asked, [asked], "{wish}");
        }
        assert_eq!(file_said("закрой блокнот"), FileSaid::default());
    }

    #[test]
    fn only_a_question_about_the_file_needs_its_text() {
        for about in ["о чём он", "скажи его дату", "кратко перескажи"]
        {
            assert!(asks_inside(about), "{about}");
        }
        for not in [
            "отправь его маме",
            "что в нём и удали его",
            "скажи сколько времени",
        ] {
            assert!(!asks_inside(not), "{not}");
        }
    }
}
