//! `alfred --office-check ФАЙЛ`: дела из файла в своём скрытом Excel, Word или `PowerPoint`, по строке на запись.

use std::process::ExitCode;

use crate::setup::out::print_line;

pub(crate) fn run(file: &str) -> ExitCode {
    let suite = std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|json| alfred_office::bench::load(&json));
    let suite = match suite {
        Ok(suite) => suite,
        Err(why) => {
            let _ = print_line(&format!("файл проверки не читается: {why}"));
            return ExitCode::FAILURE;
        }
    };
    let mut wrong = false;
    let done = alfred_windows::office_bench(&suite, &mut |line| {
        wrong |= line.starts_with("НЕВЕРНО") || line.starts_with("срок");
        let _ = print_line(line);
    });
    match done {
        Ok(()) if !wrong => ExitCode::SUCCESS,
        Ok(()) => ExitCode::FAILURE,
        Err(why) => {
            let _ = print_line(why);
            ExitCode::FAILURE
        }
    }
}
