//! `alfred --selftest [--real]`: каждая функция один раз и безопасно, таблица «функция | итог | мс».
//!
//! Без `--real`: поддельные стол и Chrome, настоящие файлы во временной папке и настоящие память и
//! дела во временной папке данных (память и дела хозяина не трогаются). С `--real` на Windows
//! добавляются настоящий Блокнот (открыть и закрыть) и Chrome Альфреда (открыть example.com,
//! прочитать, закрыть); настройки там только читаются. Звука и микрофона нет никогда.

mod checks;
#[cfg(all(windows, feature = "voice"))]
mod dots;
mod lab;
#[cfg(all(windows, feature = "voice"))]
mod own;
#[cfg(windows)]
mod real;

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::process::ExitCode;
use std::time::Instant;

/// Чем кончилась проверка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Работает.
    Ok,
    /// Не работает; причина без текстов хозяина.
    Fail(String),
    /// Здесь не проверяется (например, `--real` не на Windows).
    Skip(&'static str),
}

/// Строка таблицы.
#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) name: String,
    pub(crate) verdict: Verdict,
    pub(crate) ms: u128,
}

/// Таблица проверок.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) rows: Vec<Row>,
}

impl Report {
    /// Выполнить проверку, записать итог и время.
    pub(crate) fn check(&mut self, name: &str, f: impl FnOnce() -> Result<(), String>) {
        let start = Instant::now();
        let verdict = match f() {
            Ok(()) => Verdict::Ok,
            Err(why) => Verdict::Fail(why),
        };
        self.rows.push(Row {
            name: name.to_owned(),
            verdict,
            ms: start.elapsed().as_millis(),
        });
    }

    /// Записать пропуск.
    pub(crate) fn skip(&mut self, name: &str, why: &'static str) {
        self.rows.push(Row {
            name: name.to_owned(),
            verdict: Verdict::Skip(why),
            ms: 0,
        });
    }

    /// Сколько проверок пропущено: пропуск не провал и не успех, он считается отдельно.
    pub(crate) fn skipped(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| matches!(r.verdict, Verdict::Skip(_)))
            .count()
    }

    /// Всё ли в порядке: провалов нет (пропуски не мешают).
    pub(crate) fn passed(&self) -> bool {
        !self
            .rows
            .iter()
            .any(|r| matches!(r.verdict, Verdict::Fail(_)))
    }
}

/// Все проверки. Временная папка убирается в конце, даже если проверка упала.
pub(crate) fn run_checks(real: bool) -> Report {
    let mut report = Report::default();
    match lab::Lab::new() {
        Ok(mut lab) => checks::run(&mut lab, &mut report),
        Err(why) => report.check("подготовка", || Err(why)),
    }
    if real {
        #[cfg(windows)]
        real::run(&mut report);
        #[cfg(not(windows))]
        report.skip("real: Блокнот, Chrome, чтение настроек", "только Windows");
    }
    report
}

fn verdict_text(v: &Verdict) -> String {
    match v {
        Verdict::Ok => "ok".to_owned(),
        Verdict::Fail(why) => format!("ПРОВАЛ: {why}"),
        Verdict::Skip(why) => format!("пропуск: {why}"),
    }
}

/// Таблица текстом: колонки выровнены по самой длинной ячейке.
pub(crate) fn render(report: &Report) -> String {
    let cells: Vec<(String, String, String)> = report
        .rows
        .iter()
        .map(|r| (r.name.clone(), verdict_text(&r.verdict), r.ms.to_string()))
        .collect();
    let width = |pick: fn(&(String, String, String)) -> &String, min: usize| {
        cells
            .iter()
            .map(|c| pick(c).chars().count())
            .chain([min])
            .max()
            .unwrap_or(min)
    };
    let (w0, w1) = (width(|c| &c.0, 7), width(|c| &c.1, 4));
    let pad = |s: &str, w: usize| format!("{s}{}", " ".repeat(w.saturating_sub(s.chars().count())));
    let mut out = String::new();
    // Запись в строку не бывает неудачной.
    let _ = writeln!(out, "{} | {} | мс", pad("функция", w0), pad("итог", w1));
    let _ = writeln!(out, "{}-+-{}-+---", "-".repeat(w0), "-".repeat(w1));
    for (a, b, c) in &cells {
        let _ = writeln!(out, "{} | {} | {c}", pad(a, w0), pad(b, w1));
    }
    let failed = report
        .rows
        .iter()
        .filter(|r| matches!(r.verdict, Verdict::Fail(_)))
        .count();
    let _ = writeln!(
        out,
        "проверок: {}, пропусков: {}, провалов: {failed}",
        report.rows.len(),
        report.skipped()
    );
    out
}

/// Запуск из командной строки: печатает таблицу; код выхода не нулевой при любом провале.
pub(crate) fn run(real: bool) -> ExitCode {
    let report = run_checks(real);
    let text = render(&report);
    if write!(io::stdout().lock(), "{text}").is_err() {
        return ExitCode::FAILURE;
    }
    if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Единственный допустимый пропуск без `--real`: Корзина Windows не отдаёт путь хранения.
    const WINDOWS_SKIP: &str = "верни как было (удаление)";

    #[test]
    fn every_row_passes_or_is_a_known_skip_without_real() {
        let report = run_checks(false);
        let bad: Vec<_> = report
            .rows
            .iter()
            .filter(|r| match &r.verdict {
                Verdict::Ok => false,
                Verdict::Skip(_) => !(cfg!(windows) && r.name == WINDOWS_SKIP),
                Verdict::Fail(_) => true,
            })
            .collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert!(report.rows.len() >= 30, "{}", report.rows.len());
        assert!(report.passed());
        // Пропуск отдельно от успеха: на Windows он ровно один, в остальных системах нет вовсе.
        assert_eq!(report.skipped(), usize::from(cfg!(windows)));
    }

    #[test]
    fn skip_is_neither_pass_nor_fail() {
        let mut r = Report::default();
        r.check("первая", || Ok(()));
        r.skip("вторая", "вручную");
        assert!(r.passed(), "пропуск не должен ронять проверку");
        assert_eq!(r.skipped(), 1);
        assert_eq!(r.rows[1].verdict, Verdict::Skip("вручную"));
        let t = render(&r);
        assert!(t.contains("пропуск: вручную"));
        assert!(
            t.ends_with("проверок: 2, пропусков: 1, провалов: 0\n"),
            "{t}"
        );
    }

    #[test]
    fn table_has_header_and_failures_fail_the_report() {
        let mut r = Report::default();
        r.check("первая", || Ok(()));
        assert!(r.passed());
        r.check("вторая", || Err("сломалось".into()));
        r.skip("третья", "нет");
        assert!(!r.passed());
        let t = render(&r);
        assert!(t.starts_with("функция"));
        assert!(t.contains("ПРОВАЛ: сломалось") && t.contains("пропуск: нет"));
        assert!(t.contains("проверок: 3, пропусков: 1, провалов: 1"));
    }
}
