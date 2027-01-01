//! Слова хозяина о запомненных страницах. Узнаются только фразы целиком: остальное решает обычный
//! ход.

/// Слов в названии.
const MAX_WORDS: usize = 8;
const MAX_CHARS: usize = 70;

/// Что сказал хозяин.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// «Запомни эту страницу как …»: речь точно о странице. Без названия его надо спросить.
    Keep(Option<String>),
    /// «Запомни эту страницу как пароль …»: названия с паролем не пишутся и вслух не звучат.
    Secret,
    /// «Запомни, это домашка …»: о странице, только если впереди браузер. Без учебного или
    /// страничного слова это обычный факт, его берёт память.
    KeepThis(String),
    /// «Открой …»: страница, если такая запомнена.
    Open(String),
    /// «Забудь путь к …».
    Forget(String),
    /// «Забудь», «забудь её»: только что запомненную.
    ForgetLast,
    /// «Забудь все страницы».
    ForgetAll,
    /// «Какие страницы ты запомнил».
    List,
}

const POLITE: &[&str] = &["пожалуйста", "ну", "ка", "давай"];
const KEEP: &[&str] = &["запомни", "запомните", "сохрани"];
const OPEN: &[&str] = &[
    "открой",
    "откройте",
    "покажи",
    "зайди",
    "перейди",
    "запусти",
];
const FORGET: &[&str] = &["забудь", "забудьте"];
/// Чем хозяин называет запомненную страницу.
const PAGE: &[&str] = &[
    "страницу",
    "страница",
    "путь",
    "раздел",
    "закладку",
    "вкладку",
    "место",
    "дорогу",
    "сайт",
];
const PAGES: &[&str] = &["страницы", "пути", "разделы", "закладки", "дороги"];
/// Слова, которые ничего не говорят о самой странице.
const EMPTY: &[&str] = &[
    "на",
    "в",
    "во",
    "по",
    "к",
    "ко",
    "и",
    "с",
    "со",
    "о",
    "об",
    "про",
    "из",
    "для",
    "сайт",
    "сайте",
    "сайта",
    "страница",
    "страницу",
    "странице",
    "раздел",
    "разделе",
    "тема",
    "тему",
    "мой",
    "мою",
    "моя",
    "мое",
    "the",
    "of",
    "on",
];

/// Основы слов, по которым «запомни, это …» говорит о странице.
const ABOUT_PAGE: &[&str] = &[
    "домашк",
    "дз",
    "задан",
    "урок",
    "раздел",
    "расписан",
    "курс",
    "тем",
    "учебник",
    "страниц",
    "сайт",
    "вкладк",
    "лекц",
    "упражнен",
    "конспект",
    "глав",
    "параграф",
    "homework",
    "hausaufgab",
];
/// Учебное, что бывает своим: «моя домашка» это страница, «мой урок на будущее» нет.
const OWN: &[&str] = &["домашк", "домашн", "дз", "расписан", "конспект", "учебник"];
const MY: &[&str] = &[
    "мой",
    "моя",
    "мое",
    "мои",
    "мою",
    "моего",
    "моей",
    "моему",
    "моих",
    "моим",
];
/// Хозяин рассказывает о себе.
const ABOUT_ME: &[&str] = &["меня", "мне", "я"];

/// Название из «запомни, это …», если речь о странице: без «моя» перед своим учебным словом.
fn about_page<'a>(words: &[&'a str]) -> Option<Vec<&'a str>> {
    let own = |w: Option<&&str>| w.is_some_and(|w| OWN.contains(&stem(w)));
    let kept: Vec<&str> = words
        .iter()
        .enumerate()
        .filter(|(i, w)| !(MY.contains(w) && own(words.get(i + 1))))
        .map(|(_, w)| *w)
        .collect();
    // «Домашний адрес» это не о странице, «домашняя работа» о ней.
    let page = kept.iter().any(|w| ABOUT_PAGE.contains(&stem(w)))
        || kept
            .windows(2)
            .any(|w| stem(w[0]) == "домашн" && stem(w[1]) == "работ");
    let personal = |w: &&str| MY.contains(w) || ABOUT_ME.contains(w);
    (page && !kept.iter().any(personal)).then_some(kept)
}

/// Есть ли в названии пароль, код или логин. Список общий с памятью.
pub(crate) fn secret(name: &str) -> bool {
    let login = |w: &String| w.starts_with("логин") || w.starts_with("login");
    alfred_memory::is_sensitive(name) || split(name).iter().any(login)
}

/// Слова без знаков, строчными, `ё` как `е`. Точка внутри слова остаётся: это имя сайта.
fn split(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '«' | '»' | '"'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_owned())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Название: не пустое, не длинное и без длинных чисел, которые бывают кодом или телефоном.
fn name(words: &[&str]) -> Option<String> {
    let long_number = |w: &&str| w.chars().filter(char::is_ascii_digit).count() > 4;
    let text = words.join(" ");
    let real = words.iter().any(|w| !EMPTY.contains(w));
    (real
        && words.len() <= MAX_WORDS
        && text.chars().count() <= MAX_CHARS
        && !words.iter().any(long_number))
    .then_some(text)
}

/// Что из этого сказал хозяин. `own` узнаёт обращение («Альфред»).
#[must_use]
pub fn heard(text: &str, own: impl Fn(&str) -> bool) -> Option<Said> {
    let words = split(text);
    let words: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !POLITE.contains(w) && !own(w))
        .collect();
    let (first, rest) = words.split_first()?;
    if KEEP.contains(first) {
        return keep(*first == "сохрани", rest);
    }
    if OPEN.contains(first) {
        // «Зайди в …», «перейди на …».
        let rest = match rest {
            ["в" | "во" | "на" | "к", tail @ ..] => tail,
            other => other,
        };
        return name(rest).map(Said::Open);
    }
    if FORGET.contains(first) {
        return match rest {
            [] | ["ее" | "это" | "его"] => Some(Said::ForgetLast),
            ["эту" | "этот" | "это", what] if PAGE.contains(what) => {
                Some(Said::ForgetLast)
            }
            ["все" | "мои", what] | ["все", "мои" | "запомненные", what]
                if PAGES.contains(what) =>
            {
                Some(Said::ForgetAll)
            }
            [what, "к" | "ко" | "на" | "в", tail @ ..] | [what, tail @ ..]
                if PAGE.contains(what) =>
            {
                name(tail).map(Said::Forget)
            }
            _ => None,
        };
    }
    match words[..] {
        ["какие", what, "ты", "запомнил" | "помнишь" | "знаешь"]
        | ["какие", what, "запомнил" | "помнишь"]
        | ["покажи", "запомненные", what]
            if PAGES.contains(&what) =>
        {
            Some(Said::List)
        }
        _ => None,
    }
}

/// «Сохрани, это …» говорят о документе: у этого слова страница должна быть названа.
fn keep(named_only: bool, rest: &[&str]) -> Option<Said> {
    let rest = match rest {
        ["эту" | "этот" | "это", what, tail @ ..] | [what, tail @ ..] if PAGE.contains(what) =>
        {
            return Some(Said::Keep(match tail {
                [] => None,
                ["как" | "это", tail @ ..] if secret(&tail.join(" ")) => {
                    return Some(Said::Secret);
                }
                ["как" | "это", tail @ ..] => name(tail),
                // «Запомни страницу Иванова»: это уже о другом.
                _ => return None,
            }));
        }
        other => other,
    };
    match rest {
        ["это", "как", tail @ ..] | ["это", tail @ ..]
            if !named_only && !secret(&tail.join(" ")) =>
        {
            name(&about_page(tail)?).map(Said::KeepThis)
        }
        _ => None,
    }
}

/// Слово без падежного окончания: «домашка» и «домашку» это одно.
fn stem(word: &str) -> &str {
    let cut = word.trim_end_matches(['а', 'е', 'и', 'й', 'о', 'у', 'ы', 'ь', 'э', 'ю', 'я']);
    if cut.chars().count() >= 3 { cut } else { word }
}

/// По чему сравниваются названия.
pub(crate) fn key(name: &str) -> String {
    let words = split(name);
    let mut kept: Vec<&str> = words
        .iter()
        // «Открой мою домашку» это та же домашка.
        .filter(|w| words.len() == 1 || !MY.contains(&w.as_str()))
        .map(|w| stem(w))
        .collect();
    // «Раздел дроби» и «дроби» это одно название.
    if kept.len() > 1 && matches!(kept[0], "раздел" | "страниц") {
        kept.remove(0);
    }
    kept.join(" ")
}

/// Все ли значимые слова просьбы стоят в заголовке страницы. Имя сайта `site` не считается.
#[must_use]
pub fn title_fits(request: &str, title: &str, site: &str) -> bool {
    let title = split(title);
    let request = split(request);
    let mut asked = request
        .iter()
        .filter(|w| !EMPTY.contains(&w.as_str()) && !w.contains('.') && !site.contains(w.as_str()))
        .peekable();
    asked.peek().is_some() && asked.all(|w| title.iter().any(|t| stem(t) == stem(w)))
}

#[cfg(test)]
mod tests {
    use super::{Said, heard, key, title_fits};

    fn said(text: &str) -> Option<Said> {
        heard(text, |w| w == "альфред")
    }

    #[test]
    fn whole_phrases_about_a_page_and_nothing_else() {
        let hw = || "домашка по математике".to_owned();
        for text in [
            "Альфред, запомни, это домашка по математике.",
            "запомни это как домашка по математике",
        ] {
            assert_eq!(said(text), Some(Said::KeepThis(hw())), "{text}");
        }
        assert_eq!(
            said("запомни эту страницу как домашка по математике"),
            Some(Said::Keep(Some(hw())))
        );
        assert_eq!(
            said("запомни, это моя домашка по математике"),
            Some(Said::KeepThis(hw()))
        );
        for text in [
            "запомни эту страницу как пароль зима",
            "запомни эту страницу как мой логин",
        ] {
            assert_eq!(said(text), Some(Said::Secret), "{text}");
        }
        assert_eq!(said("запомни эту страницу"), Some(Said::Keep(None)));
        assert_eq!(
            said("открой, пожалуйста, домашку по математике"),
            Some(Said::Open("домашку по математике".to_owned()))
        );
        assert_eq!(
            said("забудь путь к домашке по математике"),
            Some(Said::Forget("домашке по математике".to_owned()))
        );
        assert_eq!(said("забудь"), Some(Said::ForgetLast));
        assert_eq!(said("забудь все пути"), Some(Said::ForgetAll));
        assert_eq!(said("какие страницы ты запомнил?"), Some(Said::List));
        for other in [
            "запомни что завтра контрольная",
            "запомни код 48213",
            "запомни, это код 48213",
            "сохрани это",
            "забудь про встречу",
            "запомни это",
            "запомни, это моя сестра Маша",
            "запомни, это важно",
            "запомни, это мой размер обуви 43",
            "запомни, это была шутка",
            "запомни, это мой урок на будущее",
            "запомни, это домашний адрес Маши",
            // Память откажет сама.
            "запомни, это пароль от сайта солнышко",
        ] {
            assert_eq!(said(other), None, "{other}");
        }
    }

    #[test]
    fn case_endings_do_not_matter_and_other_words_do() {
        assert_eq!(key("домашка по математике"), key("Домашку по математике"));
        assert_eq!(key("домашка"), key("мою домашку"));
        assert_ne!(key("домашка по математике"), key("домашка по физике"));
        assert_ne!(key("домашка"), key("домашка по физике"));
        assert!(title_fits(
            "на school.example раздел дроби",
            "Дроби — Школа",
            "school.example"
        ));
        assert!(!title_fits(
            "на school.example раздел дроби",
            "Главная",
            "school.example"
        ));
        assert!(!title_fits(
            "сайт school.example",
            "Школа",
            "school.example"
        ));
    }
}
