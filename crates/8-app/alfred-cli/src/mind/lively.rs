//! Сочинитель живых ответов ([`alfred_run::Lively`]): пока Альфред молчит, отдельный короткий
//! разговор с Claude придумывает, как ещё сказать надоевшие фразы кода.
//!
//! Уходят только сами фразы из кода с пустыми местами («Открыл {name}.»): ни имён, ни чисел, ни слов
//! хозяина в них нет. `ALFRED_LIVELY=0` выключает и сочинителя, и сами варианты.

#[cfg(windows)]
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

use alfred_claude::CliSession;
#[cfg(windows)]
use alfred_run::Lively;
use alfred_run::{Ask, LIVELY_SYSTEM};

use super::web_answer::{claude, reply};
use crate::setup::out::print_line;

/// Столько Альфред должен молчать.
#[cfg(windows)]
const QUIET: Duration = Duration::from_mins(2);
#[cfg(windows)]
const LOOK: Duration = Duration::from_mins(1);
/// Разговоры не чаще, кроме первого за день: подписка у хозяина одна.
#[cfg(windows)]
const APART: Duration = Duration::from_hours(3);
const WAIT: Duration = Duration::from_mins(4);

/// Запас вариантов в папке данных. `None`: выключен.
#[cfg(windows)]
pub(crate) fn open(data: Option<&Path>) -> Option<Lively> {
    let off = std::env::var_os("ALFRED_LIVELY").is_some_and(|v| v == "0");
    data.filter(|_| !off)
        .map(|d| Lively::kept_in(d.join("lively.txt")))
}

/// Пополнять запас в фоне. `busy`: хозяин играет, смотрит или звонит, тогда не до того.
#[cfg(windows)]
pub(crate) fn feed(lively: Lively, busy: impl Fn() -> bool + Send + 'static) {
    let today = || {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |t| t.as_secs() / 86_400)
    };
    std::thread::spawn(move || {
        let mut last: Option<(Instant, u64)> = None;
        loop {
            std::thread::sleep(LOOK);
            let early = |(at, day): (Instant, u64)| at.elapsed() < APART && day == today();
            if last.is_some_and(early) || busy() {
                continue;
            }
            let Some(ask) = lively.ask(QUIET) else {
                continue;
            };
            last = Some((Instant::now(), today()));
            match compose(&ask.text) {
                Some((said, spent)) => {
                    let (took, came) = lively.learn(&ask, &said);
                    eprintln!("(живые ответы: взято {took} из {came}{spent})");
                }
                None => eprintln!("(живые ответы: Claude не ответил, фразы прежние)"),
            }
        }
    });
}

/// `--lively N`: сочинить варианты для N частых фраз и показать приговор каждому. Без окна и звука,
/// запас хозяина не читается и не пишется.
pub(crate) fn show(count: usize) -> ExitCode {
    let ask = Ask::sample(count);
    let begun = Instant::now();
    let Some((said, spent)) = compose(&ask.text) else {
        let _ = print_line("lively: Claude не ответил (вход выполнен?)");
        return ExitCode::FAILURE;
    };
    let took = begun.elapsed().as_secs();
    let came = ask.judge(&said);
    let (mut phrase, mut good) = ("", 0);
    for one in &came {
        if one.phrase != phrase {
            phrase = one.phrase;
            let _ = print_line(&format!("\n{phrase}"));
        }
        good += usize::from(one.fault.is_none());
        let _ = print_line(&match one.fault {
            None => format!("  + {}", one.variant),
            Some(why) => format!("  - {} ({why})", one.variant),
        });
    }
    let all = came.len();
    print_line(&format!("\nВзято {good} из {all} за {took} с{spent}"))
}

/// Ответ сочинителя и строка о токенах.
fn compose(text: &str) -> Option<(String, String)> {
    let mut session = CliSession::spawn(&claude(LIVELY_SYSTEM, false)).ok()?;
    session.send(text).ok()?;
    let (said, spent) = reply(&mut session, WAIT, &|| false)?;
    Some((said, crate::setup::tokens::asked(&spent)))
}
