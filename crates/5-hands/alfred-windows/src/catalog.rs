//! Каталог программ: имя исполняемого файла ↔ [`AppId`] ↔ команда запуска.
//!
//! Чистые функции без выделений памяти: сравнение через `eq_ignore_ascii_case`.
//!
//! Калькулятор Win11 запускается как `calc.exe`, но окно живёт в процессе
//! `CalculatorApp.exe` (UWP); оба имени сопоставлены одной программе. Само окно UWP
//! принадлежит `ApplicationFrameHost.exe` — это ограничение системы, см. доку крейта.

/// Одна запись каталога.
struct Entry {
    /// Каноническое имя (`AppId`).
    app: &'static str,
    /// Что передать `ShellExecute`.
    launch: &'static str,
    /// Имена процессов, чьи окна считаются окнами этой программы.
    exes: &'static [&'static str],
}

const ENTRIES: &[Entry] = &[
    Entry {
        app: "notepad",
        launch: "notepad.exe",
        exes: &["notepad.exe"],
    },
    Entry {
        app: "calculator",
        launch: "calc.exe",
        exes: &["calc.exe", "CalculatorApp.exe"],
    },
    Entry {
        app: "telegram",
        launch: "Telegram.exe",
        exes: &["Telegram.exe"],
    },
    Entry {
        app: "chrome",
        launch: "chrome.exe",
        exes: &["chrome.exe"],
    },
    Entry {
        app: "explorer",
        launch: "explorer.exe",
        exes: &["explorer.exe"],
    },
];

/// Имя файла без каталога: режет по последнему `\` или `/`.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Каноническое имя программы по пути или имени exe (без учёта регистра и каталога).
pub fn app_for_exe(path: &str) -> Option<&'static str> {
    let name = file_name(path);
    ENTRIES
        .iter()
        .find(|e| e.exes.iter().any(|x| x.eq_ignore_ascii_case(name)))
        .map(|e| e.app)
}

/// Канонические имена встроенных программ: их нельзя занимать программам из индекса.
pub fn builtin_ids() -> impl Iterator<Item = &'static str> {
    ENTRIES.iter().map(|e| e.app)
}

/// Имена процессов встроенной программы. Пусто — такой программы нет.
pub fn exes_of(app: &str) -> &'static [&'static str] {
    ENTRIES
        .iter()
        .find(|e| e.app == app)
        .map_or(&[], |e| e.exes)
}

/// Команда запуска программы по каноническому имени.
pub fn launch_command(app: &str) -> Option<&'static str> {
    ENTRIES.iter().find(|e| e.app == app).map(|e| e.launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_maps_to_app_ignoring_case_and_path() {
        assert_eq!(app_for_exe("notepad.exe"), Some("notepad"));
        assert_eq!(
            app_for_exe(r"C:\Windows\System32\NOTEPAD.EXE"),
            Some("notepad")
        );
        assert_eq!(app_for_exe("C:/x/Telegram.exe"), Some("telegram"));
        assert_eq!(app_for_exe("Chrome.exe"), Some("chrome"));
        assert_eq!(app_for_exe("explorer.exe"), Some("explorer"));
    }

    #[test]
    fn calculator_has_both_process_names() {
        assert_eq!(app_for_exe("calc.exe"), Some("calculator"));
        assert_eq!(app_for_exe("CalculatorApp.exe"), Some("calculator"));
    }

    #[test]
    fn unknown_exe_is_none() {
        assert_eq!(app_for_exe("evil.exe"), None);
        assert_eq!(app_for_exe(""), None);
        assert_eq!(app_for_exe(r"C:\dir\"), None);
    }

    #[test]
    fn launch_commands() {
        assert_eq!(launch_command("calculator"), Some("calc.exe"));
        assert_eq!(launch_command("notepad"), Some("notepad.exe"));
        assert_eq!(launch_command("nope"), None);
    }

    #[test]
    fn every_intent_app_has_exe_mapping() {
        let intent = alfred_intent::AppCatalog::builtin();
        let mut count = 0;
        for id in intent.ids() {
            count += 1;
            let cmd = launch_command(id.as_str());
            assert!(cmd.is_some(), "нет команды запуска для {id:?}");
            assert_eq!(app_for_exe(cmd.unwrap_or_default()), Some(id.as_str()));
        }
        assert_eq!(count, ENTRIES.len(), "каталоги разошлись по числу программ");
    }

    #[test]
    fn every_entry_round_trips() {
        for e in ENTRIES {
            assert_eq!(app_for_exe(e.launch).or(Some(e.app)), Some(e.app));
            assert_eq!(launch_command(e.app), Some(e.launch));
        }
    }
}
