//! Здоровье ПК: осмотр Windows «только чтением, с доказательствами» и сторож по событиям журнала.
//!
//! Правила:
//! - каждая находка несёт хотя бы одно свидетельство (источник и что прочитано);
//! - событие журнала считается свидетельством, только если совпали поставщик, номер и уровень 1–3
//!   (белый список в `rules`); «беда» ставится при двух независимых подтверждениях;
//! - ничего не меняем: не трогаем защиту Windows, не выключаем Защитник, не добавляем исключений,
//!   не пишем в реестр; из починок есть лишь открытие страницы «Параметров» из закрытого списка;
//! - `unsafe` нет совсем: пробы — это фиксированные скрипты PowerShell без текста хозяина,
//!   а подписка на журнал — один фоновый PowerShell, который сам печатает строку на событие.
//!
//! Что требует администратора (SMART, перезапуск служб, `chkdsk`), описано шагом для хозяина (`Remedy::Guide`).

mod check;
mod crash;
mod error;
mod model;
mod probe;
mod process;
mod remedy;
mod render;
mod rules;
mod runner;
pub mod watch;

pub use crash::{Crash, CrashLog, EventLog};
pub use error::RunError;
pub use model::{Area, Evidence, Finding, Remedy, Report, SettingsPage, Severity, Skipped};
pub use remedy::{Applied, apply};
pub use render::{json, text};
pub use runner::{PowerShell, Runner};

/// Осматривает ПК: шесть проб параллельно, затем проверки. Область, которую прочитать не вышло,
/// попадает в `skipped`, остальные работают.
#[must_use]
pub fn scan(runner: &dyn Runner) -> Report {
    let (snapshot, skipped) = probe::collect(runner);
    check::run(&snapshot, skipped)
}

#[cfg(test)]
mod tests;
