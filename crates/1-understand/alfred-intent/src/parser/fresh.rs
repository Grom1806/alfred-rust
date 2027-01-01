//! Новое окно браузера и окно инкогнито: «открой новое окно хрома», «хром в режиме инкогнито».
//!
//! Названный браузер сначала открывается, а его окно остаётся продолжением: клавиши получает
//! программа впереди. «Открой ютуб в новом окне» это сайт сразу в своём окне. Без названия это просьба к ней же; не знает она такой, решает мозг.

use alfred_domain::{ActionKind, AppCmd, Reversibility, Target, WebTabOp, is_browser};

use super::front::words_of;
use super::row::from_here;
use super::{MIN_CONFIDENCE_CLOSE, Parser};
use crate::Parsed;
use crate::normalize::eq_fold;

const ASK: &[&str] = &[
    "открой",
    "откройте",
    "открыть",
    "запусти",
    "запустить",
    "создай",
    "создать",
    "сделай",
    "включи",
    "включить",
];
const FRESH: &[&str] = &["новое", "новом", "еще"];
const SECRET: &[&str] = &[
    "инкогнито",
    "приватное",
    "приватном",
    "приватную",
    "приватная",
    "приватной",
    "приватный",
];
const WINDOW: &[&str] = &["окно", "окне"];
const AROUND: &[&str] = &[
    "в",
    "во",
    "мне",
    "одно",
    "одну",
    "новую",
    "новая",
    "новой",
    "вкладку",
    "вкладка",
    "вкладке",
    "режим",
    "режиме",
];

fn is_in(word: &str, list: &[&str]) -> bool {
    list.iter().any(|w| eq_fold(word, w))
}

/// Какого окна просят эти слова: команда из пакета браузеров.
fn asked(words: &[&str]) -> Option<&'static str> {
    let has = |list: &[&str]| words.iter().any(|w| is_in(w, list));
    if has(SECRET) {
        return Some("incognito");
    }
    (has(WINDOW) && has(FRESH)).then_some("new_window")
}

impl Parser {
    /// Новое окно или окно инкогнито; каждое слово вокруг знакомо, иначе это другая просьба.
    pub(super) fn fresh_window<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let words = words_of(text);
        let command = asked(&words)?;
        let known = |w: &&str| {
            [ASK, FRESH, SECRET, WINDOW, AROUND]
                .iter()
                .any(|l| is_in(w, l))
        };
        let Some(from) = words.iter().position(|w| !known(w)) else {
            return Some(Parsed {
                kind: ActionKind::AppCommand {
                    cmd: Box::new(AppCmd {
                        app: None,
                        command: command.into(),
                        arg: None,
                        risk: Reversibility::default(),
                    }),
                },
                tail: None,
                confidence: 1.0,
            });
        };
        let to = words.iter().rposition(|w| !known(w))? + 1;
        let app = self
            .app_named(&words[from..to], MIN_CONFIDENCE_CLOSE)
            .filter(|_| self.guess.is_none());
        let Some(app) = app else {
            return self.site_in_window(&words[from..to], command);
        };
        if !is_browser(app.as_str()) {
            return None;
        }
        // «Открой хром в режиме инкогнито» или «открой новое окно хрома»: по ту сторону имени.
        let tail = if asked(&words[to..]).is_some() {
            from_here(text, words[to])
        } else {
            let before = &words[words.iter().position(|w| !is_in(w, ASK))?..from];
            asked(before).filter(|_| to == words.len())?;
            let (first, last) = (before.first()?, before.last()?);
            let start = first.as_ptr() as usize - text.as_ptr() as usize;
            let end = last.as_ptr() as usize - text.as_ptr() as usize + last.len();
            &text[start..end]
        };
        Some(Parsed {
            kind: ActionKind::OpenApp { app },
            tail: Some(tail),
            confidence: 1.0,
        })
    }

    /// Сайт сразу в новом или частном окне: название из таблицы или адрес, и больше ничего.
    fn site_in_window<'a>(&mut self, name: &[&str], command: &str) -> Option<Parsed<'a>> {
        self.guess = None;
        let name: Vec<&str> = name
            .iter()
            .copied()
            .filter(|w| !is_in(w, &["на", "сайт", "сайта", "страницу"]))
            .collect();
        let site = match name[..] {
            [address] if address.contains('.') => Target::new(&crate::sites::site_url(address)?),
            _ => match self.site_by_ear(&name.join(" "))?.0 {
                ActionKind::OpenSite { site } => site,
                _ => return None,
            },
        };
        Some(Parsed {
            kind: ActionKind::WebTab {
                op: WebTabOp::OpenIn {
                    site,
                    private: command == "incognito",
                },
            },
            tail: None,
            confidence: 1.0,
        })
    }
}
