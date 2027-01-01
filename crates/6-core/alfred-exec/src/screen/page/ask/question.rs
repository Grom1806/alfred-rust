//! Спросил ли хозяин о странице перед ним, если ни «тут», ни «на странице» он не сказал: «сколько воды
//! туда лить» над рецептом, «во сколько у них закрывают» над сайтом мастерской.
//!
//! Раньше такой текст мозг просил сам, и на это уходил целый круг (25.12: 1,1–1,3 с). Сверка идёт на
//! компьютере хозяина: слова вопроса ищутся в том, что уже прочитано с экрана. Не нашлись, значит
//! решает мозг, как раньше. Открытых заметок и документов это не касается: на пробах мозг не потерял
//! над ними ни одного круга, а записан там бывает и пароль.

use alfred_fuzzy::same_word;

use super::points::{far, is_weak, open_to_brain};
use super::{STEM, content, may_ask, may_need, without_length, words};

/// Слова вопроса, которые что-то называют.
pub(in crate::screen) struct QuestionWords(Vec<Said>);

struct Said {
    word: String,
    /// Начало длинного слова: по нему узнаётся и далёкая форма, «Schule» и «Schulbeginn».
    stem: Option<String>,
}

impl QuestionWords {
    /// `None`: хозяин не спрашивает, спрашивает о другом месте или одними общими словами. Дело с
    /// чем-то названным сюда не входит: «закрой вкладку про воду».
    pub(in crate::screen) fn of(wish: &str) -> Option<Self> {
        if !(may_ask(wish) || may_need(wish)) || !open_to_brain(&words(wish)) {
            return None;
        }
        let parts = alfred_intent::questions(wish).into_iter();
        let near = parts.map(without_length).filter(|part| !far(part, false));
        let said = |word: &String| Said {
            stem: (word.chars().count() >= STEM).then(|| word.chars().take(STEM).collect()),
            word: word.clone(),
        };
        let mut found = Vec::new();
        for part in near {
            found.extend(content(&part).filter(|w| !is_weak(w)).map(said));
        }
        (!found.is_empty()).then_some(Self(found))
    }

    /// Стоит ли хоть одно из них среди этих строк.
    pub(in crate::screen) fn stand_in<'a>(&self, mut lines: impl Iterator<Item = &'a str>) -> bool {
        let is_said = |seen: &str| {
            self.0.iter().any(|Said { word, stem }| {
                stem.as_ref().is_some_and(|stem| seen.starts_with(&**stem)) || same_word(word, seen)
            })
        };
        lines.any(|line| words(line).iter().any(|seen| is_said(seen)))
    }
}
