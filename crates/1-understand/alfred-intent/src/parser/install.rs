//! «Установи obs studio», «скачай программу vlc», «поставь мне приложение telegram».
//! «Удали программу obs studio», «снеси vlc с компьютера».
//!
//! Каталог знает программы по их настоящим именам, поэтому код берёт только имя латиницей или то,
//! что перевёл список программ. Остальное («установи дискорд») переводит мозг.

use alfred_domain::{ActionKind, Target};

use super::Parser;
use crate::Parsed;
use crate::command::strip_polite;
use crate::normalize::{eq_fold, split_word, trim_edges};

/// После этих слов имя латиницей это программа.
const SURE: &[&str] = &[
    "установи",
    "установите",
    "установить",
    "инсталлируй",
    "проинсталлируй",
    "install",
];
/// Этими словами просят и о другом: нужно ещё слово «программу».
const LOOSE: &[&str] = &[
    "поставь",
    "поставьте",
    "скачай",
    "скачайте",
    "загрузи",
    "загрузите",
    "download",
];
const PROGRAM: &[&str] = &[
    "программу",
    "приложение",
    "утилиту",
    "браузер",
    "игру",
    "мессенджер",
    "program",
    "app",
];
const AROUND: &[&str] = &["мне", "нам", "сюда", "пожалуйста", "please"];
/// Слова, после которых удаляют именно программу.
const REMOVE_SURE: &[&str] = &["деинсталлируй", "деинсталлируйте", "uninstall"];
/// Этими словами удаляют и файлы: нужно слово «программу» или «с компьютера» у известного имени.
const REMOVE_LOOSE: &[&str] = &["удали", "удалите", "удалить", "снеси", "снесите"];
/// Откуда удаляют программу целиком.
const FROM_PC: &[&str] = &[
    "с компьютера",
    "с компа",
    "с пк",
    "с ноутбука",
    "from my computer",
];
const WHOLLY: &[&str] = &["полностью", "совсем", "целиком"];
/// С этими словами речь о чём-то большем, чем одно имя.
const INSIDE: &[&str] = &[
    "из", "в", "во", "на", "с", "со", "от", "к", "для", "по", "за", "и", "или", "все", "всё",
    "from", "in", "and",
];
/// Самое длинное имя, слов.
const MAX_WORDS: usize = 5;

fn is_in(word: &str, list: &[&str]) -> bool {
    list.iter().any(|w| eq_fold(word, w))
}

/// Имя латиницей: «7-Zip», «Notepad++», «OBS Studio», «Python 3.12».
fn is_latin(name: &str) -> bool {
    name.chars().any(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .+-#&'!_".contains(c))
}

impl Parser {
    pub(super) fn install<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let mut rest = strip_polite(trim_edges(text));
        let (first, after) = split_word(rest);
        if self.is_noise(first) {
            rest = after;
        }
        let (verb, after) = split_word(rest);
        let sure = is_in(verb, SURE);
        if !sure && !is_in(verb, LOOSE) {
            return None;
        }
        let mut words: Vec<&str> = after.split_whitespace().map(trim_edges).collect();
        while words.first().is_some_and(|w| is_in(w, AROUND)) {
            words.remove(0);
        }
        while words.last().is_some_and(|w| is_in(w, AROUND)) {
            words.pop();
        }
        let named = words.first().is_some_and(|w| is_in(w, PROGRAM));
        if named {
            words.remove(0);
        }
        if !(sure || named) || words.is_empty() || words.len() > MAX_WORDS {
            return None;
        }
        let said = words.join(" ");
        let name = if is_latin(&said) {
            said
        } else {
            let app = self.catalog.surely(&said)?;
            let shown = self.catalog.display(&app)?;
            is_latin(shown).then(|| shown.to_owned())?
        };
        Some(Parsed {
            kind: ActionKind::FindPackage {
                name: Target::new(&name),
            },
            tail: None,
            confidence: 1.0,
        })
    }

    /// «Удали программу X», «снеси X с компьютера». Остальное («удали X») может быть и файлом.
    pub(super) fn uninstall<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let mut rest = strip_polite(trim_edges(text));
        let (first, after) = split_word(rest);
        if self.is_noise(first) {
            rest = after;
        }
        let (verb, after) = split_word(rest);
        let sure = is_in(verb, REMOVE_SURE);
        if !sure && !is_in(verb, REMOVE_LOOSE) {
            return None;
        }
        let mut words: Vec<&str> = after.split_whitespace().map(trim_edges).collect();
        let mut from_pc = false;
        loop {
            let place = FROM_PC.iter().find_map(|p| {
                let place: Vec<&str> = p.split(' ').collect();
                let at = words.len().checked_sub(place.len())?;
                let same = words[at..].iter().zip(&place).all(|(w, p)| eq_fold(w, p));
                same.then_some(at)
            });
            if let Some(at) = place {
                words.truncate(at);
                from_pc = true;
            } else if words
                .last()
                .is_some_and(|w| is_in(w, WHOLLY) || is_in(w, AROUND))
            {
                words.pop();
            } else {
                break;
            }
        }
        while words
            .first()
            .is_some_and(|w| is_in(w, WHOLLY) || is_in(w, AROUND))
        {
            words.remove(0);
        }
        let named = words.first().is_some_and(|w| is_in(w, PROGRAM));
        if named {
            words.remove(0);
        }
        if !(sure || named || from_pc)
            || words.is_empty()
            || words.len() > MAX_WORDS
            || words.iter().any(|w| is_in(w, INSIDE))
        {
            return None;
        }
        let said = words.join(" ");
        let known = self.catalog.surely(&said);
        let known = known.and_then(|app| self.catalog.display(&app));
        let name = match known {
            // Названное латиницей ищется как сказано: так точнее, чем по названию ярлыка.
            _ if is_latin(&said) && (sure || named) => said,
            known => known?.to_owned(),
        };
        Some(Parsed {
            kind: ActionKind::FindInstalled {
                name: Target::new(&name),
            },
            tail: None,
            confidence: 1.0,
        })
    }
}
