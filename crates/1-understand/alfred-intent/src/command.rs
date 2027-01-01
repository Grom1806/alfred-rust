//! Начало команды: обращение, вежливое слово и глагол «открой …».

use crate::normalize::{eq_fold, fold_char, split_word, trim_edges};

/// Что хозяин просит сделать с программой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    /// Открыть.
    Open,
    /// Закрыть.
    Close,
    /// Свернуть.
    Minimize,
    /// Развернуть.
    Maximize,
    /// Перейти в программу.
    Focus,
}

/// Глаголы по действиям (свёрнутые). «-ка» отбрасывается до сравнения.
const VERBS: &[(Verb, &[&str])] = &[
    (
        Verb::Open,
        &[
            "открой",
            "открыть",
            "запусти",
            "запустить",
            "open",
            "launch",
            "start",
        ],
    ),
    (
        Verb::Close,
        &["закрой", "закрыть", "выключи", "выключить", "close", "quit"],
    ),
    (Verb::Minimize, &["сверни", "свернуть", "minimize"]),
    (Verb::Maximize, &["разверни", "развернуть", "maximize"]),
    (
        Verb::Focus,
        &[
            "переключись",
            "переключиться",
            "перейди",
            "перейти",
            "покажи",
            "показать",
            "switch",
        ],
    ),
];

/// Глаголы рук внутри программ: нажать.
pub(crate) const PRESS_WORDS: &[&str] = &[
    "нажми",
    "нажмите",
    "нажать",
    "нажимай",
    "кликни",
    "кликнуть",
    "жми",
    "жмите",
    "click",
    "press",
];

/// Глаголы рук внутри программ: напечатать.
pub(crate) const TYPE_WORDS: &[&str] = &[
    "напечатай",
    "напечатайте",
    "напечатать",
    "введи",
    "введите",
    "ввести",
    "напиши",
    "напишите",
    "написать",
];

/// Слово «меню» после «открой».
pub(crate) const MENU_WORDS: &[&str] = &["меню", "menu"];

/// Слово — глагол одного из действий (для границы «… и <действие>»).
pub(crate) fn is_verb_word(word: &str) -> bool {
    let word = strip_ka(trim_edges(word));
    VERBS
        .iter()
        .flat_map(|(_, words)| words.iter())
        .chain(PRESS_WORDS)
        .chain(TYPE_WORDS)
        .any(|v| eq_fold(word, v))
}

/// Служебные слова между глаголом и программой: «закрой программу …», «переключись на …».
pub(crate) const FILLERS: &[&str] = &["программу", "приложение", "окно", "на", "в", "во", "to"];

/// Слова в конце цели: «разверни блокнот на весь экран».
pub(crate) const FULLSCREEN: &[&str] = &["на", "весь", "экран"];

/// Обращение к помощнику.
const ADDRESS: &str = "альфред";

/// Вежливое слово: игнорируется по краям.
const POLITE: &str = "пожалуйста";

/// Слово без знаков по краям равно свёрнутому образцу.
fn is_word(word: &str, folded: &str) -> bool {
    eq_fold(trim_edges(word), folded)
}

/// Убирает вежливое слово в начале и в конце. Срез исходной строки.
#[must_use]
pub(crate) fn strip_polite(s: &str) -> &str {
    let mut s = trim_edges(s);
    let (first, rest) = split_word(s);
    if is_word(first, POLITE) {
        s = trim_edges(rest);
    }
    if let Some(i) = s.rfind(char::is_whitespace)
        && is_word(&s[i..], POLITE)
    {
        return trim_edges(&s[..i]);
    }
    s
}

/// Слово без частицы «-ка» на конце: «сверни-ка» → «сверни».
pub(crate) fn strip_ka(word: &str) -> &str {
    let mut rev = word.char_indices().rev();
    if let (Some((_, a)), Some((_, k)), Some((i, dash))) = (rev.next(), rev.next(), rev.next())
        && dash == '-'
        && fold_char(k) == 'к'
        && fold_char(a) == 'а'
    {
        return &word[..i];
    }
    word
}

/// Разобранное начало команды: что делать и остаток (цель и, возможно, продолжение).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Command<'a> {
    /// Глагол.
    pub(crate) verb: Verb,
    /// Остаток после глагола и служебных слов.
    pub(crate) rest: &'a str,
}

/// Если фраза начинается с известного глагола, возвращает глагол и остаток.
///
/// Обращение «Альфред» и «пожалуйста» перед глаголом и по краям пропускаются, как и служебные
/// слова после глагола («программу», «на», «в», «на весь экран»).
#[must_use]
pub(crate) fn command(text: &str) -> Option<Command<'_>> {
    let mut s = trim_edges(text);
    for skip in [ADDRESS, POLITE] {
        let (word, rest) = split_word(s);
        if is_word(word, skip) {
            s = trim_edges(rest);
        }
    }
    let (word, rest) = split_word(s);
    let word = strip_ka(trim_edges(word));
    let verb = VERBS
        .iter()
        .find(|(_, words)| words.iter().any(|v| eq_fold(word, v)))
        .map(|&(verb, _)| verb)?;
    let mut rest = rest;
    if verb == Verb::Maximize {
        // До служебных слов: иначе «на» из «на весь экран» съест фильтр «переключись на».
        rest = strip_words_start(rest, FULLSCREEN);
    }
    loop {
        let (w, tail) = split_word(rest);
        if FILLERS.iter().any(|f| is_word(w, f)) && !tail.is_empty() {
            rest = tail;
        } else {
            break;
        }
    }
    Some(Command {
        verb,
        rest: strip_polite(rest),
    })
}

/// Убирает фразу из слов в начале, если она там целиком; иначе строка как есть.
fn strip_words_start<'a>(s: &'a str, words: &[&str]) -> &'a str {
    let mut rest = s;
    for w in words {
        let (head, tail) = split_word(rest);
        if !is_word(head, w) {
            return s;
        }
        rest = tail;
    }
    if rest.is_empty() { s } else { rest }
}

/// Убирает фразу из слов в конце, если она там целиком; иначе строка как есть.
#[must_use]
pub(crate) fn strip_words_end<'a>(s: &'a str, words: &[&str]) -> &'a str {
    let mut rest = trim_edges(s);
    for w in words.iter().rev() {
        let Some(i) = rest.rfind(char::is_whitespace) else {
            return s;
        };
        if !is_word(&rest[i..], w) {
            return s;
        }
        rest = trim_edges(&rest[..i]);
    }
    rest
}

/// Слова «на весь экран» в конце цели убираются.
#[must_use]
pub(crate) fn strip_fullscreen(s: &str) -> &str {
    strip_words_end(s, FULLSCREEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(t: &str) -> Option<(Verb, &str)> {
        command(t).map(|c| (c.verb, c.rest))
    }

    #[test]
    fn recognises_verbs_and_address() {
        assert_eq!(cmd("открой блокнот"), Some((Verb::Open, "блокнот")));
        assert_eq!(
            cmd("Альфред, Открой Блокнот!"),
            Some((Verb::Open, "Блокнот"))
        );
        assert_eq!(
            cmd("альфред пожалуйста запусти хром"),
            Some((Verb::Open, "хром"))
        );
        assert_eq!(cmd("open notepad"), Some((Verb::Open, "notepad")));
    }

    #[test]
    fn every_action_has_its_verbs() {
        for (t, verb) in [
            ("закрой блокнот", Verb::Close),
            ("закрыть блокнот", Verb::Close),
            ("выключи программу блокнот", Verb::Close),
            ("close notepad", Verb::Close),
            ("quit notepad", Verb::Close),
            ("сверни блокнот", Verb::Minimize),
            ("свернуть блокнот", Verb::Minimize),
            ("сверни-ка блокнот", Verb::Minimize),
            ("СВЕРНИ-КА блокнот", Verb::Minimize),
            ("minimize notepad", Verb::Minimize),
            ("разверни блокнот", Verb::Maximize),
            ("развернуть блокнот", Verb::Maximize),
            ("разверни на весь экран блокнот", Verb::Maximize),
            ("maximize notepad", Verb::Maximize),
            ("переключись на блокнот", Verb::Focus),
            ("перейди в блокнот", Verb::Focus),
            ("покажи блокнот", Verb::Focus),
            ("switch to notepad", Verb::Focus),
        ] {
            let c = command(t);
            assert_eq!(c.map(|c| c.verb), Some(verb), "{t}");
            assert!(
                c.is_some_and(|c| c.rest.eq_ignore_ascii_case("notepad") || c.rest == "блокнот"),
                "{t}: {c:?}"
            );
        }
    }

    #[test]
    fn polite_word_is_ignored_at_ends() {
        assert_eq!(
            cmd("открой блокнот пожалуйста"),
            Some((Verb::Open, "блокнот"))
        );
        assert_eq!(
            cmd("открой пожалуйста блокнот"),
            Some((Verb::Open, "блокнот"))
        );
    }

    #[test]
    fn fullscreen_phrase_is_stripped_from_the_end() {
        assert_eq!(strip_fullscreen("блокнот на весь экран"), "блокнот");
        assert_eq!(strip_fullscreen("блокнот"), "блокнот");
        assert_eq!(strip_fullscreen("на весь"), "на весь");
    }

    #[test]
    fn other_phrases_are_not_commands() {
        assert_eq!(cmd("как дела"), None);
        assert_eq!(cmd(""), None);
        assert_eq!(cmd("открывай блокнот"), None);
        assert_eq!(cmd("закрывай блокнот"), None);
    }
}
