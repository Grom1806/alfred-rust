//! Домашняя работа: дело, которое не вышло у хозяина или на уроке, учится, пока не выйдет, потом
//! труднее, потом повторяется через день и через неделю.
//!
//! Здесь просьбы с пропусками, без данных хозяина; данные каждый раз придумывает мозг.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::{Pupil, Task};
use crate::tasks::Verdict;

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// Дел за один урок: остальное место занимает уровень.
const AT_ONCE: usize = 3;
/// Дел в списке вместе со сделанными.
const KEPT: usize = 48;
/// Столько провалов подряд возвращают выученное в учёбу.
const RELAPSE: u8 = 2;
/// Столько уроков без успеха: дело откладывается на день, а не долбится.
const TIRED: u8 = 4;

/// Ступень дела.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Learn,
    Longer,
    Harder,
    NextDay,
    NextWeek,
    Done,
}

impl Stage {
    /// Следующая ступень и через сколько к ней вернуться.
    const fn up(self) -> (Self, u64) {
        match self {
            Self::Learn => (Self::Longer, 0),
            Self::Longer => (Self::Harder, 0),
            Self::Harder => (Self::NextDay, DAY),
            Self::NextDay => (Self::NextWeek, 7 * DAY),
            Self::NextWeek | Self::Done => (Self::Done, 0),
        }
    }

    const fn ask(self) -> &'static str {
        match self {
            Self::Longer => "the same kind but with two or three times more lines or values",
            Self::Harder => {
                "a harder kind: the same with one more condition, or together with a second command \
                 in one request"
            }
            _ => "the same kind with invented data",
        }
    }
}

/// Одно дело.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Due {
    ask: String,
    stage: Stage,
    fails: u8,
    /// Раньше этого не браться.
    next: u64,
    /// Когда оно в последний раз не вышло в работе или было доучено.
    at: u64,
}

/// Домашняя работа одной программы.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Homework(Vec<Due>);

impl Homework {
    /// Добавить дело, которое не вышло в `at`. Доученное берётся снова, если сорвалось уже после.
    /// Истина: появилась новая работа.
    pub(super) fn add(&mut self, ask: &str, at: u64) -> bool {
        if let Some(d) = self.0.iter_mut().find(|d| d.ask == ask) {
            let again = at > d.at && matches!(d.stage, Stage::Done);
            if again {
                (d.stage, d.fails, d.next, d.at) = (Stage::Learn, 0, at, at);
            }
            return again;
        }
        if self.0.len() >= KEPT {
            // Место уступает доученное; недоученное не бросается.
            let done = self.0.iter().position(|d| matches!(d.stage, Stage::Done));
            let Some(done) = done else { return false };
            self.0.remove(done);
        }
        self.0.push(Due {
            ask: ask.to_owned(),
            stage: Stage::Learn,
            fails: 0,
            next: at,
            at,
        });
        true
    }

    fn ready(&self, now: u64) -> Vec<&Due> {
        let mut ready: Vec<&Due> = self
            .0
            .iter()
            .filter(|d| !matches!(d.stage, Stage::Done) && d.next <= now)
            .collect();
        // Повтор в срок важнее нового: иначе выученное забывается, пока учится другое.
        ready.sort_by_key(|d| (matches!(d.stage, Stage::Learn), d.fails, d.next));
        ready.truncate(AT_ONCE);
        ready
    }

    /// Просьбы, которыми заняться сейчас, по порядку номеров в [`Self::brief`].
    pub(super) fn asks(&self, now: u64) -> Vec<String> {
        self.ready(now).iter().map(|d| d.ask.clone()).collect()
    }

    /// То же для мозга.
    pub(super) fn brief(&self, now: u64) -> String {
        let mut out = String::new();
        for (n, d) in self.ready(now).iter().enumerate() {
            if n == 0 {
                out.push_str(
                    "\nHomework, whatever the level: write one task for each of these requests \
                     first, and after its `task` line a line `for <number>`. Words in braces are \
                     gaps for your invented values:",
                );
            }
            let _ = write!(out, "\n{}. {} ({})", n + 1, d.ask, d.stage.ask());
        }
        out
    }

    /// Ближайший срок. `None`: всё доучено.
    pub(super) fn next(&self) -> Option<u64> {
        let left = self.0.iter().filter(|d| !matches!(d.stage, Stage::Done));
        left.map(|d| d.next).min()
    }

    /// Записать итоги урока, начатого в `began`.
    pub(super) fn mark(&mut self, began: u64, now: u64, tasks: &[Task], pupils: &[Pupil]) {
        let offered = self.asks(began);
        for d in &mut self.0 {
            let results: Vec<bool> = tasks
                .iter()
                .zip(pupils)
                .filter(|(t, _)| t.origin.as_deref() == Some(&*d.ask))
                .filter_map(|(_, p)| p.after.as_ref())
                // Верно с мозгом ещё не выучено.
                .map(|a| a.verdict == Verdict::Pass && !a.brain)
                .collect();
            if results.is_empty() {
                if offered.contains(&d.ask) {
                    d.next = now.saturating_add(HOUR);
                }
            } else if results.iter().all(|ok| *ok) {
                let (stage, wait) = d.stage.up();
                (d.stage, d.fails, d.at) = (stage, 0, now);
                d.next = now.saturating_add(wait);
            } else {
                d.fails = d.fails.saturating_add(1);
                if !matches!(d.stage, Stage::Learn) && d.fails >= RELAPSE {
                    (d.stage, d.fails) = (Stage::Learn, 0);
                }
                let wait = if d.fails >= TIRED { DAY } else { HOUR };
                d.next = now.saturating_add(wait);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Attempt;
    use super::*;

    #[test]
    fn work_climbs_repeats_after_a_day_and_a_week_and_falls_back_after_two_failures() {
        let mut work = Homework::default();
        assert!(work.add("отсортируй {текст}", 0));
        let task = Task {
            ask: "отсортируй {0}".into(),
            check: String::new(),
            rows: Vec::new(),
            origin: Some("отсортируй {текст}".into()),
        };
        let lesson = |work: &mut Homework, now: u64, ok: bool, brain: bool| {
            assert_eq!(work.asks(now).len(), 1, "в {now} пора");
            let a = Attempt {
                verdict: if ok { Verdict::Pass } else { Verdict::Fail },
                ms: 1,
                brain,
                lines: Vec::new(),
                clean: true,
                why: String::new(),
                lost: false,
            };
            let pupil = Pupil {
                before: a.clone(),
                learned: None,
                after: Some(a),
            };
            work.mark(now, now, std::slice::from_ref(&task), &[pupil]);
        };
        lesson(&mut work, 0, true, true);
        assert_eq!(work.next(), Some(HOUR), "с мозгом не выучено");
        for _ in 0..3 {
            lesson(&mut work, HOUR, true, false);
        }
        assert_eq!(work.next(), Some(HOUR + DAY));
        lesson(&mut work, HOUR + DAY, true, false);
        let week = HOUR + 8 * DAY;
        assert_eq!(work.next(), Some(week));
        lesson(&mut work, week, false, false);
        lesson(&mut work, week + HOUR, false, false);
        assert!(
            work.brief(week + 3 * HOUR)
                .contains("same kind with invented")
        );
        for _ in 0..3 {
            lesson(&mut work, week + 3 * HOUR, true, false);
        }
        lesson(&mut work, week + 2 * DAY, true, false);
        lesson(&mut work, week + 9 * DAY, true, false);
        assert_eq!(work.next(), None, "доучено");
        assert!(!work.add("отсортируй {текст}", 1), "старый сбой не новость");
        assert!(work.add("отсортируй {текст}", week + 10 * DAY));
    }
}
