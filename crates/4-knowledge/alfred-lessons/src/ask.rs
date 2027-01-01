//! Просьба, которую целиком закрывает освоенное умение: «сделай жирным», «вставь прямоугольник».
//! Тогда мозг не нужен. Узнаётся только простая форма «глагол и одно понятие»: любое лишнее слово
//! («не», «красный», «на втором слайде») значит, что просьба сложнее, и её разбирает мозг.

use crate::book::{Book, Key};
use crate::concept::{Concept, Lexicon, stems_of};

/// Глаголы, без которых это не просьба.
const VERBS: &[&str] = &[
    "сделай",
    "вставь",
    "добавь",
    "нарисуй",
    "создай",
    "поставь",
    "make",
    "insert",
    "add",
    "draw",
    "create",
];
/// Слова, которые просьбу не меняют.
const FILLER: &[&str] = &[
    "пожалуйста",
    "это",
    "текст",
    "выделенное",
    "выделенный",
    "мне",
    "сюда",
    "please",
    "this",
    "the",
    "a",
    "text",
    "it",
];

/// Какая часть способа отвечает на просьбу.
#[derive(Clone, Copy)]
enum Part {
    /// Весь способ.
    Whole,
    /// Последний шаг: до него способ готовил пробный лист.
    Last,
}

/// Понятие просьбы, умение, в котором его освоили, и нужная часть способа.
const DIRECT: &[(&str, &str, Part)] = &[
    ("bold", "text", Part::Last),
    ("rectangle", "shape", Part::Whole),
    ("new_layer", "layer", Part::Whole),
];

/// Единственное понятие простой просьбы.
fn asked(text: &str) -> Option<Concept> {
    let low = alfred_desktop::normalize(text);
    let mut verb = false;
    let mut rest: Vec<&str> = Vec::new();
    for word in low.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        if VERBS.contains(&word) {
            verb = true;
        } else if !word.is_empty() && !FILLER.contains(&word) {
            rest.push(word);
        }
    }
    let what = rest.join(" ");
    let whole = rest.len() == 1 || stems_of(&what).contains(&what.as_str());
    (verb && whole)
        .then(|| Lexicon::default().concept_of(&what))
        .flatten()
}

/// Простая ли это просьба, которую могло бы закрыть умение. Дёшево: книга не нужна.
#[must_use]
pub fn may_know(text: &str) -> bool {
    asked(text).is_some_and(|c| DIRECT.iter().any(|(d, ..)| *d == c))
}

/// Нажатие, превращённое во «включить»: на уже жирном тексте кнопка сняла бы жирный. Длинный путь
/// отдаём мозгу.
fn switched_on(press: &str) -> Option<Vec<String>> {
    let path: Vec<&str> = press.strip_prefix("press ")?.split(" > ").collect();
    match path[..] {
        [name] => Some(vec![format!("toggle {name} = on")]),
        [tab, name] => Some(vec![format!("select {tab}"), format!("toggle {name} = on")]),
        _ => None,
    }
}

impl Book {
    /// Хозяин поправил дело с просьбой `text`: умение снимается до нового урока, и то же умение,
    /// выученное тем же способом в других программах, тоже. Сколько снято.
    ///
    /// # Errors
    /// Книга не записалась.
    pub fn corrected(&mut self, app: &str, text: &str) -> std::io::Result<usize> {
        let concept = asked(text);
        let skill = DIRECT.iter().find(|(d, ..)| Some(*d) == concept);
        skill.map_or(Ok(0), |(_, skill, _)| self.unlearn(app, skill))
    }

    /// Строки плана для просьбы `text` из умения, освоенного в этой версии программы.
    #[must_use]
    pub fn direct(&self, app: &str, version: &str, text: &str) -> Option<Vec<String>> {
        let concept = asked(text)?;
        let (_, skill, part) = DIRECT.iter().find(|(d, ..)| *d == concept)?;
        let key = Key {
            app: app.to_owned(),
            skill: (*skill).to_owned(),
        };
        if !self.mastered(&key, version) {
            return None;
        }
        let way = &self.get(&key, version)?.way;
        let lines: Vec<String> = match part {
            Part::Whole => way.lines().map(str::to_owned).collect(),
            Part::Last => way
                .lines()
                .next_back()
                .map(str::to_owned)
                .into_iter()
                .collect(),
        };
        // Способ мог кончиться чужим шагом (снять выделение, Enter): отвечает на просьбу только
        // шаг, который сам называет её понятие.
        let names = |l: &String| {
            let words = Lexicon::default();
            l.strip_prefix("press ").is_some_and(|p| {
                p.split(" > ").last().and_then(|n| words.concept_of(n)) == Some(concept)
            })
        };
        if !lines.iter().any(names) {
            return None;
        }
        // Пробный текст урока в документ хозяина не попадает.
        let sample = lines
            .iter()
            .any(|l| l.starts_with("type ") || l.starts_with("set "));
        if lines.is_empty() || sample {
            return None;
        }
        match part {
            Part::Whole => Some(lines),
            Part::Last => switched_on(lines.last()?),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::practice::{Learned, Trial};

    #[test]
    fn a_plain_request_uses_the_mastered_skill_and_nothing_more() {
        let mut book = Book::default();
        let key = Key {
            app: "sheets".into(),
            skill: "text".into(),
        };
        let trial = Trial {
            score: 97.0,
            cost: 1,
        };
        let way = "type Alfred 123\nkey enter\nkey up\npress Home > Bold".to_owned();
        book.learn(key, "5", &[way], Learned::Best { way: 0, trial })
            .expect("в памяти");
        let ask = |text: &str| book.direct("sheets", "5", text);
        assert_eq!(
            ask("Сделай это жирным, пожалуйста"),
            Some(vec![
                "select Home".to_owned(),
                "toggle Bold = on".to_owned()
            ])
        );
        for other in [
            "не делай жирным",
            "сделай жирным второй абзац",
            "жирный",
            "вставь прямоугольник",
        ] {
            assert_eq!(ask(other), None, "{other}");
        }
        assert_eq!(book.direct("sheets", "6", "сделай жирным"), None);
        // Хозяин поправил: умение не идёт, пока не выучено заново.
        assert_eq!(book.corrected("sheets", "сделай жирным").ok(), Some(1));
        assert_eq!(book.direct("sheets", "5", "сделай жирным"), None);
        // Урок не возвращает забракованное, как бы высоко его ни оценил.
        let key = Key {
            app: "sheets".into(),
            skill: "text".into(),
        };
        let ways = book.rejected(&key).to_vec();
        assert_eq!(ways.len(), 1);
        book.learn(key, "5", &ways, Learned::Best { way: 0, trial })
            .expect("в памяти");
        assert_eq!(book.direct("sheets", "5", "сделай жирным"), None);
        // Последний шаг способа не про жирный: в документ хозяина он не идёт.
        let key = Key {
            app: "sheets".into(),
            skill: "text".into(),
        };
        let way = "type Alfred 123\nkey ctrl+a\npress Bold\nkey enter".to_owned();
        book.learn(key, "7", &[way], Learned::Best { way: 0, trial })
            .expect("в памяти");
        assert_eq!(book.direct("sheets", "7", "сделай жирным"), None);
        assert!(!may_know("сделай красиво"));
    }
}
