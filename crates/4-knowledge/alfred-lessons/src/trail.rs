//! Опыт из настоящей работы: какие команды программы у хозяина уже получались, а какие, хотя и
//! есть в её карте, не находятся. Учится без проб и без мозга, на каждом его задании.
//!
//! Сюда попадают только подписи самой программы: вызывающий сверяет их с картой. Слов хозяина,
//! значений полей и названий документов здесь нет.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::sync::Arc;

use alfred_knowledge::{Bank, Card, Entry, Shelf};
use serde::{Deserialize, Serialize};

use crate::file;

/// Записей на программу: старые и редкие уступают место.
const PER_APP: usize = 60;

/// Счёт одной команды.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    app: String,
    /// Версия программы: после обновления счёт начинается заново.
    version: String,
    /// `press Дизайн > Размер слайда`.
    step: String,
    ok: u32,
    /// Неудач подряд.
    fail: u32,
}

impl Mark {
    fn on_shelf(&self) -> String {
        format!("{}/{}", self.app, self.step)
    }
}

fn entry(m: &Mark) -> io::Result<Entry> {
    let card = Card {
        app: &m.app,
        version: &m.version,
        words: &m.step,
    };
    Entry::new(Shelf::Trails, &m.on_shelf(), card, m)
}

/// Счёт команд по программам: полка опыта в банке знаний.
#[derive(Debug, Default)]
pub struct Trails {
    bank: Option<Arc<Bank>>,
    marks: BTreeMap<(String, String), Mark>,
}

impl Trails {
    /// Из банка папки, где лежит `path`; сам `path` это файл прежних сборок, он один раз
    /// переезжает в банк.
    ///
    /// # Errors
    /// Банк или прежний файл есть, но не читаются.
    pub fn open(path: &Path) -> io::Result<Self> {
        let bank = Bank::at(file::dir_of(path))?;
        bank.import(Shelf::Trails, path, |m: Mark| entry(&m))?;
        let marks = bank
            .all::<Mark>(Shelf::Trails)
            .into_iter()
            .map(|m| ((m.app.clone(), m.step.clone()), m))
            .collect();
        Ok(Self {
            bank: Some(bank),
            marks,
        })
    }

    /// Итог команды `step` в настоящей работе.
    ///
    /// # Errors
    /// Файл не записался; в памяти счёт остаётся.
    pub fn note(&mut self, app: &str, version: &str, step: &str, ok: bool) -> io::Result<()> {
        let key = (app.to_owned(), step.to_owned());
        let m = self.marks.entry(key.clone()).or_insert_with(|| Mark {
            app: app.to_owned(),
            version: version.to_owned(),
            step: step.to_owned(),
            ok: 0,
            fail: 0,
        });
        if m.version != version {
            version.clone_into(&mut m.version);
            (m.ok, m.fail) = (0, 0);
        }
        let recovered = ok && m.fail > 0;
        if ok {
            m.ok = m.ok.saturating_add(1);
            m.fail = 0;
        } else {
            m.fail = m.fail.saturating_add(1);
        }
        // Привычная команда не трогает диск каждый раз: порядок по счёту и так верен.
        if !recovered && !m.ok.is_power_of_two() && ok {
            return Ok(());
        }
        let Some(bank) = self.bank.clone() else {
            self.trim(app);
            return Ok(());
        };
        for old in self.trim(app) {
            bank.remove(Shelf::Trails, &old.on_shelf())?;
        }
        let Some(m) = self.marks.get(&key) else {
            return Ok(());
        };
        // Второй Альфред мог насчитать больше: его счёт удач не уменьшаем.
        bank.update(Shelf::Trails, &m.on_shelf(), |now: Option<Mark>| {
            let theirs = now.filter(|n| n.version == m.version).map_or(0, |n| n.ok);
            entry(&Mark {
                ok: m.ok.max(theirs),
                ..m.clone()
            })
            .map(Some)
        })
    }

    /// Подсказка мозгу, не длиннее `max` знаков; пусто, если опыта нет.
    #[must_use]
    pub fn tips(&self, app: &str, version: &str, max: usize) -> String {
        let mut own: Vec<&Mark> = self
            .marks
            .values()
            .filter(|m| m.app == app && m.version == version)
            .collect();
        own.sort_by_key(|m| std::cmp::Reverse(m.ok));
        let mut out = String::new();
        let mut left = max;
        // Один промах бывает случайным: о нём молчим, пока не повторится.
        for (title, good) in [("получалось", true), ("не находится", false)] {
            let mut first = true;
            for m in own.iter().filter(|m| {
                if good {
                    m.fail == 0 && m.ok > 0
                } else {
                    m.fail >= 2
                }
            }) {
                let need =
                    m.step.chars().count() + if first { title.chars().count() + 3 } else { 2 };
                if need > left {
                    break;
                }
                left -= need;
                let _ = if first {
                    write!(out, "{title}: {}", m.step)
                } else {
                    write!(out, "; {}", m.step)
                };
                first = false;
            }
            if !first {
                out.push('\n');
            }
        }
        out
    }

    /// Убрать лишнее и отдать убранное.
    fn trim(&mut self, app: &str) -> Vec<Mark> {
        let mut gone = Vec::new();
        while self.marks.values().filter(|m| m.app == app).count() > PER_APP {
            let Some(key) = self
                .marks
                .iter()
                .filter(|(_, m)| m.app == app)
                .min_by_key(|(_, m)| m.ok + m.fail)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            gone.extend(self.marks.remove(&key));
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_work_teaches_what_works_and_what_is_not_found() {
        let mut t = Trails::default();
        for (step, ok) in [
            ("press Вид", true),
            ("press Дизайн > Размер", true),
            ("press Дизайн > Размер", true),
            ("press Фон", false),
            ("press Тень", false),
            ("press Тень", false),
        ] {
            t.note("slides", "1", step, ok).unwrap_or_default();
        }
        // Чаще удававшееся первым, единичный промах не в счёт.
        assert_eq!(
            t.tips("slides", "1", 400),
            "получалось: press Дизайн > Размер; press Вид\nне находится: press Тень\n"
        );
        assert_eq!(
            t.tips("slides", "2", 400),
            "",
            "другая версия, другие кнопки"
        );
        t.note("slides", "1", "press Тень", true)
            .unwrap_or_default();
        assert!(!t.tips("slides", "1", 400).contains("не находится"));
    }
}
