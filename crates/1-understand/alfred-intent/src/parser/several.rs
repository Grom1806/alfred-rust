//! Несколько программ одной просьбой: «открой телеграм, дискорд и хром», «сверни ворд и эксель».
//!
//! Названия разделяет запятая, «и» или ничего. Просьба понята, только если каждое целиком и точно
//! называет установленную программу: «открой войну и мир» и «открой ворд, документ про отпуск»
//! сюда не относятся. Открывать можно и известные сайты: «открой хром и ютуб». Без разделителя
//! годятся лишь полные названия: «клод код» это не Claude и
//! Visual Studio Code, а одна программа. Исполняется по одной: первая сейчас, остальные остаются
//! продолжением без глагола, и глагол у них тот же ([`Parser::same_for`]).

use alfred_domain::{ActionKind, AppId, SystemOp, Target};

use super::front::words_of;
use super::row::from_here;
use super::{MIN_CONFIDENCE_CLOSE, Parser};
use crate::Parsed;
use crate::command::{Verb, command};
use crate::compound;
use crate::normalize::eq_fold;
use crate::sites::known_site_url;

/// Больше программ одной фразой не называют.
const MAX_APPS: usize = 6;
/// Самое длинное имя, слов.
const MAX_NAME: usize = 4;
/// Слова между названиями.
pub(super) const BETWEEN: &[&str] = &["и", "а", "также", "еще", "плюс"];

fn deed(verb: Verb, app: AppId) -> ActionKind {
    match verb {
        Verb::Open => ActionKind::OpenApp { app },
        Verb::Close => ActionKind::CloseApp { app },
        Verb::Minimize => ActionKind::MinimizeApp { app },
        Verb::Maximize => ActionKind::MaximizeApp { app },
        Verb::Focus => ActionKind::FocusApp { app },
    }
}

const fn verb_of(kind: &ActionKind) -> Option<Verb> {
    Some(match kind {
        ActionKind::OpenApp { .. } | ActionKind::OpenSite { .. } => Verb::Open,
        ActionKind::CloseApp { .. } => Verb::Close,
        ActionKind::MinimizeApp { .. } => Verb::Minimize,
        ActionKind::MaximizeApp { .. } => Verb::Maximize,
        // «Сверни всё, кроме хрома»: после «кроме» те, кто остаётся на виду.
        ActionKind::FocusApp { .. }
        | ActionKind::System {
            op: SystemOp::ShowDesktop,
        } => Verb::Focus,
        _ => return None,
    })
}

impl Parser {
    /// «Открой телеграм, дискорд и хром»: первая программа, а остальные продолжением.
    pub(super) fn several_apps<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let asked = command(text)?;
        self.apps_in_row(asked.verb, asked.rest)
            .filter(|(_, more)| *more)
            .map(|(parsed, _)| parsed)
    }

    /// «Сверни всё, кроме хрома и телеграма»: сворачиваются все окна, а названные программы остаются
    /// продолжением и возвращаются вперёд.
    pub(super) fn all_but<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let words = words_of(text);
        let at = words.iter().position(|w| eq_fold(w, "кроме"))?;
        let named = from_here(text, words.get(at + 1)?);
        if !super::world::hides_all(&words[..at]) {
            return None;
        }
        self.apps_in_row(Verb::Focus, named)?;
        Some(Parsed {
            kind: ActionKind::System {
                op: SystemOp::ShowDesktop,
            },
            tail: Some(named),
            confidence: 1.0,
        })
    }

    /// Продолжение прошлой части просьбы `before` одними названиями: «… дискорд и хром».
    pub fn same_for<'a>(&mut self, before: &ActionKind, text: &'a str) -> Option<Parsed<'a>> {
        self.apps_in_row(verb_of(before)?, text).map(|(p, _)| p)
    }

    /// Первая программа из ряда названий и есть ли за ней другие. `None`: хоть одно слово не
    /// имя программы или имя лишь похоже.
    fn apps_in_row<'a>(&mut self, verb: Verb, text: &'a str) -> Option<(Parsed<'a>, bool)> {
        let (said, after) = compound::split(text);
        let words = words_of(said);
        let between = |w: &str| BETWEEN.iter().any(|b| eq_fold(w, b));
        let end = |w: &str| w.as_ptr() as usize + w.len() - said.as_ptr() as usize;
        let mut found: Vec<(ActionKind, usize)> = Vec::new();
        // Чем кончилось прошлое название и полное ли оно; `None`: дальше стоит разделитель.
        let mut close: Option<(usize, bool)> = None;
        let mut i = 0;
        while i < words.len() {
            if between(words[i]) {
                close = None;
                i += 1;
                continue;
            }
            let longest = MAX_NAME.min(words.len() - i);
            // «Хром и» по звучанию тоже хром, но «и» здесь отделяет следующее название.
            let ((kind, whole), used) = (1..=longest)
                .rev()
                .filter(|n| !between(words[i + n - 1]))
                .find_map(|n| Some((self.one_in_row(verb, &words[i..i + n])?, n)))?;
            let stuck = close.filter(|(at, _)| !said[*at..end(words[i])].contains(','));
            if stuck.is_some_and(|(_, before)| !(before && whole)) {
                return None;
            }
            found.push((kind, i));
            i += used;
            close = Some((end(words[i - 1]), whole));
        }
        if found.len() > MAX_APPS {
            return None;
        }
        // Догадка осталась от последнего имени, а исполняется первое: каждое здесь точное.
        self.guess = None;
        let next = found.get(1).map(|(_, at)| from_here(text, words[*at]));
        let (kind, _) = found.into_iter().next()?;
        let parsed = Parsed {
            kind,
            tail: next.or(after),
            confidence: 1.0,
        };
        Some((parsed, next.is_some()))
    }

    /// Дело над одним названием из ряда и полное ли оно. Имя, которое лишь похоже, не годится, а
    /// сайт отделяют всегда: «открой в браузере ютуб» это одно дело.
    fn one_in_row(&mut self, verb: Verb, name: &[&str]) -> Option<(ActionKind, bool)> {
        if let Some(app) = self.app_named(name, MIN_CONFIDENCE_CLOSE) {
            let title = self.catalog.display(&app).unwrap_or_default();
            let whole = name.len() >= title.split_whitespace().count();
            return self.guess.is_none().then(|| (deed(verb, app), whole));
        }
        let url = known_site_url(&name.join(" ")).filter(|_| matches!(verb, Verb::Open))?;
        let site = Target::new(url);
        Some((ActionKind::OpenSite { site }, false))
    }
}
