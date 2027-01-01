//! Вывод строк: один путь для команд, дел, уроков и замеров.

use std::io::{self, Write};
use std::process::ExitCode;

/// Напечатать строку в stdout. Ошибка записи (закрытый канал) даёт код 1.
pub(crate) fn print_line(text: &str) -> ExitCode {
    match writeln!(io::stdout().lock(), "{text}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
