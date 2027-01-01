//! «Не показывай это»: чего хозяин просил больше не показывать и о чём он говорит «это».

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_run::Part;

/// То, что стоит на экране.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Thing {
    Part(Part),
    /// Сцена этого дела.
    Deed(&'static str),
}

/// Чего не показывать. Дешёвая копия; переживает перезапуск.
#[derive(Debug, Clone, Default)]
pub(crate) struct Hidden(Arc<Kept>);

#[derive(Debug, Default)]
struct Kept {
    /// Имена частей и дел, см. [`name_of`].
    names: Mutex<BTreeSet<Box<str>>>,
    file: Option<PathBuf>,
}

/// Дело в файле: `deed:press`.
const DEED: &str = "deed:";
const PARTS: [Part; 7] = [
    Part::Sign,
    Part::Wave,
    Part::Deeds,
    Part::Marks,
    Part::Words,
    Part::Pictures,
    Part::Talker,
];

/// Имя части в файле; `None`: это все сразу.
const fn name_of(part: Part) -> Option<&'static str> {
    Some(match part {
        Part::All => return None,
        Part::Sign => "sign",
        Part::Wave => "wave",
        Part::Deeds => "deeds",
        Part::Marks => "marks",
        Part::Words => "words",
        Part::Pictures => "pictures",
        Part::Talker => "talker",
    })
}

impl Hidden {
    /// Просьбы, записанные в файле. Файла нет: показывать всё.
    pub(crate) fn kept_in(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let names = text.split_whitespace().map(Into::into).collect();
        Self(Arc::new(Kept {
            names: Mutex::new(names),
            file: Some(file),
        }))
    }

    fn names(&self) -> MutexGuard<'_, BTreeSet<Box<str>>> {
        self.0.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn hides(&self, part: Part) -> bool {
        name_of(part).is_some_and(|name| self.names().contains(name))
    }

    pub(super) fn hides_deed(&self, what: &str) -> bool {
        self.hides(Part::Deeds) || self.names().contains(&*format!("{DEED}{what}"))
    }

    pub(super) fn hide(&self, thing: Thing) {
        let mut names = self.names();
        match thing {
            Thing::Part(part) => match name_of(part) {
                Some(name) => _ = names.insert(name.into()),
                None => names.extend(PARTS.into_iter().filter_map(name_of).map(Into::into)),
            },
            Thing::Deed(what) => _ = names.insert(format!("{DEED}{what}").into()),
        }
        self.keep(&names);
    }

    /// Снова показывать; `None`: всё.
    pub(super) fn bring_back(&self, part: Option<Part>) {
        let mut names = self.names();
        match part.and_then(name_of) {
            Some(name) => names.retain(|own| {
                let is_deed = part == Some(Part::Deeds) && own.starts_with(DEED);
                &**own != name && !is_deed
            }),
            None => names.clear(),
        }
        self.keep(&names);
    }

    /// Записать. Не вышло: просьба действует до перезапуска, а хозяин её услышанной уже видит.
    fn keep(&self, names: &BTreeSet<Box<str>>) {
        if let Some(file) = &self.0.file {
            let text = names.iter().map(|name| &**name).collect::<Vec<_>>();
            if std::fs::write(file, text.join(" ")).is_err() {
                eprintln!("лицо: что не показывать, не записано");
            }
        }
    }
}

/// Что хозяин видел последним.
#[derive(Debug, Default)]
pub(super) struct Sight {
    last: Option<(Thing, Instant)>,
    /// С какого мига виден знак раздумья.
    thinks: Option<Instant>,
}

impl Sight {
    /// Столько помнится ушедшее: он ещё договаривает, что ему мешает.
    pub(super) const RECENT: Duration = Duration::from_secs(25);
    /// Знак, мелькнувший после самой просьбы, не то, о чём она.
    const NOTICED: Duration = Duration::from_secs(1);
    /// Фигуру замечают скорее, чем точки у края.
    const SMALL: Duration = Duration::from_secs(8);

    /// `thing` стояло на экране до этого мига.
    pub(super) fn sees(&mut self, thing: Option<Thing>, now: Instant) {
        if thing != Some(Thing::Part(Part::Sign)) {
            self.thinks = None;
            self.last = thing.map(|thing| (thing, now)).or(self.last);
            return;
        }
        let since = *self.thinks.get_or_insert(now);
        let is_first = |at: Instant| now.duration_since(at) > Self::SMALL;
        if now.duration_since(since) >= Self::NOTICED
            && self.last.is_none_or(|(_, at)| is_first(at))
        {
            self.last = Some((Thing::Part(Part::Sign), now));
        }
    }

    /// Когда на экране в последний раз была фигура.
    pub(super) fn figure(&self) -> Option<Instant> {
        let is_figure = |thing| thing != Thing::Part(Part::Sign);
        self.last
            .filter(|(thing, _)| is_figure(*thing))
            .map(|(_, at)| at)
    }

    /// О чём он говорит «это». Давно ничего не было: о волне, она идёт, пока он говорит.
    pub(super) fn this(&self, now: Instant) -> Thing {
        self.last
            .filter(|(_, at)| now.duration_since(*at) < Self::RECENT)
            .map_or(Thing::Part(Part::Wave), |(thing, _)| thing)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn what_was_hidden_stays_hidden_after_a_restart_until_it_is_asked_back() {
        let name = format!("alf-hidden-{}.txt", std::process::id());
        let file = std::env::temp_dir().join(name);
        let hidden = Hidden::kept_in(file.clone());
        hidden.hide(Thing::Deed("press"));
        hidden.hide(Thing::Part(Part::Wave));
        let again = Hidden::kept_in(file.clone());
        assert!(again.hides_deed("press") && !again.hides_deed("app"));
        assert!(again.hides(Part::Wave) && !again.hides(Part::Words));
        again.bring_back(Some(Part::Deeds));
        assert!(!again.hides_deed("press") && again.hides(Part::Wave));
        again.hide(Thing::Part(Part::All));
        assert!(PARTS.into_iter().all(|part| again.hides(part)) && again.hides_deed("app"));
        again.bring_back(None);
        let empty = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        assert_eq!(empty, "");
    }

    #[test]
    fn this_is_the_last_figure_and_not_the_dots_that_ran_after_the_words() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let (press, sign) = (Thing::Deed("press"), Thing::Part(Part::Sign));
        let mut sight = Sight::default();
        assert_eq!(sight.this(at(0)), Thing::Part(Part::Wave));
        sight.sees(Some(press), at(1));
        sight.sees(None, at(3));
        sight.sees(Some(sign), at(4));
        sight.sees(Some(sign), at(6));
        assert_eq!(sight.this(at(6)), press);
        // А если он думал долго и ничего другого не было, мешают сами точки.
        sight.sees(Some(sign), at(12));
        assert_eq!((sight.this(at(12)), sight.figure()), (sign, None));
        assert_eq!(sight.this(at(60)), Thing::Part(Part::Wave));
    }
}
