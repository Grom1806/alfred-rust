//! Сторож: тот же exe запускает Альфреда дочерним процессом, ждёт его и поднимает после падения.
//!
//! Падение отличается от выхода по коду. Закрытый хозяином (словом, окном, диспетчером задач,
//! выходом из Windows) Альфред не поднимается. В журнал идут только место в коде, код выхода и
//! время: текст паники может содержать слова хозяина.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus};
use std::time::{Duration, Instant};

/// Переменная поднятого после падения процесса.
pub(crate) const RAISED: &str = "ALFRED_RAISED";

/// Подъёмов подряд, не больше.
const MAX_RAISES: u32 = 3;
/// Проработал столько: прошлые падения уже не «подряд».
const STEADY: Duration = Duration::from_mins(10);
/// Пауза перед подъёмом, растёт с каждым.
const PAUSE: Duration = Duration::from_secs(2);
/// Журнал падений длиннее этого начинается заново.
const LOG_LIMIT: u64 = 64 * 1024;

/// Чем кончился процесс.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// Вышел сам или его закрыли.
    Quit(u8),
    /// Упал.
    Crashed(i32),
}

/// Код Windows: падения это отрицательные `NTSTATUS` (0xC0000409 даёт `abort` после паники).
#[cfg(any(windows, test))]
fn end_of_code(code: i32) -> End {
    /// Закрыли окно консоли или нажали Ctrl+C.
    const CTRL_C: u32 = 0xC000_013A;
    /// Процесс не успел начаться: Windows завершает работу.
    const LOGOFF: u32 = 0xC000_0142;
    if code < 0 && ![CTRL_C, LOGOFF].contains(&code.cast_unsigned()) {
        End::Crashed(code)
    } else {
        End::Quit(u8::try_from(code).unwrap_or(1))
    }
}

#[cfg(windows)]
fn end_of(status: ExitStatus) -> End {
    end_of_code(status.code().unwrap_or(1))
}

#[cfg(unix)]
fn end_of(status: ExitStatus) -> End {
    use std::os::unix::process::ExitStatusExt as _;
    match status.signal() {
        // ILL, TRAP, ABRT, BUS, FPE, SEGV: программа упала сама.
        Some(s @ (4..=8 | 11)) => End::Crashed(s),
        Some(_) => End::Quit(1),
        None => End::Quit(
            status
                .code()
                .and_then(|c| u8::try_from(c).ok())
                .unwrap_or(1),
        ),
    }
}

/// Файл журнала падений.
fn log_path(data: &Path) -> PathBuf {
    data.join("crashes.log")
}

/// Строка в журнал падений. Не записалась: работать это не мешает.
fn note(data: Option<&Path>, line: &str) {
    let Some(data) = data else { return };
    let path = log_path(data);
    let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT);
    let file = std::fs::create_dir_all(data).and_then(|()| {
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(!fresh)
            .truncate(fresh)
            .open(path)
    });
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Ok(mut f) = file {
        let _ = writeln!(f, "{at} {line}");
    }
}

/// Записывать место паники в журнал падений. Сам текст паники туда не идёт.
pub(crate) fn note_panics(data: Option<PathBuf>) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map_or_else(
            || "место неизвестно".to_owned(),
            |l| format!("{}:{}", l.file(), l.line()),
        );
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("без имени");
        note(data.as_deref(), &format!("паника {place}, поток {name}"));
        usual(info);
    }));
}

/// Держать Альфреда поднятым: запускать себя с `args`, пока он падает, но не больше трёх раз
/// подряд. `env` добавляется к окружению, уже заданное не меняет.
pub(crate) fn run(args: &[String], env: &[(String, String)], data: Option<&Path>) -> ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("сторож не нашёл свой exe");
        return ExitCode::FAILURE;
    };
    let code = watch(
        |raised| {
            let mut cmd = Command::new(&exe);
            cmd.args(args).env_remove(RAISED);
            for (k, v) in env {
                if std::env::var_os(k).is_none() {
                    cmd.env(k, v);
                }
            }
            if raised > 0 {
                cmd.env(RAISED, raised.to_string());
            }
            // Дочерний наследует консоль и ввод: «выход» по-прежнему слышит он сам. В одно задание
            // (job) со сторожем его не берём: туда попали бы и открытые им программы хозяина.
            let started = Instant::now();
            match cmd.status() {
                Ok(status) => (end_of(status), started.elapsed()),
                Err(e) => {
                    eprintln!("Альфред не запустился: {}", e.kind());
                    (End::Quit(1), Duration::ZERO)
                }
            }
        },
        std::thread::sleep,
        |line| {
            eprintln!("сторож: {line}");
            note(data, line);
        },
    );
    ExitCode::from(code)
}

/// Правило подъёмов без процессов и часов.
fn watch(
    mut start: impl FnMut(u32) -> (End, Duration),
    pause: impl Fn(Duration),
    say: impl Fn(&str),
) -> u8 {
    let mut raised = 0;
    loop {
        let (end, lived) = start(raised);
        let code = match end {
            End::Quit(code) => return code,
            End::Crashed(code) => code,
        };
        if lived >= STEADY {
            raised = 0;
        }
        let secs = lived.as_secs();
        if raised == MAX_RAISES {
            say(&format!(
                "упал (код {code:#x}) через {secs} с, уже после {MAX_RAISES} подъёмов подряд; больше не поднимаю"
            ));
            return 1;
        }
        raised += 1;
        say(&format!(
            "упал (код {code:#x}) через {secs} с, подъём {raised} из {MAX_RAISES}"
        ));
        pause(PAUSE * raised);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn a_crash_is_raised_three_times_in_a_row_and_a_quit_never() {
        const ABORT: i32 = 0xC000_0409_u32.cast_signed();
        let run = |lives: &[(End, u64)]| {
            let (at, raises) = (Cell::new(0), RefCell::new(Vec::new()));
            let code = watch(
                |raised| {
                    raises.borrow_mut().push(raised);
                    let (end, secs) = lives[at.get()];
                    at.set(at.get() + 1);
                    (end, Duration::from_secs(secs))
                },
                |_| {},
                |_| {},
            );
            (code, raises.into_inner())
        };
        let down = (end_of_code(ABORT), 5);
        assert_eq!(down.0, End::Crashed(ABORT));
        assert_eq!(run(&[down; 9]), (1, vec![0, 1, 2, 3]));
        // Долго проработал: счёт заново.
        let long = (down.0, 3600);
        let quit = (End::Quit(0), 1);
        assert_eq!(
            run(&[down, down, down, long, down, quit]),
            (0, vec![0, 1, 2, 3, 1, 2])
        );
        // Диспетчер задач, Ctrl+C и второй экземпляр это не падения.
        for code in [0, 1, 3, 0xC000_013A_u32.cast_signed()] {
            assert!(matches!(end_of_code(code), End::Quit(_)), "{code:#x}");
        }
    }
}
