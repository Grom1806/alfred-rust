//! Умение самого Альфреда, которое мозг узнал по смыслу: `own voice softer` вместо «сделай голос
//! поспокойнее».
//!
//! План ничего не исполняет. Он отдаёт вызывающему готовую фразу ([`Rounds::take_own`]), и та идёт
//! обычной дорогой, как сказанная хозяином: со всеми вопросами и отказами.

use alfred_desktop::Desktop;
use alfred_domain::Origin;
use alfred_exec::{Clock, IntentLog};
use alfred_fuzzy::same_name;
use alfred_plan::OwnSkill;

use super::{Rounds, Run};
use crate::TurnEngine;
use crate::provenance::in_his_words;

/// Просьба мозга к умению кода.
#[derive(Debug, Default)]
pub(super) struct Own {
    /// Вызывающий умеет исполнить фразу: строка `own` своя, а не лишняя.
    allowed: bool,
    /// Все фразы, которые мозг назвал в этом деле, и те, что уже забрали.
    named: Vec<Box<str>>,
    phrases: Vec<Box<str>>,
    /// Рядом мозг просил и страницу: одним умением просьба не исполнена, хозяин ждёт ответа.
    pub(super) reads: bool,
}

/// Больше умений одной просьбой не называют.
const MAX_OWN: usize = 3;

impl Rounds {
    /// Дело, в котором мозг может позвать умение самого Альфреда.
    #[must_use]
    pub fn with_own(mut self) -> Self {
        self.own.allowed = true;
        self
    }

    /// Забрать фразу умения, которое выбрал мозг. Их может быть несколько: «говори тише и
    /// помедленнее»; по одной, в его порядке.
    pub fn take_own(&mut self) -> Option<Box<str>> {
        self.take_own_if(|_| true)
    }

    /// Забрать первую фразу, если она подходит: голос меняют до ответа, а не после него.
    pub fn take_own_if(&mut self, fits: impl FnOnce(&str) -> bool) -> Option<Box<str>> {
        let first = self.own.phrases.first()?;
        fits(first).then(|| self.own.phrases.remove(0))
    }

    /// Было ли в деле умение кода: планом мозга такая просьба целиком не описана.
    #[must_use]
    pub const fn named_own(&self) -> bool {
        !self.own.named.is_empty()
    }
}

impl Run<'_> {
    /// Вся просьба об умении кода: молчание плана здесь и есть ответ.
    pub(super) fn is_own(&self) -> bool {
        self.wants_own() && self.rounds.as_ref().is_some_and(|r| !r.own.reads)
    }

    pub(super) fn wants_own(&self) -> bool {
        self.rounds
            .as_ref()
            .is_some_and(|r| !r.own.phrases.is_empty())
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Вся ли просьба была об умении, которое мозг назвал последним. «Говори тише и открой ютуб» это
    /// ещё и дело: запомнить такие слова за умением нельзя.
    #[must_use]
    pub const fn own_was_alone(&self) -> bool {
        self.own_alone.get()
    }

    /// Строка `own …`. Слушаемся, пока мозг не читал чужого (голос и вид можно и после), и имя сайта
    /// или программы должен был назвать сам хозяин. `false`: строка лишняя.
    pub(super) fn own_line(&self, skill: &OwnSkill, run: &mut Run<'_>) -> bool {
        let fresh = run.origin
            == Origin::Model {
                foreign_seen: false,
            };
        let named = skill.name().is_none_or(|name| self.he_named(name));
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        let phrase = skill.phrase();
        // Дочитав страницу, мозг повторяет уже названное: второй раз тише голос не станет.
        if r.own.named.iter().any(|p| **p == *phrase) {
            return true;
        }
        let safe = fresh || skill.is_manner();
        if !(r.own.allowed && safe && named) || self.check_task.is_empty() {
            return false;
        }
        r.answered();
        if r.own.named.len() < MAX_OWN {
            r.own.named.push(phrase.into());
            r.own.phrases.push(phrase.into());
        }
        true
    }

    /// Конец ответа мозга: было ли в просьбе что-то кроме умения. «Прочитай помедленнее» это ещё и
    /// чтение, и строка `own` могла стоять раньше него.
    pub(super) fn own_ends(&self, run: &Run<'_>) {
        let Some(r) = run.rounds.as_ref().filter(|r| !r.own.phrases.is_empty()) else {
            return;
        };
        let alone = r.is_first()
            && r.own.phrases.len() == 1
            && run.actions == 0
            && run.text.is_empty()
            && run.held.is_empty()
            && !run.more
            && !run.lost_command();
        self.own_alone.set(alone);
        if alone {
            self.checkpoint_misheard();
        }
    }

    /// Назвал ли это имя сам хозяин. Мозг пишет «github», «Excel» и «photoshop», а сказано было «на
    /// гитхабе», «в экселе» и «в фотошопе».
    fn he_named(&self, name: &str) -> bool {
        let task = &self.check_task;
        let catalog = self.parser.catalog();
        in_his_words(name, task)
            || task
                .split_whitespace()
                .any(|word| same_name(word, name, true))
            || alfred_intent::site_url(name)
                .is_some_and(|url| alfred_intent::site_named(task, &url, true))
            || alfred_intent::draw_app(name, catalog)
                .is_some_and(|app| alfred_intent::names_app(task, &app, catalog))
    }
}
