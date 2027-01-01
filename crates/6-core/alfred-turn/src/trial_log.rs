//! Запись пробы: что мозг просил и что ответил код, дело за делом.
//!
//! Журнал хранит одни коды, и причину срыва с настоящими окнами приходилось угадывать. Запись ведётся
//! только с меткой проверки `ALFRED_RUN=test`, в папке данных самой пробы. В жизни хозяина метки нет,
//! и файла нет: в нём слова просьбы и подписи кнопок как есть.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const FILE: &str = "trial.txt";

/// Куда пишется проба и сколько итогов текущего дела уже записано.
#[derive(Debug)]
pub(crate) struct TrialLog {
    path: PathBuf,
    request: String,
    written: usize,
    /// Строки мозга и вопросы судье, чей круг ещё идёт.
    said: String,
}

impl TrialLog {
    /// Запись в папке `dir`, если это проба.
    pub(crate) fn of_run(dir: &Path) -> Option<Self> {
        std::env::var("ALFRED_RUN")
            .is_ok_and(|v| v == "test")
            .then(|| Self::at(dir))
    }

    fn at(dir: &Path) -> Self {
        Self {
            path: dir.join(FILE),
            request: String::new(),
            written: 0,
            said: String::new(),
        }
    }

    /// Строка мозга как есть: код отвечает не на каждую, и по одним итогам не видно, чего он хотел.
    pub(crate) fn heard(&mut self, line: &str) {
        let _ = writeln!(self.said, "  мозг: {line}");
    }

    /// О чём спросили судью и что он ответил.
    pub(crate) fn judged(&mut self, task: &str, deed: &str, said: &str) {
        let task = task.replace('\n', " / ");
        let _ = writeln!(self.said, "  судья: {deed} | {said} | {task}");
    }

    /// Итоги круга `steps`: дописываются только новые. Не записалось: проба идёт дальше.
    pub(crate) fn round(&mut self, request: &str, steps: &[String]) {
        let mut text = String::new();
        if self.request != request || steps.len() < self.written {
            request.clone_into(&mut self.request);
            self.written = 0;
            text = format!("\n? {request}\n");
        }
        text.push_str(&std::mem::take(&mut self.said));
        for step in &steps[self.written..] {
            text.push_str(step);
            text.push('\n');
        }
        self.written = steps.len();
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path);
        if let Ok(mut file) = file {
            let _ = file.write_all(text.as_bytes());
        }
    }

    /// Дело кончено: та же просьба ещё раз это новое дело.
    pub(crate) fn end(&mut self) {
        self.request.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trial_keeps_every_step_once() {
        let dir = std::env::temp_dir().join(format!("alfred-trial-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let mut log = TrialLog::at(&dir);
        let steps = ["open блокнот - ok", "type привет - refused"].map(str::to_owned);
        log.heard("open блокнот");
        log.round("открой блокнот", &steps[..1]);
        log.judged("открой\nблокнот", "write into it", "No");
        log.round("открой блокнот", &steps);
        log.end();
        log.round("открой блокнот", &steps[..1]);
        let text = std::fs::read_to_string(dir.join(FILE));
        assert!(std::fs::remove_dir_all(&dir).is_ok());
        let want = "\n? открой блокнот\n  мозг: open блокнот\nopen блокнот - ok\n  \
                    судья: write into it | No | открой / блокнот\ntype привет - refused\n\
                    \n? открой блокнот\nopen блокнот - ok\n";
        assert_eq!(text.ok().as_deref(), Some(want));
    }
}
