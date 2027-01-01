//! Решение по одной просьбе: проверки по порядку, потом дело.

use std::time::{Duration, Instant};

use crate::policy;
use crate::protocol::{Answer, Ask};

/// Столько окно должно молчать, пока помощник смотрит на него, чтобы считаться зависшим. Занятая
/// сохранением программа тоже может молчать всё это время, поэтому Альфред просит остановить, только
/// если хозяин велел закрыть силой.
const SILENT: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Остановить можно только окно, которое недавно просили закрыться.
const REMEMBER: Duration = Duration::from_secs(60);

/// Что известно о программе окна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Номер процесса.
    pub pid: u32,
    /// Полный путь её файла.
    pub exe: String,
    /// Запущена тем же пользователем.
    pub same_user: bool,
    /// Работает с правами администратора.
    pub elevated: bool,
}

/// Windows глазами помощника.
pub trait Ops {
    /// Открытый процесс: пока он держится, его номер не достанется другой программе.
    type Program;

    /// Программа, которой принадлежит окно. `None`: окна нет или к процессу нет доступа.
    fn program_of(&self, hwnd: u64) -> Option<(Self::Program, Facts)>;
    /// Попросить окно закрыться.
    fn ask_close(&self, hwnd: u64) -> bool;
    /// Считает ли Windows окно зависшим.
    fn hung(&self, hwnd: u64) -> bool;
    /// Остановить программу и дождаться, что её нет.
    fn stop(&self, program: &Self::Program) -> bool;
    /// Сейчас.
    fn now(&self) -> Instant;
    /// Подождать.
    fn sleep(&self, time: Duration);
}

/// Помощник: помнит только последнее окно, которое просил закрыться.
#[derive(Debug, Default)]
pub struct Judge {
    asked: Option<(u64, u32, Instant)>,
}

impl Judge {
    /// Выполнить просьбу. Второе: имя файла программы, для журнала.
    pub fn answer<O: Ops>(&mut self, ops: &O, ask: Ask) -> (Answer, String) {
        let hwnd = match ask {
            Ask::Close { hwnd } | Ask::Stop { hwnd, .. } => hwnd,
        };
        let Some((program, facts)) = ops.program_of(hwnd) else {
            return (Answer::Gone, String::new());
        };
        let name = policy::file_name(&facts.exe).to_owned();
        let told = if policy::protected(&facts.exe) {
            Answer::Protected
        } else if !facts.same_user || !facts.elevated {
            // Без прав администратора Альфред закрывает сам.
            Answer::NotMine
        } else {
            match ask {
                Ask::Close { .. } => self.close(ops, hwnd, facts.pid),
                Ask::Stop { pid, .. } => self.stop(ops, hwnd, pid, &program, &facts),
            }
        };
        (told, name)
    }

    fn close<O: Ops>(&mut self, ops: &O, hwnd: u64, pid: u32) -> Answer {
        if !ops.ask_close(hwnd) {
            return Answer::Failed;
        }
        self.asked = Some((hwnd, pid, ops.now()));
        Answer::Asked
    }

    fn stop<O: Ops>(
        &mut self,
        ops: &O,
        hwnd: u64,
        pid: u32,
        program: &O::Program,
        facts: &Facts,
    ) -> Answer {
        let asked = self.asked.take().is_some_and(|(window, owner, when)| {
            (window, owner) == (hwnd, pid) && ops.now().duration_since(when) <= REMEMBER
        });
        if !asked || facts.pid != pid {
            return Answer::Denied;
        }
        if policy::only_ask(&facts.exe) {
            return Answer::Working;
        }
        let until = ops.now() + SILENT;
        loop {
            if !ops.hung(hwnd) {
                return Answer::Alive;
            }
            if ops.now() >= until {
                break;
            }
            ops.sleep(LOOK_EVERY);
        }
        if ops.stop(program) {
            Answer::Stopped
        } else {
            Answer::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fake {
        facts: Facts,
        /// Сколько ещё взглядов окно молчит.
        silent: Cell<u32>,
        now: Cell<Instant>,
        deeds: RefCell<Vec<&'static str>>,
    }

    impl Ops for Fake {
        type Program = ();
        fn program_of(&self, hwnd: u64) -> Option<((), Facts)> {
            (hwnd == 50).then(|| ((), self.facts.clone()))
        }
        fn ask_close(&self, _: u64) -> bool {
            self.deeds.borrow_mut().push("close");
            true
        }
        fn hung(&self, _: u64) -> bool {
            let left = self.silent.get();
            self.silent.set(left.saturating_sub(1));
            left > 0
        }
        fn stop(&self, (): &()) -> bool {
            self.deeds.borrow_mut().push("stop");
            true
        }
        fn now(&self) -> Instant {
            self.now.get()
        }
        fn sleep(&self, time: Duration) {
            self.now.set(self.now.get() + time);
        }
    }

    fn fake(exe: &str) -> Fake {
        Fake {
            facts: Facts {
                pid: 700,
                exe: exe.to_owned(),
                same_user: true,
                elevated: true,
            },
            silent: Cell::new(u32::MAX),
            now: Cell::new(Instant::now()),
            deeds: RefCell::default(),
        }
    }

    const CLOSE: Ask = Ask::Close { hwnd: 50 };
    const STOP: Ask = Ask::Stop { hwnd: 50, pid: 700 };

    #[test]
    fn a_hung_window_is_asked_first_and_stopped_once() {
        let (ops, mut judge) = (fake("Taskmgr.exe"), Judge::default());
        assert_eq!(judge.answer(&ops, STOP).0, Answer::Denied);
        assert_eq!(judge.answer(&ops, CLOSE).0, Answer::Asked);
        assert_eq!(judge.answer(&ops, STOP).0, Answer::Stopped);
        assert_eq!(judge.answer(&ops, STOP).0, Answer::Denied);
        assert_eq!(*ops.deeds.borrow(), ["close", "stop"]);
    }

    #[test]
    fn a_window_that_answers_once_or_another_pid_is_left_alone() {
        let (ops, mut judge) = (fake("Taskmgr.exe"), Judge::default());
        judge.answer(&ops, CLOSE);
        ops.silent.set(5);
        assert_eq!(judge.answer(&ops, STOP).0, Answer::Alive);
        judge.answer(&ops, CLOSE);
        let other = Ask::Stop { hwnd: 50, pid: 701 };
        assert_eq!(judge.answer(&ops, other).0, Answer::Denied);
        assert!(!ops.deeds.borrow().contains(&"stop"));
    }

    #[test]
    fn guard_strangers_and_working_programs() {
        let ops = fake("MsMpEng.exe");
        assert_eq!(Judge::default().answer(&ops, CLOSE).0, Answer::Protected);
        for (same_user, elevated) in [(false, true), (true, false)] {
            let mut ops = fake("Taskmgr.exe");
            ops.facts.same_user = same_user;
            ops.facts.elevated = elevated;
            assert_eq!(Judge::default().answer(&ops, CLOSE).0, Answer::NotMine);
            assert!(ops.deeds.borrow().is_empty());
        }
        let (ops, mut judge) = (fake("powershell.exe"), Judge::default());
        assert_eq!(judge.answer(&ops, CLOSE).0, Answer::Asked);
        assert_eq!(judge.answer(&ops, STOP).0, Answer::Working);
        assert_eq!(*ops.deeds.borrow(), ["close"]);
    }
}
