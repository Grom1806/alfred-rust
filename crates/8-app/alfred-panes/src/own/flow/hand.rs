//! Дело словами: какая часть окна это умеет, о какой вещи речь и что из этого вышло.

use super::super::piece::Desk;
use super::{Flow, Unit};
use crate::deed::{Deed, Did, Way, pick, plain};

/// Как роды частей называют словами: по началу слова.
const SAID: [(&str, &[&str]); 10] = [
    ("list", &["list", "checklist", "спис"]),
    ("note", &["note", "замет", "запис", "лист"]),
    ("timer", &["timer", "таймер"]),
    ("watch", &["watch", "stopwatch", "секундомер"]),
    ("count", &["count", "счетчик"]),
    ("number", &["number", "числ"]),
    ("table", &["table", "таблиц"]),
    ("buttons", &["button", "кнопк"]),
    ("slider", &["slider", "ползун"]),
    ("choice", &["choice", "select", "выбор"]),
];

fn kind_of(word: &str) -> Option<&'static str> {
    let is = |starts: &[&str]| starts.iter().any(|start| word.starts_with(start));
    SAID.into_iter()
        .find_map(|(kind, starts)| is(starts).then_some(kind))
}

/// «Нажми старт»: такой кнопки может и не быть, а что она сделала бы, ясно.
fn meant(name: &str) -> Option<Deed> {
    let word = plain(name).into_iter().next()?;
    let is = |starts: &[&str]| starts.iter().any(|start| word.starts_with(start));
    if is(&["старт", "пуск", "запус", "продолж", "start", "play"]) {
        Some(Deed::Go(true))
    } else if is(&["стоп", "пауз", "останов", "stop", "pause"]) {
        Some(Deed::Go(false))
    } else if is(&["сброс", "занов", "reset", "restart"]) {
        Some(Deed::Reset)
    } else {
        None
    }
}

impl Flow {
    /// Есть ли в окне часть, которую так назвали.
    pub(in crate::own) fn has(&self, of: &str) -> bool {
        !self.named(of).is_empty()
    }

    /// Части, о которых речь, их местами по порядку. Имя важнее рода: «Таймером» называют и список.
    fn named(&self, of: &str) -> Vec<usize> {
        let units = || self.units().enumerate();
        let called = |name: &str| -> Vec<usize> {
            let same = units().filter(|(_, unit)| unit.name == name);
            same.map(|(at, _)| at).collect()
        };
        let words = plain(of);
        if words.is_empty() {
            return units().map(|(at, _)| at).collect();
        }
        let names: Vec<_> = units().map(|(_, unit)| &*unit.name).collect();
        if let Some(name) = distinct(of, &names) {
            return called(name);
        }
        // «Таймер Чай»: род и имя вместе.
        let kinds: Vec<_> = words.iter().filter_map(|word| kind_of(word)).collect();
        let is_kind = |unit: &Unit| kinds.contains(&unit.kind);
        let rest: Vec<_> = words.into_iter().filter(|w| kind_of(w).is_none()).collect();
        let names: Vec<_> = units()
            .filter(|(_, unit)| is_kind(unit))
            .map(|(_, unit)| &*unit.name)
            .collect();
        let name = distinct(&rest.join(" "), &names);
        if name.is_none() && !rest.is_empty() {
            return Vec::new();
        }
        let is_named = |unit: &Unit| name.is_none_or(|name| unit.name == name);
        let some = units().filter(|(_, unit)| is_kind(unit) && is_named(unit));
        some.map(|(at, _)| at).collect()
    }

    /// Сделать это в части `of`, а без имени в той, которая это умеет.
    pub(in crate::own) fn does(&mut self, deed: &Deed, of: &str, now: f64, desk: &mut Desk) -> Did {
        if let Deed::Scroll(way) = deed {
            return self.scrolls(*way, now, desk);
        }
        let meant_parts = self.named(of);
        if let Some(name) = deed.name() {
            let mut things = Vec::new();
            for (at, unit) in self.units().enumerate() {
                if meant_parts.contains(&at) {
                    let here = unit.piece.names(deed);
                    things.extend(here.into_iter().map(|name| (at, name)));
                }
            }
            if let Some(at) = pick(name, things.iter().map(|(_, name)| &**name)) {
                let (unit, name) = things.swap_remove(at);
                return self.at(unit, |unit| unit.piece.does(&deed.about(name), now, desk));
            }
            return match meant(name).filter(|_| matches!(deed, Deed::Press(_))) {
                Some(meant) => self.does(&meant, of, now, desk),
                None => Did::No,
            };
        }
        let units = || self.units().enumerate();
        let mut able: Vec<_> = units()
            .filter(|(at, unit)| meant_parts.contains(at) && unit.piece.takes(deed))
            .collect();
        // Дописывают чаще в список: лист рядом с ним для мыслей.
        if matches!(deed, Deed::Add(_)) && able.iter().any(|(_, unit)| unit.kind == "list") {
            able.retain(|(_, unit)| unit.kind == "list");
        }
        // Большое число рядом со счётчиком или ползунком это итог: его меняют, назвав.
        if plain(of).is_empty() && able.iter().any(|(_, unit)| unit.kind != "number") {
            able.retain(|(_, unit)| unit.kind != "number");
        }
        let is_for_all = matches!(deed, Deed::Go(false) | Deed::Reset);
        if able.len() > 1 && !is_for_all {
            able.retain(|(_, unit)| unit.piece.is_going());
            if able.len() != 1 {
                return Did::Which;
            }
        }
        let able: Vec<_> = able.into_iter().map(|(at, _)| at).collect();
        let mut did = Did::No;
        for at in able {
            match self.at(at, |unit| unit.piece.does(deed, now, desk)) {
                Did::Done => did = Did::Done,
                Did::Same if did == Did::No => did = Did::Same,
                _ => {}
            }
        }
        did
    }

    fn at(&mut self, at: usize, does: impl FnOnce(&mut Unit) -> Did) -> Did {
        self.units_mut().nth(at).map_or(Did::No, does)
    }

    /// Прокрутить окно, а если всё и так помещается, то длинный лист в нём.
    fn scrolls(&mut self, way: Way, now: f64, desk: &mut Desk) -> Did {
        if self.far > 0.0 {
            if way.is_over(self.gone, self.far) {
                return Did::Same;
            }
            self.roll = Some(way);
            return Did::Done;
        }
        let deed = Deed::Scroll(way);
        let mut units = self.units_mut().filter(|unit| unit.piece.takes(&deed));
        let is_done = units.any(|unit| unit.piece.does(&deed, now, desk) == Did::Done);
        if is_done { Did::Done } else { Did::Same }
    }
}

/// Имя, которое назвали. Одинаковые имена у нескольких частей это всё равно одно имя.
fn distinct<'a>(asked: &str, names: &[&'a str]) -> Option<&'a str> {
    let mut known: Vec<&str> = Vec::new();
    for name in names {
        if !known.contains(name) {
            known.push(name);
        }
    }
    pick(asked, known.iter().copied()).and_then(|at| known.get(at).copied())
}
