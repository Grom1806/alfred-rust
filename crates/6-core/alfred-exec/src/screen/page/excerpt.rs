//! Какая часть длинной страницы уходит мозгу.
//!
//! Сперва начало и места со словами просьбы. Но спрашивают по-русски, а страница бывает немецкой или
//! называет то же другим словом, поэтому остальные места мозг просит сам, словами страницы
//! ([`LongPage`]).

use alfred_domain::SITE_MARK;

use super::ask::subject;
use super::{STUDY_RULE, TELL_RULE, UNSHOWN};
use crate::screen::ScreenBuilt;

/// Начало страницы, которое видно всегда: о чём она.
const HEAD_CHARS: usize = 4000;
/// Кусок страницы, который берётся или пропускается целиком.
const PIECE_CHARS: usize = 600;
/// Столько знаков страницы приходит на слова мозга.
const LOOK_CHARS: usize = 12_000;
/// Столько раз за просьбу мозг называет слова: ответа может и не быть.
const LOOKS: u8 = 2;

/// Текст для мозга.
pub(super) struct Shown {
    pub(super) text: String,
    /// Показано не всё.
    pub(super) parts: bool,
}

/// Начало страницы.
pub(super) fn start(text: &str, max: usize) -> Shown {
    Shown {
        text: text.chars().take(max).collect(),
        parts: text.chars().count() > max,
    }
}

/// Начало и те места, где стоят слова просьбы, по порядку страницы. Таких нет: просто начало.
pub(super) fn about(text: &str, wish: &str, max: usize) -> Shown {
    let chars: Vec<char> = text.chars().collect();
    let words = subject(wish);
    if chars.len() <= max || words.is_empty() {
        return start(text, max);
    }
    let (head, rest) = chars.split_at(HEAD_CHARS.min(chars.len()));
    let room = max.saturating_sub(HEAD_CHARS) / PIECE_CHARS;
    let Some(found) = places(rest, &words, room) else {
        return start(text, max);
    };
    let mut shown: String = head.iter().collect();
    shown.push_str(&found);
    Shown {
        text: shown,
        parts: true,
    }
}

/// Места `text`, где стоят слова `words`, по порядку страницы, не больше `room` кусков.
fn places(text: &[char], words: &[String], room: usize) -> Option<String> {
    let pieces: Vec<String> = text.chunks(PIECE_CHARS).map(String::from_iter).collect();
    // Слово на стыке кусков видно в обоих: сосед справа добавляется к проверке.
    let score = |at: usize| {
        let next = pieces.get(at + 1).map_or("", String::as_str);
        let low = format!("{}{next}", pieces[at])
            .to_lowercase()
            .replace('ё', "е");
        words.iter().filter(|w| low.contains(w.as_str())).count()
    };
    let mut best: Vec<(usize, usize)> = (0..pieces.len())
        .map(|at| (score(at), at))
        .filter(|(n, _)| *n > 0)
        .collect();
    if best.is_empty() {
        return None;
    }
    best.sort_by_key(|&(n, at)| (std::cmp::Reverse(n), at));
    // Вместе с соседом справа: ответ стоит после слов вопроса.
    let mut taken: Vec<usize> = Vec::new();
    for at in best.into_iter().flat_map(|(_, at)| [at, at + 1]) {
        if taken.len() < room && at < pieces.len() && !taken.contains(&at) {
            taken.push(at);
        }
    }
    taken.sort_unstable();
    let mut shown = String::new();
    let mut last = None;
    for at in taken {
        if at != last.map_or(0, |l: usize| l + 1) {
            shown.push_str(" … ");
        }
        shown.push_str(&pieces[at]);
        last = Some(at);
    }
    shown.push_str(" …");
    Some(shown)
}

/// Вся длинная страница, которую мозг увидел не целиком. Живёт, пока он отвечает на эту просьбу.
#[derive(Clone, PartialEq, Eq)]
pub struct LongPage {
    text: Box<[char]>,
    /// Прочитано не до конца страницы.
    cut: bool,
    looks: u8,
}

impl std::fmt::Debug for LongPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LongPage(…)")
    }
}

impl LongPage {
    pub(super) fn new(text: &str, cut: bool) -> Self {
        Self {
            text: text.chars().collect(),
            cut,
            looks: LOOKS,
        }
    }

    /// Можно ли ещё спросить другие места.
    #[must_use]
    pub const fn has_more(&self) -> bool {
        self.looks > 0
    }

    /// Экран с местами страницы, где стоят слова мозга `said`. `None`: больше не смотрим.
    pub fn look(&mut self, said: &str) -> Option<ScreenBuilt> {
        self.looks = self.looks.checked_sub(1)?;
        let again = if self.has_more() {
            "ответа нет и здесь: ещё один `look` с другими словами"
        } else {
            "ответа нет и здесь: так и скажи"
        };
        let found = places(&self.text, &stems(said), LOOK_CHARS / PIECE_CHARS);
        let full = found.map_or_else(
            || {
                let none = if self.cut {
                    "страница очень длинная, прочитано только начало, и в нём таких слов нет: не говори, \
                     что их нет на странице, поищи их `find_on_page`"
                } else {
                    "таких слов на странице нет"
                };
                format!("{SITE_MARK}\n{none}; {again}\n")
            },
            |found| {
                format!(
                    "{SITE_MARK}\nместа той же страницы с этими словами (пропуски отмечены …): \
                     {TELL_RULE}. {STUDY_RULE}\n{again}\n{found}"
                )
            },
        );
        Some(ScreenBuilt {
            full,
            redacted: UNSHOWN.to_owned(),
            app: None,
            elements: 0,
            took: std::time::Duration::ZERO,
            image: None,
        })
    }
}

/// Начала слов, которые назвал мозг, на любом языке. Короткое слово страницы («Uni», «1386») он
/// называет не случайно.
fn stems(said: &str) -> Vec<String> {
    /// Короче этого слово есть в каждом куске.
    const MIN: usize = 3;
    /// Столько первых букв узнают слово в другой форме.
    const STEM: usize = 6;
    said.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= MIN)
        .map(|w| w.chars().take(STEM).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{LongPage, about};

    #[test]
    fn a_long_page_is_shown_where_the_answer_is() {
        let filler = "Обычные слова урока. ".repeat(2000);
        let page = format!("Урок 5. {filler}Срок сдачи: 14 января. {filler}");
        let found = about(&page, "найди на странице срок сдачи", 24_000);
        assert!(found.parts && found.text.starts_with("Урок 5."));
        assert!(found.text.contains("14 января"));
        assert!(found.text.chars().count() < 24_100);
        let whole = about(&page, "о чём эта страница", 24_000);
        assert!(whole.parts && !whole.text.contains("14 января"));
        assert!(!about("Срок 14 января", "какой тут срок", 24_000).parts);
    }

    /// Спросили по-русски, а страница немецкая: место находят слова мозга.
    #[test]
    fn the_brain_finds_the_place_by_the_words_of_the_page() {
        let filler = "Die Stadt liegt am Fluss und ist alt. ".repeat(2500);
        let page = format!("Heidelberg. {filler}Einwohnerzahl: 162.273 (2023). {filler}");
        assert!(
            !about(&page, "сколько там жителей", 24_000)
                .text
                .contains("162.273")
        );
        let mut half = LongPage::new(&page, true);
        let none = half.look("Bürgermeister").map(|s| s.full);
        assert!(none.is_some_and(|s| s.contains("только начало")));
        let mut long = LongPage::new(&page, false);
        let found = long.look("Einwohner Bevölkerung").map(|s| s.full);
        let found = found.unwrap_or_default();
        assert!(found.contains("162.273") && found.chars().count() < 14_000);
        assert!(
            long.look("Bürgermeister")
                .is_some_and(|s| s.full.contains("таких слов на странице нет"))
        );
        assert_eq!(long.look("Einwohner"), None);
    }
}
