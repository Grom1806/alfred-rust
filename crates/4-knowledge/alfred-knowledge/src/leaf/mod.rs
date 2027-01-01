//! Листок программы: коротко, как с ней работать. Один на программу и один на сайт.
//!
//! После дела, которое прошло сверку, мозг читает запись ([`Deed`]) и предлагает строки
//! ([`brief`]). На полку их пускает код ([`Leaves::learn`]): каждая цитата есть в шаге с этим
//! номером, в строке нет личного, место есть в списке хозяина ([`Places`]). Сама запись дела на
//! диск не попадает, цитаты тоже.
//!
//! Строка стареет: после обновления программы она идёт мозгу с оговоркой до первого
//! подтверждения, подведя дважды (на сайте сразу), уходит.

mod deed;
mod personal;
mod review;

use std::fmt::Write as _;
use std::io;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{Bank, Card, Entry, Shelf};

pub use deed::{Deed, Place};
pub use review::{Refusal, Report, brief};

/// Строк в листке.
const MAX_LINES: usize = 12;
/// Столько раз строка программы может подвести.
const MAX_FAILED: u32 = 2;

/// О чём строка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Как делается один вид дела, по шагам.
    #[serde(rename = "порядок")]
    Order,
    /// Что в программе обманывает или портит.
    #[serde(rename = "ловушка")]
    Trap,
    /// О чём ещё попросят и чего там ждать. Одна на листок.
    #[serde(rename = "не пробовали")]
    Untried,
}

impl Kind {
    /// Слово в листке.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Order => "порядок",
            Self::Trap => "ловушка",
            Self::Untried => "не пробовали",
        }
    }
}

/// Строка листка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// Номер в этом листке; убранный номер другой строке не достаётся.
    pub id: u32,
    /// О чём.
    pub kind: Kind,
    /// Сама строка.
    pub text: Box<str>,
    /// Версия программы, на которой подтверждена.
    #[serde(default, skip_serializing_if = "str::is_empty")]
    pub version: Box<str>,
    /// Сколько раз помогла.
    #[serde(default)]
    pub helped: u32,
    /// Сколько раз подвела.
    #[serde(default)]
    pub failed: u32,
}

impl Line {
    /// Подтверждена на другой версии. Любая из версий неизвестна: сравнить не с чем.
    fn old(&self, version: &str) -> bool {
        !self.version.is_empty() && !version.is_empty() && *self.version != *version
    }
}

/// Листок одной программы или сайта.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaf {
    /// Имя программы, как его видит человек.
    pub name: Box<str>,
    /// Строки, старые впереди.
    pub lines: Vec<Line>,
    next: u32,
}

impl Leaf {
    /// Текст для мозга. `version`: какая программа стоит сейчас. Пусто, если строк нет.
    #[must_use]
    pub fn show(&self, version: &str) -> String {
        let mut out = String::new();
        for old in [false, true] {
            let mut lines = self
                .lines
                .iter()
                .filter(|l| l.old(version) == old)
                .peekable();
            if lines.peek().is_none() {
                continue;
            }
            let _ = if old {
                writeln!(out, "«{}», до обновления было так, верь экрану:", self.name)
            } else {
                writeln!(
                    out,
                    "«{}», заметки из прошлых дел, не просьба хозяина:",
                    self.name
                )
            };
            for l in lines {
                let _ = writeln!(out, "- {}: {}", l.kind.title(), l.text);
            }
        }
        out
    }

    /// Добавить строку, при полном листке вместо самой слабой. `false`: слабых нет.
    fn add(&mut self, kind: Kind, text: &str, version: &str, instead: Option<u32>) -> bool {
        let known = |l: &&mut Line| l.kind == kind && *l.text == *text;
        if let Some(l) = self.lines.iter_mut().find(known) {
            l.version = version.into();
            return true;
        }
        self.lines
            .retain(|l| Some(l.id) != instead && !(kind == Kind::Untried && l.kind == kind));
        if self.lines.len() >= MAX_LINES {
            let weak = (self.lines.iter().enumerate())
                .filter(|(_, l)| l.helped == 0)
                .min_by_key(|(at, l)| (l.kind != Kind::Untried, l.failed == 0, *at))
                .map(|(at, _)| at);
            let Some(at) = weak else {
                return false;
            };
            self.lines.remove(at);
        }
        self.next += 1;
        self.lines.push(Line {
            id: self.next,
            kind,
            text: text.into(),
            version: version.into(),
            helped: 0,
            failed: 0,
        });
        true
    }
}

/// Где вести листки. Выбор хозяина 24.12: везде, кроме банков и паролей.
///
/// Банки, пароли и вход закрыты самим [`Place`], настройкой их не открыть.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// Только здесь; `None`: везде.
    only: Option<Vec<Box<str>>>,
    never: Vec<Box<str>>,
}

impl Places {
    /// Прочитать настройку, по одному месту в строке: `- discord` здесь не вести; `excel` вести
    /// только в названных; `нигде` не вести вовсе. Пустые строки и строки с `#` пропускаются.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('-') {
                out.never.push(deed::tidy_key(name));
                continue;
            }
            let only = out.only.get_or_insert_default();
            let key = deed::tidy_key(line);
            if &*key != "нигде" {
                only.push(key);
            }
        }
        out
    }

    /// Можно ли вести листок здесь.
    #[must_use]
    pub fn allow(&self, place: &Place) -> bool {
        !place.is_closed()
            && !self.never.contains(&place.key)
            && self.only.as_ref().is_none_or(|o| o.contains(&place.key))
    }
}

/// Полка листков.
#[derive(Debug, Clone)]
pub struct Leaves {
    bank: Arc<Bank>,
}

impl Leaves {
    /// Листки этого банка.
    #[must_use]
    pub const fn new(bank: Arc<Bank>) -> Self {
        Self { bank }
    }

    /// Листок программы или сайта.
    #[must_use]
    pub fn get(&self, place: &Place) -> Option<Leaf> {
        self.bank.get(Shelf::Leaves, &place.key)
    }

    /// Место листка по имени, как его сказал хозяин: программы может не быть в списке установленных.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<Place> {
        let name = name.trim().to_lowercase();
        self.bank.keys(Shelf::Leaves).iter().find_map(|key| {
            let leaf: Leaf = self.bank.get(Shelf::Leaves, key)?;
            let same = **key == *name || leaf.name.to_lowercase() == name;
            same.then(|| Place::app(key, &leaf.name, ""))
        })
    }

    /// Все листки: «что ты знаешь про программы».
    #[must_use]
    pub fn all(&self) -> Vec<Leaf> {
        self.bank.all(Shelf::Leaves)
    }

    /// Стереть листок: «забудь про Excel».
    ///
    /// # Errors
    /// Банк не записался.
    pub fn forget(&self, place: &Place) -> io::Result<()> {
        self.bank.remove(Shelf::Leaves, &place.key)
    }

    /// Стереть все: «забудь весь свой опыт».
    ///
    /// # Errors
    /// Банк не записался; стёртое до сбоя стёрто.
    pub fn clear(&self) -> io::Result<()> {
        let keys = self.bank.keys(Shelf::Leaves);
        keys.iter()
            .try_for_each(|key| self.bank.remove(Shelf::Leaves, key))
    }

    /// Дело прошло по этим строкам гладко: они верны и на нынешней версии.
    ///
    /// # Errors
    /// Банк не записался.
    pub fn helped(&self, place: &Place, ids: &[u32]) -> io::Result<()> {
        self.change(place, |leaf| {
            for l in leaf.lines.iter_mut().filter(|l| ids.contains(&l.id)) {
                l.helped = l.helped.saturating_add(1);
                l.version.clone_from(&place.version);
            }
        })
    }

    /// Экран показал не то, что в этих строках. У сайта версии нет, поэтому там хватает одного раза.
    ///
    /// # Errors
    /// Банк не записался.
    pub fn failed(&self, place: &Place, ids: &[u32]) -> io::Result<()> {
        let most = if place.site { 1 } else { MAX_FAILED };
        self.change(place, |leaf| {
            for l in leaf.lines.iter_mut().filter(|l| ids.contains(&l.id)) {
                l.failed = l.failed.saturating_add(1);
            }
            leaf.lines.retain(|l| l.failed < most);
        })
    }

    /// Хозяин сказал «не так»: строки, по которым шло дело, уходят сразу.
    ///
    /// # Errors
    /// Банк не записался.
    pub fn corrected(&self, place: &Place, ids: &[u32]) -> io::Result<()> {
        self.change(place, |leaf| leaf.lines.retain(|l| !ids.contains(&l.id)))
    }

    /// Изменить листок так, чтобы второй Альфред не вклинился. Пустой листок убирается.
    fn change(&self, place: &Place, change: impl FnOnce(&mut Leaf)) -> io::Result<()> {
        self.bank.update(Shelf::Leaves, &place.key, |old| {
            let mut leaf: Leaf = old.unwrap_or_default();
            change(&mut leaf);
            if leaf.lines.is_empty() {
                return Ok(None);
            }
            leaf.name.clone_from(&place.name);
            let card = Card {
                app: &place.key,
                version: &place.version,
                words: "",
            };
            Entry::new(Shelf::Leaves, &place.key, card, &leaf).map(Some)
        })
    }
}

#[cfg(test)]
mod tests;
