//! `alfred --health [--json] [--watch]`: осмотр здоровья ПК только чтением и сторож по событиям.
//! Печатаем только находки и их доказательства; ничего на ПК не меняется.
//! Вне Windows все области попадают в «не смог осмотреть»: пробы там не запускаются.

use std::process::ExitCode;

use alfred_health::{PowerShell, Severity, watch};

use crate::setup::out::print_line;

/// Осмотр; с `watch_after` после него остаётся сторожем. Код выхода 1, если нашли подтверждённую беду.
pub(crate) fn run(json: bool, watch_after: bool) -> ExitCode {
    let report = alfred_health::scan(&PowerShell);
    let shown = if json {
        match alfred_health::json(&report) {
            Ok(s) => print_line(&s),
            Err(_) => return ExitCode::FAILURE,
        }
    } else {
        print_line(alfred_health::text(&report).trim_end())
    };
    if watch_after {
        let _ = print_line("Сторож включён: слушаю журнал событий (остановка: Ctrl+C).");
        return guard();
    }
    if shown != ExitCode::SUCCESS || report.worst() == Some(Severity::Crit) {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Сторож: одна строка на сигнал, повторы подавлены.
fn guard() -> ExitCode {
    let mut feed = match watch::PsFeed::start() {
        Ok(f) => f,
        Err(e) => return print_line(&format!("health: сторож не запустился: {e}")),
    };
    watch::run(&mut feed, &mut watch::Dedup::default(), |a| {
        let _ = print_line(&format!(
            "[{}] {} — {}",
            a.severity.label(),
            a.title,
            a.plain
        ));
    });
    print_line("health: поток журнала закрылся")
}
