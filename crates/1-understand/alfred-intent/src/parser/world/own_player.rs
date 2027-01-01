//! Свой плеер Альфреда: «открой плеер», «включи нашиды», «включи сабр джамиль в плеере», «закрой
//! плеер». Паузу и перемотку понимает `player.rs`: они одни на все плееры.
//!
//! Слова вокруг должны быть знакомы. «Открой папку нашиды» и «включи нашиды на ютубе» это другие
//! просьбы. Название записи понимаем, только когда назван сам плеер: «включи лекцию о терпении»
//! может быть и о сайте, такое решает мозг.

use alfred_domain::{PlayerOp, Shelf, Target};

use super::POINTING;
use super::helpers::{is_in, split_words};
use crate::normalize::{split_word, trim_edges};

const OPEN: &[&str] = &[
    "открой",
    "откройте",
    "открыть",
    "покажи",
    "покажите",
    "показать",
    "запусти",
    "запустить",
];
const START: &[&str] = &[
    "включи",
    "включите",
    "включить",
    "вруби",
    "поставь",
    "поставить",
    "запусти",
    "запустить",
];
const CLOSE: &[&str] = &[
    "закрой",
    "закройте",
    "закрыть",
    "убери",
    "убрать",
    "выключи",
    "выключить",
];
const FIND: &[&str] = &["найди", "найдите", "найти", "поищи"];
const PLAYER: &[&str] = &[
    "плеер",
    "плеера",
    "плеере",
    "плейер",
    "плейере",
    "аудиоплеер",
    "аудиоплеера",
    "аудиоплеере",
    "проигрыватель",
    "проигрывателя",
    "проигрывателе",
];
const SHELVES: [(Shelf, &[&str]); 4] = [
    (
        Shelf::Nasheeds,
        &["нашиды", "нашид", "нашидов", "нашидами", "нашидам"],
    ),
    (Shelf::Quran, &["коран", "корана", "кораном", "корану"]),
    (Shelf::Lectures, &["лекции", "лекций", "лекциями"]),
    (Shelf::Starred, &["избранное", "избранные", "избранного"]),
];
const FILLER: &[&str] = &[
    "мне",
    "мой",
    "моем",
    "свой",
    "своем",
    "твой",
    "твоем",
    "наш",
    "нашем",
    "этот",
    "окно",
    "аудио",
    "альфреда",
    "в",
    "с",
    "со",
    "из",
    "и",
    "давай",
    "сейчас",
    "пожалуйста",
];

/// «Включи звук в плеере» это о самом плеере, а не о записи с таким названием.
const KNOBS: &[&str] = &[
    "на",
    "звук",
    "звука",
    "громкость",
    "паузу",
    "пауза",
    "паузы",
    "субтитры",
    "повтор",
    "перемотку",
    "перемешивание",
    "скорость",
    "таймер",
    "следующую",
    "следующий",
    "следующее",
    "предыдущую",
    "предыдущий",
    "предыдущее",
    "запись",
    "дальше",
    "все",
];

/// Просьба к своему плееру.
pub(super) fn own_player_of(phrase: &str) -> Option<PlayerOp> {
    let (verb, rest) = split_word(phrase.trim());
    if let Some(op) = known(verb, rest) {
        return Some(op);
    }
    let asks = is_in(verb, START) || is_in(verb, FIND);
    let title = asks.then(|| title_in_player(rest)).flatten()?;
    let mut words = title.split_whitespace();
    let named = words.any(|w| !is_in(w, POINTING) && !is_in(w, FILLER) && !is_in(w, KNOBS));
    named.then(|| PlayerOp::Find(Target::new(title)))
}

/// Все слова из наших списков: окно, полка и служебные.
fn known(verb: &str, rest: &str) -> Option<PlayerOp> {
    let (words, n) = split_words::<8>(rest)?;
    let (mut player, mut shelf) = (false, None);
    for w in &words[..n] {
        let named = SHELVES.iter().find(|(_, forms)| is_in(w, forms));
        if is_in(w, PLAYER) {
            player = true;
        } else if let Some((named, _)) = named {
            if shelf.replace(*named).is_some() {
                return None;
            }
        } else if !is_in(w, FILLER) {
            return None;
        }
    }
    // «Запусти плеер» это открыть окно, а «запусти нашиды» уже слушать.
    let opens = is_in(verb, OPEN) && (shelf.is_none() || !is_in(verb, START));
    match (player, shelf) {
        (false, None) => None,
        _ if opens => Some(PlayerOp::Open(shelf)),
        _ if is_in(verb, START) => Some(PlayerOp::Play(shelf)),
        (true, None) if is_in(verb, CLOSE) => Some(PlayerOp::Close),
        _ => None,
    }
}

/// Название записи из «сабр джамиль в плеере» и «в плеере сабр джамиль».
fn title_in_player(rest: &str) -> Option<&str> {
    let words: Vec<(usize, &str)> = rest
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - rest.as_ptr() as usize, w))
        .collect();
    let player = words.iter().position(|(_, w)| is_in(w, PLAYER))?;
    // Перед «плеере» стоит «в», между ними бывает «моём» или «аудио».
    let from = words[..player]
        .iter()
        .rposition(|(_, w)| is_in(w, &["в"]))
        .filter(|from| player - from <= 2)?;
    let (at, last) = words[player];
    let (before, after) = (&rest[..words[from].0], &rest[at + last.len()..]);
    let title = match (before.trim(), after.trim()) {
        (title, "") | ("", title) => trim_edges(title),
        _ => return None,
    };
    (!title.is_empty()).then_some(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_is_asked_in_plain_words_and_nothing_else_is_taken() {
        let find = |title: &str| Some(PlayerOp::Find(Target::new(title)));
        let cases = [
            ("открой плеер", Some(PlayerOp::Open(None))),
            ("Запусти мне аудио плеер", Some(PlayerOp::Open(None))),
            (
                "открой плеер с нашидами",
                Some(PlayerOp::Open(Some(Shelf::Nasheeds))),
            ),
            ("включи плеер", Some(PlayerOp::Play(None))),
            ("включи нашиды", Some(PlayerOp::Play(Some(Shelf::Nasheeds)))),
            ("поставь коран", Some(PlayerOp::Play(Some(Shelf::Quran)))),
            (
                "запусти лекции в плеере",
                Some(PlayerOp::Play(Some(Shelf::Lectures))),
            ),
            (
                "включи избранное",
                Some(PlayerOp::Play(Some(Shelf::Starred))),
            ),
            ("закрой плеер", Some(PlayerOp::Close)),
            ("включи сабр джамиль в плеере", find("сабр джамиль")),
            ("найди в моём плеере Сабр джамиль", find("Сабр джамиль")),
            // Это другие просьбы.
            ("включи это в плеере", None),
            ("включи звук в плеере", None),
            ("поставь в плеере на паузу", None),
            ("включи нашиды на ютубе", None),
            ("включи лекцию о терпении", None),
            ("открой папку нашиды", None),
            ("открой проигрыватель windows media", None),
            ("закрой нашиды", None),
            ("включи звук", None),
            ("открой", None),
        ];
        for (phrase, want) in cases {
            assert_eq!(own_player_of(phrase), want, "{phrase}");
        }
    }
}
