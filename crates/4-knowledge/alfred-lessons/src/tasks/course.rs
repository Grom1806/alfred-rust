//! Ход урока: замер до учёбы, учёба, замер после. Окна и мозг у вызывающего ([`Class`]).

use alfred_plan_cache::SkillBook;
use serde::{Deserialize, Serialize};

use super::{Case, ROWS, Task, may_do};
use crate::tasks::Verdict;

/// Сколько раз мозг решает заново дело, которое не вышло.
const FIXES: usize = 4;
/// Путей короче за дело.
const SHORTCUTS: usize = 2;

/// Каким путём делать задание.
#[derive(Debug, Clone, Copy)]
pub enum How<'a> {
    /// Как обычную просьбу хозяина: сначала выученное, потом мозг.
    Usual,
    /// Снова мозгом; он знает, что не вышло в прошлый раз.
    Fix(&'a str),
    /// Ровно этими строками, без мозга.
    Way(&'a [String]),
}

/// Чем кончилось одно исполнение на чистом листе.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attempt {
    /// Верен ли прочитанный итог.
    pub verdict: Verdict,
    /// Время от просьбы до конца последнего шага.
    pub ms: u64,
    /// Звался ли мозг.
    pub brain: bool,
    /// Удавшиеся действия по порядку.
    pub lines: Vec<String>,
    /// Не было ни одного сорванного шага.
    pub clean: bool,
    /// Почему не вышло: для отчёта и для мозга.
    pub why: String,
    /// Сорвалось не дело, а окно, запуск или мозг: о деле это ничего не говорит.
    #[serde(default)]
    pub lost: bool,
}

impl Attempt {
    /// Попытка, о которой нечего сказать.
    #[must_use]
    pub const fn nothing(why: String, lost: bool) -> Self {
        Self {
            verdict: Verdict::Unknown,
            ms: 0,
            brain: false,
            lines: Vec::new(),
            clean: false,
            why,
            lost,
        }
    }

    /// Неверный повтор без мозга хуже незнания: такой способ забывается. Истина: забыт.
    fn unlearn<C: Class>(&self, case: &Case, class: &mut C) -> bool {
        let wrong = !self.brain && self.verdict == Verdict::Fail;
        if wrong {
            class.say("  выученный способ дал неверный итог: забываю");
            class.forget(case);
        }
        wrong
    }
}

/// Что урок просит у окон и мозга.
pub trait Class {
    /// Исполнить на новом чистом листе. `None`: урок пора прекратить (вернулся хозяин, листа нет).
    fn attempt(&mut self, case: &Case, how: How<'_>) -> Option<Attempt>;
    /// Способы короче этого. Пусто: нет таких.
    fn shorter(&mut self, case: &Case, way: &[String]) -> Vec<Vec<String>>;
    /// Запомнить способ для таких просьб. `false`: не записался.
    fn keep(&mut self, case: &Case, way: &[String]) -> bool;
    /// Забыть способ для таких просьб: на новых данных он дал неверный итог.
    fn forget(&mut self, case: &Case);
    /// Сейчас начнётся этот этап: для дневника попыток.
    fn stage(&mut self, name: &'static str);
    /// Записать пройденное: оборванный урок продолжится отсюда.
    fn save(&mut self, course: &Course);
    /// Сказать о ходе урока.
    fn say(&mut self, line: &str);
}

/// Что вышло с одним видом дела.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pupil {
    /// Первое исполнение, до учёбы.
    pub before: Attempt,
    /// Шагов в запомненном способе; `None`: ничего не запомнено.
    pub learned: Option<usize>,
    /// Исполнение на новых данных после учёбы; `None`: до него не дошло.
    pub after: Option<Attempt>,
}

/// Способ с данными задания `to` вместо данных `from`: тем же кодом, каким он потом подставит
/// слова хозяина. `None`: способ на другие данные не переносится.
fn carried(from: &Case, way: &[String], to: &Case) -> Option<Vec<String>> {
    let mut book = SkillBook::in_memory();
    let lines: Vec<&str> = way.iter().map(String::as_str).collect();
    // Как запоминается потом: у обычного навыка шагов меньше, и длинный способ сюда не прошёл бы.
    book.teach(&from.phrase, "", &lines, None, 0).ok()?;
    let lines = book.lookup(&to.phrase, "")?.lines;
    lines.iter().all(|l| may_do(l)).then_some(lines)
}

fn told(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "верно",
        Verdict::Fail => "НЕВЕРНО",
        Verdict::Unknown => "не прочитано, не засчитано",
    }
}

#[allow(clippy::cast_precision_loss)]
fn report(stage: &str, case: &Case, a: &Attempt) -> String {
    let why = if a.verdict == Verdict::Pass {
        String::new()
    } else {
        format!(" ({})", a.why)
    };
    format!(
        "{stage} | {} | {}{why} | {:.1} с | шагов {} | {}",
        case.phrase,
        told(a.verdict),
        a.ms as f64 / 1000.0,
        a.lines.len(),
        if a.brain {
            "с мозгом"
        } else {
            "без мозга"
        }
    )
}

/// Почему дело дальше не идёт.
enum Stop {
    /// Урок пора прекратить.
    Over,
    /// Сорвалась обстановка: это дело отложено, следующее можно.
    Lost,
}

/// Одно дело на учёбе.
struct Study<'a, C: Class> {
    class: &'a mut C,
    task: &'a Task,
    /// Следующие неиспользованные данные; последние остаются на замер после.
    row: usize,
}

impl<C: Class> Study<'_, C> {
    /// Задание, которого ещё не было.
    fn fresh(&mut self) -> Option<Case> {
        let case = (self.row + 1 < ROWS).then(|| self.task.case(self.row))??;
        self.row += 1;
        Some(case)
    }

    /// Исполнить и сказать.
    fn run(&mut self, case: &Case, how: How<'_>) -> Result<Attempt, Stop> {
        let a = self.class.attempt(case, how).ok_or(Stop::Over)?;
        self.class.say(&report("  учёба", case, &a));
        if a.lost { Err(Stop::Lost) } else { Ok(a) }
    }

    /// Повторить способ без мозга на новых данных. `None`: не вышло или данных больше нет.
    fn repeat(&mut self, from: &Case, way: &[String]) -> Result<Option<(Case, Attempt)>, Stop> {
        let Some(case) = self.fresh() else {
            return Ok(None);
        };
        let Some(lines) = carried(from, way, &case) else {
            self.class
                .say("  способ на другие данные не переносится: не запоминаю");
            return Ok(None);
        };
        let mut a = self.run(&case, How::Way(&lines))?;
        // Навык с сорванным шагом при первой же просьбе хозяина ушёл бы к мозгу.
        let good = a.verdict == Verdict::Pass && a.clean;
        a.lines = lines;
        Ok(good.then_some((case, a)))
    }

    /// Выучить дело: шагов в запомненном способе.
    fn learn(&mut self, first: &Case, before: &Attempt) -> Result<Option<usize>, Stop> {
        let mut done =
            (before.verdict == Verdict::Pass).then(|| (first.clone(), before.lines.clone()));
        // Каждая попытка знает причины всех прошлых: иначе третья повторила бы первую.
        let mut tried: Vec<String> = Vec::new();
        let mut note = |why: &str| {
            if !why.is_empty() && !tried.iter().any(|t| t == why) {
                tried.push(why.to_owned());
            }
            tried.join("\n- ")
        };
        let mut why = note(&before.why);
        let mut fixes = 0;
        let (case, way) = loop {
            if let Some((from, way)) = done.take() {
                if let Some((case, a)) = self.repeat(&from, &way)? {
                    break (case, a.lines);
                }
                why = note(&format!(
                    "the steps `{}` gave the right result once but not for another request of this kind",
                    way.join(" / ")
                ));
            }
            if fixes == FIXES {
                return Ok(None);
            }
            fixes += 1;
            let Some(case) = self.fresh() else {
                return Ok(None);
            };
            let a = self.run(&case, How::Fix(&why))?;
            if a.verdict == Verdict::Pass {
                done = Some((case, a.lines));
            } else {
                why = note(&a.why);
            }
        };
        if !self.class.keep(&case, &way) {
            self.class.say("  способ не записался");
            return Ok(None);
        }
        let steps = self.shorten(&case, &way)?;
        self.class.say(&format!(
            "  запомнил: шагов {steps}, вышло на двух разных заданиях"
        ));
        Ok(Some(steps))
    }

    /// Заменить запомненный способ коротким, если короткий тоже вышел дважды на разных данных.
    fn shorten(&mut self, from: &Case, way: &[String]) -> Result<usize, Stop> {
        // Нужны две новые пробы; без них искать незачем.
        if way.len() < 2 || self.row + 2 >= ROWS {
            return Ok(way.len());
        }
        let ways = self.class.shorter(from, way);
        for short in ways.into_iter().take(SHORTCUTS) {
            if short.len() >= way.len() || self.row + 2 >= ROWS {
                continue;
            }
            let Some((_, a)) = self.repeat(from, &short)? else {
                continue;
            };
            let Some((case, b)) = self.repeat(from, &short)? else {
                continue;
            };
            if a.clean && self.class.keep(&case, &b.lines) {
                return Ok(short.len());
            }
        }
        Ok(way.len())
    }
}

/// Урок: задания и что по ним пройдено. Записанный продолжается с первого непройденного.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Course {
    pub(super) tasks: Vec<Task>,
    /// По одному на задание, исполненное до учёбы, в порядке заданий.
    pub(super) pupils: Vec<Pupil>,
    /// Дела до этого уже прошли учёбу или отложены.
    pub(super) taught: usize,
}

impl Course {
    /// Новый урок.
    #[must_use]
    pub fn new(tasks: Vec<Task>) -> Self {
        // Дело без заданий сбило бы счёт остальных.
        let whole = |t: &Task| t.case(0).is_some() && t.case(ROWS - 1).is_some();
        Self {
            tasks: tasks.into_iter().filter(whole).collect(),
            ..Self::default()
        }
    }

    /// Задания урока.
    #[must_use]
    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// Что вышло; короче заданий, если до остальных не дошло.
    #[must_use]
    pub fn pupils(&self) -> &[Pupil] {
        &self.pupils
    }

    /// Доведён ли урок до конца: каждое дело измерено и после учёбы.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.pupils.len() == self.tasks.len() && self.pupils.iter().all(|p| p.after.is_some())
    }

    /// Пройти, что осталось. Каждое дело доводится до конца: замер до, учёба, замер после на новых
    /// данных, запись; потом следующее. Дело, сорванное не по своей вине, остаётся следующему
    /// уроку. Прекращённый урок хранит то, что успел.
    pub fn go<C: Class>(&mut self, class: &mut C) {
        for at in 0..self.tasks.len() {
            let gone = matches!(self.pass(at, class), Err(Stop::Over));
            class.save(self);
            if gone {
                return;
            }
        }
    }

    fn pass<C: Class>(&mut self, at: usize, class: &mut C) -> Result<(), Stop> {
        let task = &self.tasks[at];
        let (Some(first), Some(last)) = (task.case(0), task.case(ROWS - 1)) else {
            return Ok(());
        };
        if self.pupils.get(at).is_none_or(|p| p.before.lost) {
            class.stage("до");
            let before = class.attempt(&first, How::Usual).ok_or(Stop::Over)?;
            class.say(&report("до", &first, &before));
            before.unlearn(&first, class);
            let pupil = Pupil {
                before,
                learned: None,
                after: None,
            };
            if at < self.pupils.len() {
                self.pupils[at] = pupil;
            } else {
                self.pupils.push(pupil);
            }
            // Дело, начатое заново, учится заново.
            self.taught = self.taught.min(at);
            class.save(self);
        }
        if self.pupils[at].before.lost {
            return Err(Stop::Lost);
        }
        if self.pupils[at].after.is_some() {
            return Ok(());
        }
        if self.taught <= at {
            class.stage("учёба");
            class.say(&format!("дело: {}", task.ask));
            let mut study = Study {
                class: &mut *class,
                task,
                row: 1,
            };
            let learned = study.learn(&first, &self.pupils[at].before);
            if matches!(learned, Err(Stop::Lost)) {
                self.pupils[at].before.lost = true;
            }
            self.pupils[at].learned = learned?;
            self.taught = at + 1;
            class.save(self);
        }
        class.stage("после");
        let after = class.attempt(&last, How::Usual).ok_or(Stop::Over)?;
        class.say(&report("после", &last, &after));
        if after.lost {
            return Err(Stop::Lost);
        }
        if after.unlearn(&last, class) {
            self.pupils[at].learned = None;
        }
        self.pupils[at].after = Some(after);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Check;
    use super::*;

    /// Целая работа длиннее обычного навыка, и её тоже надо уметь повторить на других данных.
    #[test]
    fn a_long_way_is_carried_to_other_data() {
        let case = |word: &str| Case {
            phrase: format!("напиши «{word}» и оформи"),
            check: Check::Text(word.into()),
            lasting: true,
        };
        let mut way = vec!["type кот".to_owned()];
        way.extend((0..12).map(|n| format!("press Вид {n}")));
        let carried = carried(&case("кот"), &way, &case("пёс"));
        assert_eq!(
            carried.map(|w| (w.len(), w[0].clone())),
            Some((13, "type пёс".to_owned()))
        );
    }
}
