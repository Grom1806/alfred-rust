//! «Почему закрылась игра?»: последние падения и зависания программ из журнала Windows.
//!
//! Берутся только имя программы, имя сбойной библиотеки, код и давность. Пути, версии и прочие
//! параметры события из журнала не выходят.

use std::time::Duration;

use serde::Deserialize;

use crate::error::RunError;
use crate::probe::{Many, fetch, scripts};
use crate::process;
use crate::runner::Runner;

/// За сколько суток смотрим журнал: о более старом падении так не спрашивают.
const DAYS: u32 = 3;
/// Хозяин ждёт ответа, поэтому срок короче, чем у осмотра.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Одно падение или зависание.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// Файл программы без папки: `GTA5.exe`.
    pub program: String,
    /// Библиотека, где случился сбой, без папки. У зависания пустая.
    pub module: String,
    /// Код исключения; у зависания его нет.
    pub code: Option<u32>,
    /// Минут назад.
    pub minutes: u64,
}

/// Откуда берутся падения: журнал Windows или заготовка для тестов.
pub trait CrashLog: Send + Sync {
    /// Падения за трое суток, свежие первыми.
    ///
    /// # Errors
    /// [`RunError`], если журнал не прочитался. Пустой список не ошибка.
    fn recent(&self) -> Result<Vec<Crash>, RunError>;
}

/// Настоящий журнал. Вне Windows всегда [`RunError::Unavailable`].
#[derive(Clone, Copy, Debug, Default)]
pub struct EventLog;

impl Runner for EventLog {
    fn run(&self, script: &str) -> Result<String, RunError> {
        process::run(script, TIMEOUT)
    }
}

impl CrashLog for EventLog {
    fn recent(&self) -> Result<Vec<Crash>, RunError> {
        read(self)
    }
}

#[derive(Deserialize)]
struct Row {
    /// Номер события.
    i: u32,
    /// Минут назад.
    m: i64,
    /// Программа.
    a: String,
    /// Сбойная библиотека.
    #[serde(default)]
    o: Option<String>,
    /// Код исключения шестнадцатерично.
    #[serde(default)]
    c: Option<String>,
}

fn read(runner: &dyn Runner) -> Result<Vec<Crash>, RunError> {
    let rows: Many<Row> = fetch(runner, &scripts::crashes(DAYS))?;
    let mut all: Vec<Crash> = rows.0.into_iter().filter_map(crash).collect();
    all.sort_by_key(|c| c.minutes);
    Ok(all)
}

fn crash(row: Row) -> Option<Crash> {
    let fell = row.i == 1000;
    let code = row.c.filter(|_| fell).and_then(|c| {
        let hex = c.trim().trim_start_matches("0x");
        u32::from_str_radix(hex, 16).ok()
    });
    let module = row.o.filter(|_| fell).unwrap_or_default();
    Some(Crash {
        program: file_name(&row.a).filter(|p| !p.is_empty())?,
        module: file_name(&module).unwrap_or_default(),
        code,
        // Часы могли перевести назад.
        minutes: u64::try_from(row.m).unwrap_or(0),
    })
}

/// Имя без папки: некоторые программы пишут в журнал полный путь.
fn file_name(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?.trim();
    (name.chars().count() <= 100).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Crash, read};
    use crate::error::RunError;
    use crate::runner::Runner;

    struct Says(&'static str);
    impl Runner for Says {
        fn run(&self, _script: &str) -> Result<String, RunError> {
            Ok(self.0.to_owned())
        }
    }

    #[test]
    fn crashes_come_newest_first_and_without_folders() {
        let rows = r#"[{"i":1002,"m":90,"a":"EXCEL.EXE","o":"01db","c":"ffff"},
            {"i":1000,"m":4,"a":"C:\\Users\\me\\GTA5.exe","o":"ntdll.dll","c":"c0000005"}]"#;
        let crash = |program: &str, module: &str, code, minutes| Crash {
            program: program.into(),
            module: module.into(),
            code,
            minutes,
        };
        assert_eq!(
            read(&Says(rows)).unwrap_or_default(),
            [
                crash("GTA5.exe", "ntdll.dll", Some(0xC000_0005), 4),
                crash("EXCEL.EXE", "", None, 90),
            ]
        );
        assert!(read(&Says("")).is_ok_and(|c| c.is_empty()));
        assert!(read(&Says("мусор")).is_err());
    }
}
