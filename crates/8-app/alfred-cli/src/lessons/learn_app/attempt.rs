//! Одна попытка урока: лист, дело, два судьи, уборка. Сбой обстановки (чужое окно, медленный
//! запуск, молчание мозга) стоит попытки, а не урока.

use std::fmt::Write as _;
use std::time::Duration;

use alfred_domain::{TurnEvent, WindowRef};
use alfred_lessons::tasks::Verdict;
use alfred_lessons::tasks::{
    Attempt, Case, Check, Class, Course, Failure, How, SHORTER_SYSTEM, Seen, Sheet, advice, agreed,
    answer_typed, captions, may_do, question, sheet_of, verdicts,
};

use super::{Classroom, Done, Front, Room, Trace, ends, landed, reason, steps};

/// Сколько раз перечитать итог: программа показывает его не сразу.
const CHECKS: usize = 6;
const CHECK_PAUSE: Duration = Duration::from_millis(150);
/// Сбоев подряд на одном задании: потом следующее.
const HERE: usize = 2;
/// Сбоев подряд за урок: дальше ждать нечего, пройденное продолжит следующий урок.
const FAULTS: usize = 6;
/// Пауза после первого, второго и следующих сбоев подряд, секунд.
const PAUSES: [u64; 4] = [10, 30, 60, 120];
/// Разговоров с мозгом за урок: дела, судья, наставник и пути короче вместе. На учёбе мозг не
/// бережём, но урок, который ходит по кругу, обязан кончиться.
pub(super) const ASKS: usize = 160;
/// Из них столько остаётся на замер после: начатое дело обязано быть измерено.
pub(super) const RESERVE: usize = 8;

/// Имя последнего этапа: замер после учёбы.
const LAST: &str = "после";
const STUDY: &str = "учёба";

/// Итог на листе есть, но сделала его не программа.
const TYPED: &str = "you typed the ready answer yourself; type the given values as they are and let a \
command of the program make the result";
/// Судьи разошлись или второй не разглядел.
const DISPUTED: &str = "the result was not confirmed by the second reader";

/// Сорвалось не дело, а обстановка.
#[derive(Debug, Clone)]
pub(super) struct Fault {
    /// Слово для дневника попыток.
    code: &'static str,
    /// Для отчёта.
    why: String,
}

impl Fault {
    pub(super) fn new(code: &'static str, why: impl Into<String>) -> Self {
        Self {
            code,
            why: why.into(),
        }
    }
}

/// Почему попытки не было.
enum Miss {
    /// Вернулся хозяин.
    Owner,
    Fault(Fault),
}

impl<R: Room> Classroom<'_, R> {
    /// Кончились ли разговоры на этом этапе.
    fn spent(&self) -> bool {
        let kept = if self.stage == LAST { 0 } else { RESERVE };
        self.asked + kept >= ASKS
    }

    /// Что прочитал код. Не прошедшему испытание не верим.
    fn read(&self, case: &Case, window: WindowRef, sheet: Option<&Sheet>) -> Option<bool> {
        let told = case.check.holds(&*self.hands, window, sheet, true);
        told.filter(|_| self.mind.reader)
    }

    /// Итог задания: прочитанный, а не предполагаемый.
    fn judge(&self, case: &Case, window: WindowRef, sheet: Option<&Sheet>) -> Verdict {
        let mut told = None;
        for ask in 0..CHECKS {
            if ask > 0 {
                std::thread::sleep(CHECK_PAUSE);
            }
            if self.room.stopped() || !matches!(self.room.front(), Front::Own) {
                return Verdict::Unknown;
            }
            told = self.read(case, window, sheet);
            if told == Some(true) {
                break;
            }
        }
        match told {
            // Вопрос поверх листа: дело не кончено, как бы ни выглядел лист под ним.
            Some(true) if !self.room.asks() => Verdict::Pass,
            Some(_) => Verdict::Fail,
            None if self.room.asks() => Verdict::Fail,
            None => Verdict::Unknown,
        }
    }

    /// Слово второго судьи поверх прочитанного кодом. Неверное по коду ему не показываем: засчитано
    /// оно не будет.
    fn second(
        &mut self,
        case: &Case,
        code: Verdict,
        before: Option<&[u8]>,
    ) -> Result<(Verdict, bool), Miss> {
        // Один, без кода, он судит только текст листа: полей и подписей на испытании не было.
        let able = match code {
            Verdict::Pass => true,
            Verdict::Fail => false,
            Verdict::Unknown => matches!(case.check, Check::Text(_)),
        };
        let Some(referee) = self.mind.referee.filter(|_| able) else {
            return Ok((code, false));
        };
        let want = case.check.to_string();
        let seen = match (before, self.room.shot()) {
            (Some(before), Some(after)) => {
                let asked = question(&[(&case.phrase, &want)]);
                self.asked += 1;
                let Some(reply) = referee(&asked, &[before, &after]) else {
                    let _ = self.after(&Done::default());
                    if self.room.stopped() {
                        return Err(Miss::Owner);
                    }
                    let why = "проверяющий мозг не ответил";
                    return Err(Miss::Fault(Fault::new("referee", why)));
                };
                verdicts(&reply, 1).first().copied()
            }
            _ => None,
        };
        let read = (code == Verdict::Pass).then_some(true);
        let verdict = match agreed(read, seen.unwrap_or(Seen::Unclear)) {
            Some(true) => Verdict::Pass,
            Some(false) => Verdict::Fail,
            None => Verdict::Unknown,
        };
        let disputed = verdict == Verdict::Unknown;
        self.disputes = if disputed { self.disputes + 1 } else { 0 };
        if self.disputes == 2 {
            (self.notes.print)(
                "второй раз подряд дело не засчитано из-за проверки: судьи не сошлись или итог не \
                 разглядеть",
            );
        }
        Ok((verdict, disputed))
    }

    /// Почему не вышло: для мозга и отчёта.
    fn why(&self, case: &Case, window: WindowRef, done: &Done, lines: &[String]) -> String {
        let mut why = String::new();
        if let Some(line) = &done.refused {
            let _ = write!(why, "stopped: {line}; ");
        } else if let Some(note) = done.note {
            let _ = write!(why, "{note} ");
        }
        if let Some(plan) = &done.plan {
            let failed = plan.events.iter().find_map(|e| match e {
                TurnEvent::Outcome { outcome, .. } if !landed(outcome) => Some(outcome),
                _ => None,
            });
            if let Some(outcome) = failed {
                let _ = write!(why, "a step failed: {}; ", reason(outcome));
            }
        }
        if self.room.asks() {
            why.push_str("the program is waiting for an answer in a dialog; ");
        }
        let _ = write!(
            why,
            "not seen at the end: `{}`; steps that worked: {}",
            case.check,
            if lines.is_empty() {
                "none".to_owned()
            } else {
                lines.join(" / ")
            }
        );
        // Мозг видит кнопки, а строку состояния нет: по ней он поймёт, что получилось на деле.
        if matches!(case.check, Check::Shown(_))
            && !self.room.stopped()
            && matches!(self.room.front(), Front::Own)
        {
            let now = captions(&*self.hands, window);
            if !now.is_empty() {
                let _ = write!(why, "; captions of the window then: {}", now.join("; "));
            }
        }
        why
    }

    /// Разбор срыва: причина вместе с советом наставника. Он молчит: остаётся одна причина.
    fn advised(
        &mut self,
        case: &Case,
        why: String,
        lines: &[String],
        shots: &[Option<Vec<u8>>; 2],
    ) -> String {
        let Some(mentor) = self.mind.mentor.filter(|_| !self.spent()) else {
            return why;
        };
        let asked = Failure {
            ask: &case.phrase,
            want: &case.check.to_string(),
            steps: lines,
            why: &why,
            labels: &self.mind.labels,
        }
        .question();
        let seen: Vec<&[u8]> = match shots {
            [Some(before), Some(after)] => vec![before, after],
            _ => Vec::new(),
        };
        self.asked += 1;
        match mentor(&asked, &seen).as_deref().and_then(advice) {
            Some(said) => {
                (self.notes.print)(&format!("  наставник: {said}"));
                format!("{why}; what to change: {said}")
            }
            None => why,
        }
    }

    /// Верное дело с мозгом идёт в листок программы. Не на замере после: он только меряет.
    fn note_leaf(&mut self, case: &Case, done: &Done) {
        let plan = done.plan.as_ref().filter(|_| done.brain);
        if let Some(plan) = plan.filter(|_| self.stage != LAST && !self.spent()) {
            self.engine.lesson_passed(&case.phrase, plan);
            self.asked += (self.mind.leaf)();
        }
    }

    /// Закрыть лист. Отдаёт сбой, если задание сорвано или лист не закрылся.
    fn after(&mut self, done: &Done) -> Option<Fault> {
        // Под рукой хозяина ничего не закрывается.
        if self.room.stopped() {
            return None;
        }
        // Вперёд вышло не своё: сейчас ничего не закрываем и фокус не забираем, уборка после паузы.
        if done.over.is_some() {
            return done.over.clone();
        }
        let left = self.room.leave();
        // Хозяин мог вернуться и посреди уборки: тогда урок уступает.
        (!left && !self.room.stopped()).then(|| Fault::new("close", "учебный лист не закрылся"))
    }

    /// Открыть чистый лист и убедиться, что впереди он.
    fn open(&mut self) -> Result<WindowRef, Miss> {
        let opened = self.room.fresh();
        if self.room.stopped() {
            return Err(Miss::Owner);
        }
        let window = opened.map_err(|why| Miss::Fault(Fault::new("open", why)))?;
        let front = self.room.front();
        if self.room.stopped() {
            return Err(Miss::Owner);
        }
        if !matches!(front, Front::Own) {
            let lost = || Fault::new("lost", "свой лист не впереди");
            return Err(Miss::Fault(ends(&front).unwrap_or_else(lost)));
        }
        Ok(window)
    }

    /// Одна попытка на новом листе.
    fn once(&mut self, case: &Case, how: How<'_>) -> Result<(Attempt, &'static str), Miss> {
        let mut brain = (!matches!(how, How::Way(_))).then(|| (self.mind.brains)());
        if let Some(brain) = &mut brain {
            brain.warm();
            self.asked += 1;
        }
        let window = self.open()?;
        let sheet = sheet_of(&*self.hands);
        let judged = self.mind.referee.is_some();
        // Искомое уже видно или не читается: потом его не отличить от сделанного. Нечитаемое ещё
        // может решить второй судья: он сравнит два снимка.
        let already = case.check.holds(&*self.hands, window, sheet.as_ref(), true);
        if already == Some(true)
            || already.is_none() && !(judged && matches!(case.check, Check::Text(_)))
        {
            self.fault = self.after(&Done::default());
            if self.room.stopped() {
                return Err(Miss::Owner);
            }
            let why = format!("`{}` cannot be told apart before the task", case.check);
            return Ok((Attempt::nothing(why, false), "same"));
        }
        // Совет нужен, только если дело будут делать ещё раз: не на замере после.
        let teach = self.mind.mentor.is_some() && self.stage != LAST && !matches!(how, How::Way(_));
        let before = (judged || teach).then(|| self.room.shot()).flatten();
        let mut done = self.act(case, how, brain);
        let code = self.judge(case, window, sheet.as_ref());
        if done.over.is_none() {
            done.over = ends(&self.room.front());
        }
        let mute = done.brain
            && done.refused.is_none()
            && done.plan.as_ref().is_none_or(|p| p.lines.is_empty());
        if let Some(note) = done.note.filter(|_| mute && done.over.is_none()) {
            let closed = self.after(&done);
            return Err(if self.room.stopped() {
                Miss::Owner
            } else {
                Miss::Fault(closed.unwrap_or_else(|| Fault::new("silent", note)))
            });
        }
        if let Some(fault) = done.over.take() {
            return Err(if self.room.stopped() {
                Miss::Owner
            } else {
                Miss::Fault(fault)
            });
        }
        if self.room.stopped() {
            return Err(Miss::Owner);
        }
        let (lines, clean) = done.plan.as_ref().map_or_default(steps);
        // Все строки, и сбойные тоже: напечатанное с неясным итогом всё равно напечатано.
        let typed = done.plan.as_ref().is_some_and(|p| {
            let all: Vec<&str> = p.lines.iter().map(|l| &**l).collect();
            answer_typed(&case.check, &case.phrase, &all)
        });
        // Готовый ответ не засчитывается, что бы ни сказали судьи.
        let (verdict, code) = if typed && code != Verdict::Fail {
            (Verdict::Fail, "typed")
        } else {
            match self.second(case, code, before.as_deref())? {
                (Verdict::Pass, _) => (Verdict::Pass, "right"),
                (Verdict::Fail, _) => (Verdict::Fail, "wrong"),
                (Verdict::Unknown, true) => (Verdict::Unknown, "dispute"),
                (Verdict::Unknown, false) => (Verdict::Unknown, "unread"),
            }
        };
        let why = match code {
            "right" => String::new(),
            "typed" => TYPED.to_owned(),
            "dispute" => format!("{DISPUTED}: `{}`", case.check),
            _ => self.why(case, window, &done, &lines),
        };
        let teach = teach && verdict != Verdict::Pass;
        let shots = [before, teach.then(|| self.room.shot()).flatten()];
        self.fault = self.after(&done);
        // Под рукой хозяина не вышло что угодно: попытка не в счёт.
        if self.room.stopped() {
            return Err(Miss::Owner);
        }
        // Лист уже закрыт: пока наставник думает, экран свободен.
        let why = if teach && done.brain {
            self.advised(case, why, &lines, &shots)
        } else {
            why
        };
        if verdict == Verdict::Pass {
            self.note_leaf(case, &done);
        }
        let clean = clean && done.refused.is_none();
        let attempt = Attempt {
            verdict,
            ms: done.ms,
            brain: done.brain,
            lines,
            clean,
            why,
            lost: false,
        };
        Ok((attempt, code))
    }

    /// Убрать после сбоя и выждать. `false`: сбоев подряд слишком много.
    pub(super) fn mend(&mut self) -> bool {
        while let Some(fault) = self.fault.take() {
            self.faults += 1;
            if self.faults >= FAULTS {
                self.over = Some(format!("{}; сбоев подряд {}", fault.why, self.faults));
                return false;
            }
            let pause = PAUSES[(self.faults - 1).min(PAUSES.len() - 1)];
            (self.notes.print)(&format!(
                "сбой: {}; пробую снова через {pause} с",
                fault.why
            ));
            if let Err(why) = self.room.recover(Duration::from_secs(pause))
                && !self.room.stopped()
            {
                self.fault = Some(Fault::new("recover", why));
            }
        }
        true
    }

    fn trace(&self, how: How<'_>, code: &'static str, a: Option<&Attempt>) {
        (self.notes.trace)(&Trace {
            app: self.app.as_str(),
            stage: self.stage,
            how: match how {
                How::Usual => "usual",
                How::Fix(_) => "fix",
                How::Way(_) => "way",
            },
            code,
            ms: a.map_or(0, |a| a.ms),
            brain: a.is_some_and(|a| a.brain),
            steps: a.map_or(0, |a| a.lines.len()),
        });
    }
}

impl<R: Room> Class for Classroom<'_, R> {
    fn attempt(&mut self, case: &Case, how: How<'_>) -> Option<Attempt> {
        let mut here = 0;
        while self.over.is_none() {
            if self.room.stopped()
                && let Err(why) = self.room.resume()
            {
                self.over = Some(why);
                break;
            }
            if !self.mend() {
                break;
            }
            if self.spent() {
                // Учёба этого дела кончается ни с чем, и за ней идёт замер.
                if self.stage == STUDY {
                    return Some(Attempt::nothing("no brain calls left".to_owned(), false));
                }
                self.over = Some(format!("потолок урока: {ASKS} разговоров с мозгом"));
                break;
            }
            if self.room.stopped() {
                continue;
            }
            match self.once(case, how) {
                Ok((attempt, code)) => {
                    self.trace(how, code, Some(&attempt));
                    self.faults = 0;
                    return Some(attempt);
                }
                Err(Miss::Owner) => self.trace(how, "owner", None),
                Err(Miss::Fault(fault)) => {
                    self.trace(how, fault.code, None);
                    here += 1;
                    let why = fault.why.clone();
                    self.fault = Some(fault);
                    if here >= HERE {
                        return Some(Attempt::nothing(why, true));
                    }
                }
            }
        }
        None
    }

    fn forget(&mut self, case: &Case) {
        self.engine.forget_way(&self.app, &case.phrase);
    }

    fn stage(&mut self, name: &'static str) {
        self.stage = name;
    }

    fn save(&mut self, course: &Course) {
        (self.notes.save)(course);
    }

    fn shorter(&mut self, case: &Case, way: &[String]) -> Vec<Vec<String>> {
        if self.spent() {
            return Vec::new();
        }
        let user = format!(
            "Request: {}\nSteps now:\n{}\n\nFacts about the program (data):\n{}",
            case.phrase,
            way.join("\n"),
            self.mind.labels
        );
        self.asked += 1;
        let reply = (self.mind.ask)(SHORTER_SYSTEM, &user).unwrap_or_default();
        reply
            .split("---")
            .map(|part| {
                let lines = part.lines().map(|l| l.trim().trim_matches('`').trim());
                let lines = lines.filter(|l| !l.is_empty()).map(str::to_owned);
                lines.collect::<Vec<_>>()
            })
            .filter(|way| !way.is_empty() && way.iter().all(|l| may_do(l)))
            .collect()
    }

    fn keep(&mut self, case: &Case, way: &[String]) -> bool {
        let check = case.lasting.then(|| case.check.to_string());
        self.engine
            .teach_way(&self.app, &case.phrase, way, check.as_deref())
    }

    fn say(&mut self, line: &str) {
        (self.notes.print)(line);
    }
}
