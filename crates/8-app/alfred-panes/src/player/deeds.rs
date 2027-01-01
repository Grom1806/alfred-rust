//! Дело в плеере, сделанное словами: те же кнопки, закладки и строки, что под рукой.

use std::sync::Arc;

use serde_json::json;

use super::list::TABS;
use super::{Ask, Do, Player};
use crate::deed::{Deed, Deeds, Did, Outcome, pick, plain};
use crate::line::Say;
use crate::look::{Lay, Part};
use crate::own::loose::shift;
use crate::shelf::{Shown, Track};

/// Столько первых строк списка знает Альфред: больше в окно не помещается.
const KNOWN: usize = 20;
/// Место, с которого ещё не считается, что запись началась.
const START: f32 = 0.5;

/// Что видно в плеере.
#[derive(Debug, PartialEq)]
pub(super) struct Seen {
    title: Arc<str>,
    on: bool,
    /// Раздел или закладка, открытые в списке.
    section: &'static str,
    /// Название и кто читает.
    rows: Vec<[Arc<str>; 2]>,
}

/// Кнопка, которую назвали.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Go(bool),
    Next,
    Back,
    /// Звезда; `None`: наоборот тому, что есть.
    Star(Option<bool>),
}

/// Кнопка по словам. Просто «Избранное» это раздел, а «в избранное» уже звезда.
fn button(words: &[String]) -> Option<Button> {
    let has = |starts: &[&str]| {
        let is = |word: &String| starts.iter().any(|start| word.starts_with(start));
        words.iter().any(is)
    };
    let is_star = has(&["звезд", "star"]) || words.len() > 1 && has(&["избранн"]);
    Some(match () {
        () if is_star && has(&["убер", "убра", "сня", "unstar", "remove"]) => {
            Button::Star(Some(false))
        }
        () if is_star && has(&["избранн", "добав", "постав"]) => {
            Button::Star(Some(true))
        }
        () if is_star => Button::Star(None),
        () if words.len() > 1 => return None,
        () if has(&["следующ", "next"]) => Button::Next,
        () if has(&["предыдущ", "прошл", "prev"]) => Button::Back,
        () if has(&["игра", "пуск", "старт", "play", "start"]) => Button::Go(true),
        () if has(&["пауз", "стоп", "pause", "stop"]) => Button::Go(false),
        () => return None,
    })
}

/// Как строка списка называется целиком.
fn named(title: &str, author: &str) -> String {
    if author.is_empty() {
        title.to_owned()
    } else {
        format!("{title} · {author}")
    }
}

impl Player {
    /// Сделать словами то, что хозяин сделал бы рукой.
    pub fn does(&mut self, deeds: &Deeds) -> Outcome {
        let mut outcome = Outcome::default();
        for deed in deeds.all.iter().filter(|deed| !deed.is_outer()) {
            let did = self.does_one(deed);
            outcome.add(deed, did);
        }
        outcome
    }

    fn does_one(&mut self, deed: &Deed) -> Did {
        let has_track = self.deck.now().is_some();
        match deed {
            Deed::Go(on) => self.go(*on),
            Deed::Reset if has_track && self.at < START => Did::Same,
            Deed::Reset if has_track => self.moves(Do::Seek(0.0)),
            Deed::By(value) if has_track => match shift(value) {
                Some(secs) => self.moves(Do::By(secs as f32)),
                None => Did::No,
            },
            Deed::Scroll(way) if self.has_list() => self.list.scroll(*way),
            Deed::Press(name) => self.presses(name),
            _ => Did::No,
        }
    }

    fn go(&mut self, on: bool) -> Did {
        if self.on == on {
            return Did::Same;
        }
        self.act(if on { Do::Play } else { Do::Pause });
        if self.on == on { Did::Done } else { Did::No }
    }

    /// Перейти в другое место записи.
    fn moves(&mut self, to: Do) -> Did {
        let was = self.at;
        self.act(to);
        if (self.at - was).abs() < 0.01 {
            Did::Same
        } else {
            Did::Done
        }
    }

    /// Открыт ли в окне список: вид мог его спрятать, а без записей там приглашение.
    fn has_list(&self) -> bool {
        let is_only = self.look.lay == Some(Lay::Only);
        !is_only && !self.look.hides(Part::List) && self.deck.now().is_some()
    }

    fn presses(&mut self, name: &str) -> Did {
        let kinds = ["раздел", "вкладк", "закладк", "кнопк", "запис", "строк"];
        let words = plain(name);
        let is_kind = |word: &String| kinds.iter().any(|kind| word.starts_with(kind));
        // «Раздел лекции»: раздел это уже не имя. Но «Записи» это имя закладки.
        let mut asked: Vec<_> = words.iter().filter(|w| !is_kind(w)).cloned().collect();
        if asked.is_empty() {
            asked = words;
        }
        if let Some(button) = button(&asked) {
            return self.push(button);
        }
        if !self.has_list() {
            return Did::No;
        }
        let asked = asked.join(" ");
        if let Some(tab) = pick(&asked, TABS.into_iter()) {
            return done(self.list.turn_to(tab));
        }
        let sections = Shown::ALL.map(Shown::name);
        if let Some(shown) = pick(&asked, sections.into_iter()) {
            let is_new = Shown::ALL.get(shown).copied();
            let is_new = is_new.is_some_and(|shown| self.list.turn_to_shown(shown));
            if is_new {
                self.asks.push(Ask::Save);
            }
            return done(is_new);
        }
        self.press_row(name)
    }

    fn push(&mut self, button: Button) -> Did {
        let Some(is_starred) = self.deck.now().map(|track| track.star) else {
            return match button {
                Button::Go(on) => self.go(on),
                _ => Did::No,
            };
        };
        match button {
            Button::Go(on) => self.go(on),
            Button::Star(on) => {
                let on = on.unwrap_or(!is_starred);
                self.act(Do::Star(on));
                done(on != is_starred)
            }
            Button::Next | Button::Back => {
                let (count, turn) = (self.count, self.turn);
                self.act(if button == Button::Next {
                    Do::Next
                } else {
                    Do::Back
                });
                // Следующей записи может и не быть.
                if (count, turn) == (self.count, self.turn) {
                    Did::No
                } else {
                    Did::Done
                }
            }
        }
    }

    /// Строка открытого списка: по названию, по названию вместе с тем, кто читает, и по номеру.
    fn press_row(&mut self, name: &str) -> Did {
        let rows = self.open_rows();
        let full: Vec<_> = rows.iter().map(|t| named(&t.title, &t.author)).collect();
        let at = pick(name, rows.iter().map(|track| &*track.title))
            .or_else(|| pick(name, full.iter().map(|name| &**name)))
            .or_else(|| {
                let at = name.trim().parse::<usize>().ok()?.checked_sub(1)?;
                (at < rows.len()).then_some(at)
            });
        let Some(at) = at else { return Did::No };
        let path = rows.get(at).map(|track| Arc::clone(&track.path));
        if self.deck.now().map(|track| &track.path) == path.as_ref() {
            // Рука на играющей строке ставит паузу, а словами просят, чтобы играло.
            return self.go(true);
        }
        self.play_row(at);
        Did::Done
    }

    /// Что видно в плеере, если с прошлого раза оно сменилось.
    pub fn listed(&mut self) -> Option<Say> {
        let title = self.deck.now().map(|track| Arc::clone(&track.title));
        let (on, has_list) = (self.on, self.has_list());
        let section = match self.list.tab() {
            _ if !has_list => "",
            0 => TABS[0],
            _ => self.list.shown().name(),
        };
        let row = |track: &Track| [Arc::clone(&track.title), Arc::clone(&track.author)];
        let known = if has_list { KNOWN } else { 0 };
        let rows = self.open_rows().iter().take(known).map(row).collect();
        let seen = Seen {
            title: title.unwrap_or_default(),
            on,
            section,
            rows,
        };
        if self.list.seen.as_ref() == Some(&seen) {
            return None;
        }
        let rows = seen.rows.iter().map(|[title, author]| named(title, author));
        let said = Say::Listed(json!({
            "title": &*seen.title,
            "on": seen.on,
            "section": seen.section,
            "rows": rows.collect::<Vec<_>>(),
        }));
        self.list.seen = Some(seen);
        Some(said)
    }
}

fn done(is_new: bool) -> Did {
    if is_new { Did::Done } else { Did::Same }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::look::Look;
    use crate::player::Saved;

    #[test]
    fn words_press_what_is_seen_in_the_player() {
        let home = std::env::temp_dir().join(format!("alfred-hands-{}", std::process::id()));
        for (folder, names) in [
            ("Нашиды", ["Рассвет.mp3", "Тихий вечер.mp3", "Дорога.mp3"]),
            (
                "Лекции",
                ["О терпении.mp3", "О времени.mp3", "О соседях.mp3"],
            ),
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            for name in names {
                std::fs::write(home.join(folder).join(name), b"").unwrap();
            }
        }
        let mut player = Player::new(&home, Saved::default(), Look::default());
        std::fs::remove_dir_all(home).unwrap();
        let does = |player: &mut Player, line: Value| {
            let done = player.does(&serde_json::from_value(line).unwrap());
            (done.changed, done.missed)
        };
        let now = |player: &Player| player.now().unwrap().0.title.to_string();
        let seen = |player: &mut Player| match player.listed() {
            Some(Say::Listed(seen)) => seen,
            _ => Value::Null,
        };
        let known = seen(&mut player);
        assert_eq!(
            (&known["section"], &known["on"]),
            (&json!("Дальше"), &json!(false))
        );
        assert_eq!(seen(&mut player), Value::Null);
        // Раздел, строка по слову, следующая и та же строка ещё раз: словами её не останавливают.
        assert!(does(&mut player, json!({"press": "лекции"})).0);
        let rows = seen(&mut player)["rows"].clone();
        assert_eq!(rows, json!(["О времени", "О соседях", "О терпении"]));
        assert!(does(&mut player, json!({"press": "соседях"})).0 && player.is_on());
        assert_eq!(now(&player), "О соседях");
        let same = does(&mut player, json!({"press": "2"}));
        assert_eq!((same, player.is_on()), ((false, Vec::new()), true));
        assert!(does(&mut player, json!({"press": "следующая"})).0);
        assert_eq!(now(&player), "О терпении");
        // Дальше ничего нет, и чужой строки нет.
        let (is_new, missed) = does(&mut player, json!({"press": ["следующая", "Рассвет"]}));
        assert_eq!(
            (is_new, missed.len(), now(&player)),
            (false, 2, "О терпении".to_owned())
        );
        assert!(does(&mut player, json!({"press": "звезда"})).0);
        assert!(does(&mut player, json!({"press": "Избранное"})).0);
        assert_eq!(seen(&mut player)["rows"], json!(["О терпении"]));
        assert_eq!(
            does(&mut player, json!({"press": "в избранное"})),
            (false, Vec::new())
        );
        assert!(does(&mut player, json!({"pause": true})).0 && !player.is_on());
    }
}
