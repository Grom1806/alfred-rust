//! `alfred --status`: сколько раз и как долго работала каждая ступень лестницы способов.

use std::io::BufReader;
use std::path::PathBuf;
use std::process::ExitCode;

pub(crate) fn run(journal: Option<PathBuf>) -> ExitCode {
    let dir = journal.or_else(|| crate::setup::data::process_data_dir().map(|d| d.join("journal")));
    let Some(dir) = dir else {
        return crate::setup::out::print_line("status: нет папки данных");
    };
    // Журнала ещё нет — замеров нет.
    let text = match std::fs::File::open(dir.join("events.jsonl")) {
        Ok(file) => alfred_journal::rungs_report(BufReader::new(file)),
        Err(_) => alfred_journal::rungs_report(std::io::empty()),
    };
    crate::setup::out::print_line(&text)
}
