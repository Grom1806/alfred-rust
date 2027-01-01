//! Учёба без хозяина: когда можно и какую программу взять.
//!
//! Здесь только решения; окна, часы и ввод у вызывающего.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::file;

/// Столько хозяин не трогает ввод, прежде чем программа может открыться сама.
pub const SOLO_IDLE: Duration = Duration::from_mins(10);
/// Программ за сутки: каждая стоит нескольких вопросов мозгу.
pub const SOLO_DAILY: usize = 6;

const DAY: u64 = 24 * 60 * 60;
/// Урок прервал хозяин: попробовать снова не раньше.
const AGAIN: u64 = 60 * 60;

/// Что известно о компьютере.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Machine {
    /// Сколько хозяин не трогает ввод. `None`: неизвестно.
    pub idle: Option<Duration>,
    /// Питание от сети; неизвестное считается сетью (настольный компьютер).
    pub on_ac: Option<bool>,
    /// Впереди игра или видео на весь экран.
    pub fullscreen: bool,
    /// Кто-то просит не гасить экран: хозяин смотрит видео или показывает экран.
    pub watching: bool,
    /// Экран заблокирован: окна открылись бы без толку.
    pub locked: bool,
}

/// Можно ли сейчас открывать программу для учёбы.
#[must_use]
pub fn may_practise(m: Machine) -> bool {
    m.idle.is_some_and(|i| i >= SOLO_IDLE) && may_continue(m)
}

/// Можно ли продолжать со следующей программой: свои клавиши сбросили простой, остальное в силе.
#[must_use]
pub fn may_continue(m: Machine) -> bool {
    m.on_ac != Some(false) && !m.fullscreen && !m.watching && !m.locked
}

/// Чем кончился урок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoloEnd {
    /// Дошёл до конца или программа для уроков не годится: до завтра.
    Finished,
    /// Вернулся хозяин.
    Interrupted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Visit {
    app: String,
    /// Когда был урок, секунды Unix.
    at: u64,
    /// Раньше этого не повторять.
    next: u64,
}

/// Дневник уроков без хозяина.
#[derive(Debug, Default)]
pub struct Diary {
    path: Option<PathBuf>,
    visits: Vec<Visit>,
}

impl Diary {
    /// Дневник из файла.
    ///
    /// # Errors
    /// Файл есть, но не читается.
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: Some(path.to_owned()),
            visits: file::read_lines(path)?,
        })
    }

    /// Первая из `apps`, которой пора учиться; `None`: никому или дневной предел.
    #[must_use]
    pub fn next<'a>(&self, apps: &'a [String], now: u64) -> Option<&'a str> {
        let today = self
            .visits
            .iter()
            .filter(|v| now.saturating_sub(v.at) < DAY)
            .count();
        if today >= SOLO_DAILY {
            return None;
        }
        apps.iter()
            .map(String::as_str)
            .find(|a| !self.visits.iter().any(|v| v.app == *a && v.next > now))
    }

    /// Записать урок. Пишется до урока и ещё раз после: программа, уронившая Альфреда, не
    /// откроется снова сразу же.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn mark(&mut self, app: &str, now: u64, end: SoloEnd) -> io::Result<()> {
        self.visits.retain(|v| v.app != app && v.next > now);
        self.visits.push(Visit {
            app: app.to_owned(),
            at: now,
            next: now.saturating_add(match end {
                SoloEnd::Finished => DAY,
                SoloEnd::Interrupted => AGAIN,
            }),
        });
        self.path
            .as_ref()
            .map_or(Ok(()), |p| file::write_lines(p, &self.visits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practises_only_when_the_owner_is_really_away() {
        let away = Machine {
            idle: Some(SOLO_IDLE),
            ..Machine::default()
        };
        assert!(may_practise(away));
        for busy in [
            Machine::default(),
            Machine {
                idle: Some(Duration::from_mins(2)),
                ..away
            },
            Machine {
                on_ac: Some(false),
                ..away
            },
            Machine {
                fullscreen: true,
                ..away
            },
            Machine {
                watching: true,
                ..away
            },
            Machine {
                locked: true,
                ..away
            },
        ] {
            assert!(!may_practise(busy), "{busy:?}");
        }
    }

    #[test]
    fn diary_spreads_lessons_and_has_a_daily_limit() {
        let apps: Vec<String> = (0..8).map(|i| format!("app-{i}")).collect();
        let mut d = Diary::default();
        d.mark("app-0", 100, SoloEnd::Interrupted)
            .unwrap_or_default();
        assert_eq!(d.next(&apps, 200), Some("app-1"));
        assert_eq!(d.next(&apps, 100 + AGAIN), Some("app-0"));
        for a in &apps[1..SOLO_DAILY] {
            d.mark(a, 200, SoloEnd::Finished).unwrap_or_default();
        }
        assert_eq!(d.next(&apps, 300), None);
        assert_eq!(d.next(&apps, 200 + DAY), Some("app-0"));
    }
}
