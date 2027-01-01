//! Очередь: что играет, что было и что дальше.

use std::path::Path;

use crate::shelf::Track;

/// Когда самому замолчать.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sleep {
    /// Не засыпать.
    #[default]
    Off,
    /// Через столько секунд звука.
    After(f32),
    /// Когда кончится эта запись.
    AtEnd,
}

/// Столько последних секунд перед сном звук тихо уходит.
const FADE: f32 = 6.0;

impl Sleep {
    /// Следующий выбор по нажатию.
    #[must_use]
    pub fn next(self) -> Self {
        const STEPS: [f32; 3] = [300.0, 900.0, 1_800.0];
        match self {
            Self::Off => Self::After(STEPS[0]),
            Self::After(left) => STEPS
                .iter()
                .find(|step| **step > left + 1.0)
                .map_or(Self::AtEnd, |step| Self::After(*step)),
            Self::AtEnd => Self::Off,
        }
    }

    /// Как это сказать на кнопке.
    pub fn name(self) -> String {
        match self {
            Self::Off => "Уснуть по таймеру".to_owned(),
            Self::After(left) => format!("Уснуть через {} мин", (left / 60.0).ceil().max(1.0)),
            Self::AtEnd => "Уснуть в конце записи".to_owned(),
        }
    }

    /// Прошло столько секунд звука. `true`: пора замолчать.
    pub fn pass(&mut self, secs: f32) -> bool {
        let Self::After(left) = self else {
            return false;
        };
        *left -= secs;
        let over = *left <= 0.0;
        if over {
            *self = Self::Off;
        }
        over
    }

    /// Во сколько раз тише обычного сейчас.
    pub fn hush(self) -> f32 {
        match self {
            Self::After(left) => (left / FADE).clamp(0.0, 1.0),
            Self::Off | Self::AtEnd => 1.0,
        }
    }
}

/// Очередь записей.
#[derive(Clone, Debug, Default)]
pub struct Deck {
    list: Vec<Track>,
    at: usize,
}

impl Deck {
    /// Поставить список и встать на запись с этим файлом.
    pub fn set(&mut self, list: Vec<Track>, path: &Path) {
        self.at = list
            .iter()
            .position(|track| *track.path == *path)
            .unwrap_or(0);
        self.list = list;
    }

    /// Что стоит.
    pub fn now(&self) -> Option<&Track> {
        self.list.get(self.at)
    }

    /// То же, чтобы поправить название или длину.
    pub fn each(&mut self) -> impl Iterator<Item = &mut Track> {
        self.list.iter_mut()
    }

    /// Что будет дальше, не больше `count` записей.
    pub fn after(&self, count: usize) -> &[Track] {
        let rest = self.list.get(self.at + 1..).unwrap_or_default();
        rest.get(..count.min(rest.len())).unwrap_or_default()
    }

    /// Перейти на `by` записей; `false`: там ничего нет.
    pub fn step(&mut self, by: isize) -> bool {
        let to = self
            .at
            .checked_add_signed(by)
            .filter(|to| *to < self.list.len());
        if let Some(to) = to {
            self.at = to;
        }
        to.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sleep_timer_goes_round_and_fades_the_sound() {
        let mut sleep = Sleep::Off.next();
        assert_eq!(sleep.name(), "Уснуть через 5 мин");
        assert!(!sleep.pass(297.0));
        assert!((sleep.hush() - 0.5).abs() < 0.01);
        assert!(sleep.pass(3.0) && sleep == Sleep::Off);
        let round = Sleep::Off.next().next().next().next();
        assert_eq!((round, round.next()), (Sleep::AtEnd, Sleep::Off));
    }
}
