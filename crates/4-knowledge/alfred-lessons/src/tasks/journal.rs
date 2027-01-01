//! Журнал учёбы: чему программа научилась, что не вышло и какую брать следующей без хозяина.
//!
//! Здесь только решения; окна, часы и ввод у вызывающего. Просьбы придумал мозг, слов хозяина и
//! текста окон в журнале нет.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::homework::Homework;
use super::level::{LEVELS, passed};
use super::{Pupil, Task};
use crate::file;
use crate::tasks::Verdict;

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// Уроков без хозяина за сутки: каждый стоит десятков вопросов мозгу.
pub const STUDY_DAILY: usize = 6;
/// Столько раз подряд пройден последний уровень: программа освоена.
const MASTERED: u32 = 2;
/// Столько уроков подряд без прохода: дальше сразу долбить незачем.
const STUCK: u32 = 2;
/// Дел каждого вида в журнале и в просьбе мозгу.
const KEPT: usize = 24;

/// Чем кончился урок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyEnd {
    /// Дошёл до замера после учёбы.
    Finished,
    /// Прерван: хозяин, чужое окно, незакрытый лист.
    Interrupted,
    /// С этой программой не вышло: нет заданий, карты или ярлыка.
    Failed,
}

/// Одна программа в журнале.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Studied {
    app: String,
    /// Начала уроков за последние сутки, секунды Unix.
    began: Vec<u64>,
    /// Раньше этого не повторять.
    next: u64,
    /// Открытый уровень, с нуля.
    #[serde(default)]
    level: u8,
    /// Уроков подряд, где уровень не пройден.
    #[serde(default)]
    stuck: u32,
    /// Сколько раз подряд пройден последний уровень.
    streak: u32,
    /// Верно после учёбы и всего заданий в последнем доведённом уроке.
    right: usize,
    total: usize,
    /// Виды дел, которые вышли без мозга.
    known: Vec<String>,
    /// Что не вышло на уроке или у хозяина.
    #[serde(default)]
    homework: Homework,
}

/// Журнал учёбы.
#[derive(Debug, Default)]
pub struct Journal {
    path: Option<PathBuf>,
    apps: Vec<Studied>,
}

/// Последние [`KEPT`] без повторов, новое в конце.
fn push(list: &mut Vec<String>, ask: &str) {
    list.retain(|a| a != ask);
    list.push(ask.to_owned());
    let extra = list.len().saturating_sub(KEPT);
    list.drain(..extra);
}

impl Journal {
    /// Журнал из файла.
    ///
    /// # Errors
    /// Файл есть, но не читается.
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: Some(path.to_owned()),
            apps: file::read_lines(path)?,
        })
    }

    fn of(&self, app: &str) -> Option<&Studied> {
        self.apps.iter().find(|a| a.app == app)
    }

    /// Какую из `apps` учить сейчас: сперва ту, которой ещё не учились, потом самую слабую.
    /// `None`: никому не пора или дневной предел.
    #[must_use]
    pub fn next<'a>(&self, apps: &'a [String], now: u64) -> Option<&'a str> {
        let began = self.apps.iter().flat_map(|a| &a.began);
        if began.filter(|at| now.saturating_sub(**at) < DAY).count() >= STUDY_DAILY {
            return None;
        }
        apps.iter()
            .filter(|a| self.of(a).is_none_or(|s| s.next <= now))
            // Доля верных в тысячных: у незнакомой программы её нет, и она первая.
            .min_by_key(|a| {
                self.of(a)
                    .map(|s| (s.level, s.right * 1000 / s.total.max(1), s.next))
            })
            .map(String::as_str)
    }

    /// Уровень следующего урока.
    #[must_use]
    pub fn level(&self, app: &str) -> u8 {
        self.of(app).map_or(0, |s| s.level.min(LEVELS - 1))
    }

    /// Стоит ли учиться дальше прямо сейчас: не освоена и не упёрлась.
    #[must_use]
    pub fn goes_on(&self, app: &str, now: u64) -> bool {
        self.of(app).is_some_and(|s| s.next <= now)
    }

    /// Что сказать мозгу, чтобы новый урок не повторял выученное и вернулся к слабому.
    #[must_use]
    pub fn brief(&self, app: &str, now: u64) -> String {
        let mut out = String::new();
        let Some(s) = self.of(app) else { return out };
        if !s.known.is_empty() {
            let _ = write!(
                out,
                "\nAlready learned here, do not repeat, build harder ones on top:\n{}",
                s.known.join("\n")
            );
        }
        out.push_str(&s.homework.brief(now));
        out
    }

    /// Просьбы домашней работы под номерами из [`Self::brief`].
    #[must_use]
    pub fn homework(&self, app: &str, now: u64) -> Vec<String> {
        self.of(app).map_or_else(Vec::new, |s| s.homework.asks(now))
    }

    /// Дела хозяина, которые сорвались или шли долго: просьба с пропусками и когда это было.
    /// Новое дело будит и освоенную программу.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn assign(&mut self, app: &str, failed: &[(String, u64)], now: u64) -> io::Result<()> {
        if failed.is_empty() {
            return Ok(());
        }
        let s = self.entry(app);
        let mut fresh = false;
        for (ask, at) in failed {
            fresh |= s.homework.add(ask, *at);
        }
        if !fresh {
            return Ok(());
        }
        if s.streak >= MASTERED {
            s.next = s.next.min(now);
        }
        self.save()
    }

    /// Урок начинается. Пишется до первого действия: программа, уронившая Альфреда, не откроется
    /// снова сразу же.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn begin(&mut self, app: &str, now: u64) -> io::Result<()> {
        let s = self.entry(app);
        s.began.retain(|at| now.saturating_sub(*at) < DAY);
        s.began.push(now);
        s.next = now.saturating_add(HOUR);
        self.save()
    }

    /// Урок кончился: записать, что вышло и что нет.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn end(
        &mut self,
        app: &str,
        now: u64,
        end: StudyEnd,
        tasks: &[Task],
        pupils: &[Pupil],
    ) -> io::Result<()> {
        let s = self.entry(app);
        let began = s.began.last().copied().unwrap_or(now);
        s.homework.mark(began, now, tasks, pupils);
        let (mut right, mut alone, mut total) = (0, 0, 0);
        // Домашняя работа уровня не открывает: она бывает и легче, и труднее его.
        for (task, pupil) in tasks.iter().zip(pupils).filter(|(t, _)| t.origin.is_none()) {
            total += 1;
            // До замера после дело не дошло: о нём ничего не известно.
            let Some(after) = &pupil.after else { continue };
            if after.verdict == Verdict::Pass {
                right += 1;
                if !after.brain {
                    alone += 1;
                    push(&mut s.known, &task.ask);
                }
            } else {
                s.known.retain(|a| *a != task.ask);
                s.homework.add(&task.ask, now);
            }
        }
        if end == StudyEnd::Finished && total > 0 {
            (s.right, s.total) = (right, total);
            let last = s.level + 1 >= LEVELS;
            if passed(right, total) && !last {
                (s.level, s.stuck) = (s.level + 1, 0);
            // Освоено только то, что вышло без мозга: его верные ответы программе не учат.
            } else if last && passed(alone, total) {
                (s.streak, s.stuck) = (s.streak.saturating_add(1), 0);
            } else {
                (s.streak, s.stuck) = (0, s.stuck.saturating_add(1));
            }
        }
        s.next = now.saturating_add(match end {
            // Освоена: отдых до ближайшего повтора.
            StudyEnd::Finished if s.streak >= MASTERED => {
                let due = s.homework.next().map(|at| at.saturating_sub(now));
                due.unwrap_or(7 * DAY).clamp(HOUR, 7 * DAY)
            }
            // Уровень открыт или попытка первая: следующий урок сразу.
            StudyEnd::Finished if s.stuck < STUCK => 0,
            StudyEnd::Finished | StudyEnd::Interrupted => HOUR,
            StudyEnd::Failed => DAY,
        });
        self.save()
    }

    fn entry(&mut self, app: &str) -> &mut Studied {
        let at = self.apps.iter().position(|a| a.app == app);
        let at = at.unwrap_or_else(|| {
            self.apps.push(Studied {
                app: app.to_owned(),
                ..Studied::default()
            });
            self.apps.len() - 1
        });
        &mut self.apps[at]
    }

    fn save(&self) -> io::Result<()> {
        self.path
            .as_ref()
            .map_or(Ok(()), |p| file::write_lines(p, &self.apps))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::super::Attempt;
    use super::*;

    fn after(verdict: Verdict) -> Pupil {
        let a = Attempt {
            verdict,
            ms: 1,
            brain: false,
            lines: Vec::new(),
            clean: true,
            why: String::new(),
            lost: false,
        };
        Pupil {
            before: a.clone(),
            learned: None,
            after: Some(a),
        }
    }

    fn task(ask: &str) -> Task {
        Task {
            ask: ask.to_owned(),
            check: String::new(),
            rows: Vec::new(),
            origin: None,
        }
    }

    #[test]
    fn a_level_opens_at_eighty_percent_and_mastery_or_a_dead_end_lets_it_rest() {
        let apps: Vec<String> = ["a", "b"].map(str::to_owned).to_vec();
        let tasks: Vec<Task> = (0..5).map(|n| task(&format!("дело {n} {{0}}"))).collect();
        let mut j = Journal::default();
        let teach = |j: &mut Journal, app: &str, now, right: usize| {
            j.begin(app, now).unwrap();
            assert!(!j.goes_on(app, now), "уронившая программа ждёт");
            let end = |n| {
                if n < right {
                    Verdict::Pass
                } else {
                    Verdict::Fail
                }
            };
            let pupils: Vec<Pupil> = (0..5).map(|n| after(end(n))).collect();
            j.end(app, now, StudyEnd::Finished, &tasks, &pupils)
                .unwrap();
        };
        assert_eq!(j.next(&apps, 0), Some("a"));
        teach(&mut j, "a", 0, 4);
        assert!(j.level("a") == 1 && j.goes_on("a", 0));
        assert!(
            j.brief("a", 1).contains("1. дело 4 {0}"),
            "недоученное вернётся"
        );
        assert_eq!(j.next(&apps, 1), Some("b"), "сперва незнакомая");
        teach(&mut j, "b", 1, 3);
        assert!(
            j.level("b") == 0 && j.goes_on("b", 1),
            "вторая попытка сразу"
        );
        teach(&mut j, "b", 2, 3);
        assert!(!j.goes_on("b", 3) && j.goes_on("b", 2 * HOUR));
        for now in 3..7 {
            assert!(j.goes_on("a", now));
            teach(&mut j, "a", now, 5);
        }
        assert!(
            j.level("a") == 3 && !j.goes_on("a", 7),
            "освоена, ждёт только недоученное"
        );
        for n in 0..5 {
            j.begin("b", 2 * HOUR + n).unwrap();
        }
        assert_eq!(j.next(&apps, 20 * HOUR), None, "дневной предел");
    }

    #[test]
    fn answers_of_the_brain_are_not_mastery_and_a_failure_is_not_known() {
        let tasks = [task("дело 0 {0}"), task("дело 1 {0}"), task("дело 2 {0}")];
        let mut j = Journal::default();
        let mut by_brain = after(Verdict::Pass);
        by_brain.after.as_mut().unwrap().brain = true;
        let all = |p: &Pupil| [p.clone(), p.clone(), p.clone()];
        let mut lesson = |now, pupils: &[Pupil]| {
            j.begin("a", now).unwrap();
            j.end("a", now, StudyEnd::Finished, &tasks, pupils).unwrap();
            (j.level("a"), j.goes_on("a", now), j.brief("a", now))
        };
        let last = LEVELS - 1;
        for n in 0..u64::from(last) + 2 {
            let _ = lesson(n, &all(&by_brain));
        }
        let (level, _, _) = lesson(10, &all(&by_brain));
        assert_eq!(level, last, "уровни открыты");
        let _ = lesson(11, &all(&after(Verdict::Pass)));
        let (_, more, _) = lesson(12, &all(&by_brain));
        assert!(more, "ответы мозга освоения не дают");
        let (_, _, brief) = lesson(13, &all(&after(Verdict::Fail)));
        assert!(!brief.contains("Already"));
    }
}
