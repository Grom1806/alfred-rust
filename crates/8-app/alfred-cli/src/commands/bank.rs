//! `alfred --bank [СЛОВА…]`: что лежит в банке знаний и что в нём находится по словам. Слов хозяина
//! в банке нет: печатаются счётчики, имена программ и ключи знаний.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use alfred_knowledge::{Bank, Found, Shelf};
use alfred_lessons::obstacle::Cures;
use alfred_lessons::{Book, Lexicon, Trails};
use alfred_turn::MASTERY_FILE;

/// Опыт команд прежних сборок.
const TRAILS_FILE: &str = "trails.jsonl";
/// Выученные слова прежних сборок.
const LEXICON_FILE: &str = "lexicon.jsonl";
/// Лечения препятствий прежних сборок.
const CURES_FILE: &str = "cures.jsonl";
/// Больше находок не печатаем.
const LIMIT: usize = 10;

/// Полка словами.
const fn title(shelf: Shelf) -> &'static str {
    match shelf {
        Shelf::Skills => "освоенные умения",
        Shelf::Trails => "опыт команд",
        Shelf::Words => "выученные слова",
        Shelf::Cures => "лечения препятствий",
        Shelf::Wishes => "цели из просьб",
        Shelf::Leaves => "листки программ",
    }
}

/// Перенести в банк файлы прежних сборок; возвращает строки о тех, что не прочитались.
fn import(dir: &Path) -> Vec<String> {
    [
        (MASTERY_FILE, Book::open(&dir.join(MASTERY_FILE)).err()),
        (TRAILS_FILE, Trails::open(&dir.join(TRAILS_FILE)).err()),
        (LEXICON_FILE, Lexicon::open(&dir.join(LEXICON_FILE)).err()),
        (CURES_FILE, Cures::open(&dir.join(CURES_FILE)).err()),
    ]
    .into_iter()
    .filter_map(|(file, e)| Some(format!("bank: {file} не перенесён: {}", e?)))
    .collect()
}

/// Сколько чего лежит в банке и за сколько он открылся.
fn summary(bank: &Bank, opened: Duration) -> String {
    let mut out = String::new();
    for shelf in Shelf::ALL {
        let _ = writeln!(out, "{:<20} {:>6}", title(shelf), bank.count(shelf));
    }
    let _ = writeln!(out, "{:<20} {:>6}", "слов для поиска", bank.words());
    let _ = write!(out, "банк открыт за {} мкс", opened.as_micros());
    out
}

/// Таблица находок и время поиска.
fn table(found: &[Found], took: Duration) -> String {
    let mut out = String::new();
    if found.is_empty() {
        out.push_str("bank: ничего не найдено\n");
    } else {
        let _ = writeln!(
            out,
            "{:<20} {:<20} {:>7} ключ",
            "полка", "программа", "оценка"
        );
    }
    for f in found {
        let app = if f.app.is_empty() { "-" } else { &*f.app };
        let _ = writeln!(
            out,
            "{:<20} {app:<20} {:>7.2} {}",
            title(f.shelf),
            f.score,
            f.key
        );
    }
    let _ = write!(out, "поиск занял {} мкс", took.as_micros());
    out
}

/// Весь ответ по банку папки `dir`; пустые `words` просят счётчики.
fn report(dir: &Path, words: &str) -> io::Result<String> {
    let mut lines = import(dir);
    // Прежние хранилища уже закрыты, поэтому здесь банк открывается с диска заново.
    let start = Instant::now();
    let bank = Bank::at(dir)?;
    let opened = start.elapsed();
    lines.push(if words.trim().is_empty() {
        summary(&bank, opened)
    } else {
        let start = Instant::now();
        let found = bank.find(words, None, None, LIMIT);
        table(&found, start.elapsed())
    });
    Ok(lines.join("\n"))
}

/// Папка карт, та же, что у `--maps`.
#[cfg(windows)]
fn bank_dir() -> Option<PathBuf> {
    crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA"))
}

/// Вне Windows карт нет, но банк открывается: папка `maps` в папке данных.
#[cfg(not(windows))]
fn bank_dir() -> Option<PathBuf> {
    crate::setup::data::process_data_dir().map(|d| d.join("maps"))
}

/// Напечатать счётчики банка или находки по словам.
pub(crate) fn run(words: &str) -> ExitCode {
    let Some(dir) = bank_dir() else {
        let _ = crate::setup::out::print_line("bank: нет папки данных, банка нет");
        return ExitCode::from(2);
    };
    match report(&dir, words) {
        Ok(text) => crate::setup::out::print_line(&text),
        Err(e) => {
            let _ = crate::setup::out::print_line(&format!("bank: банк не читается: {e}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_are_imported_counted_and_found() {
        let dir = std::env::temp_dir().join(format!("alfred-cli-bank-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(report(&dir, "вставка").unwrap().contains("не найдено"));
        std::fs::write(
            dir.join(TRAILS_FILE),
            r#"{"app":"winword","version":"16","step":"вставка таблица","ok":3,"fail":0}"#,
        )
        .unwrap();
        let all = report(&dir, "").unwrap();
        let hit = report(&dir, "таблица").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            all.contains(&format!("{:<20} {:>6}", "опыт команд", 1)),
            "{all}"
        );
        for want in ["опыт команд", "winword", "мкс"] {
            assert!(hit.contains(want), "{hit}");
        }
    }
}
