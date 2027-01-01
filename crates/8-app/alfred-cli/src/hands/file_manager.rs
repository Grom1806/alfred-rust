//! Файловый менеджер хозяина (`RustyFiles`) вместо Проводника. Только чтение: ищем exe в
//! обычных местах установки, реестр не трогаем.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Переменная с путём к менеджеру: сильнее любого поиска.
const ENV_VAR: &str = "ALFRED_FILE_MANAGER";
/// Имя exe менеджера.
const EXE: &str = "rustyfiles.exe";

/// Найденный менеджер и откуда он взят (для одной строки в журнале запуска).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) exe: PathBuf,
    pub(crate) source: &'static str,
}

/// Версия из имени каталога `app-1.2.3` для сравнения «новее».
fn version_key(dir_name: &str) -> Vec<u64> {
    dir_name
        .strip_prefix("app-")
        .unwrap_or_default()
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// Самый новый `app-*\rustyfiles.exe` внутри `root`.
fn newest_app_dir(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            let exe = e.path().join(EXE);
            (name.starts_with("app-") && exe.is_file()).then(|| (version_key(&name), exe))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, exe)| exe)
}

/// Exe в одной папке установки: `current\`, прямо в корне, затем новейший `app-*`.
fn in_install_dir(root: &Path) -> Option<PathBuf> {
    [root.join("current").join(EXE), root.join(EXE)]
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| newest_app_dir(root))
}

/// Поиск менеджера. `env` отдаёт переменные окружения (в тестах подставной).
pub(crate) fn discover(env: impl Fn(&str) -> Option<OsString>) -> Option<Found> {
    if let Some(p) = env(ENV_VAR).map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(Found {
            exe: p,
            source: ENV_VAR,
        });
    }
    let places: [(&'static str, Option<PathBuf>); 3] = [
        (
            "LOCALAPPDATA",
            env("LOCALAPPDATA").map(|b| PathBuf::from(b).join("rustyfiles")),
        ),
        (
            "LOCALAPPDATA\\Programs",
            env("LOCALAPPDATA").map(|b| PathBuf::from(b).join("Programs").join("rustyfiles")),
        ),
        (
            "ProgramFiles",
            env("ProgramFiles").map(|b| PathBuf::from(b).join("rustyfiles")),
        ),
    ];
    places
        .into_iter()
        .find_map(|(source, root)| in_install_dir(&root?).map(|exe| Found { exe, source }))
}

/// Менеджер для этого компьютера. Печатает одну строку о выборе.
pub(crate) fn detect() -> Option<PathBuf> {
    let found = discover(|k| std::env::var_os(k));
    match &found {
        Some(f) => eprintln!("проводник: rustyfiles ({})", f.source),
        None => eprintln!("проводник: стандартный"),
    }
    found.map(|f| f.exe)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-fm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }

    fn env_of(pairs: Vec<(&'static str, PathBuf)>) -> impl Fn(&str) -> Option<OsString> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.clone().into_os_string())
        }
    }

    #[test]
    fn env_var_wins() {
        let d = tmp("env");
        let exe = d.join("custom.exe");
        touch(&exe);
        touch(&d.join("rustyfiles").join(EXE));
        let f = discover(env_of(vec![
            (ENV_VAR, exe.clone()),
            ("LOCALAPPDATA", d.clone()),
        ]));
        assert_eq!(
            f,
            Some(Found {
                exe,
                source: ENV_VAR
            })
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_env_file_falls_through() {
        let d = tmp("envmiss");
        assert_eq!(discover(env_of(vec![(ENV_VAR, d.join("нет.exe"))])), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn current_beats_root_and_app_dirs() {
        let d = tmp("cur");
        touch(&d.join("rustyfiles").join("current").join(EXE));
        touch(&d.join("rustyfiles").join(EXE));
        touch(&d.join("rustyfiles").join("app-9.0.0").join(EXE));
        let f = discover(env_of(vec![("LOCALAPPDATA", d.clone())])).unwrap();
        assert_eq!(f.exe, d.join("rustyfiles").join("current").join(EXE));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn newest_app_dir_is_numeric() {
        let d = tmp("app");
        for v in ["app-1.9.0", "app-1.10.0", "app-1.2.0"] {
            touch(&d.join("rustyfiles").join(v).join(EXE));
        }
        let f = discover(env_of(vec![("LOCALAPPDATA", d.clone())])).unwrap();
        assert_eq!(f.exe, d.join("rustyfiles").join("app-1.10.0").join(EXE));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn programs_and_program_files() {
        let d = tmp("pf");
        touch(&d.join("Programs").join("rustyfiles").join(EXE));
        let f = discover(env_of(vec![("LOCALAPPDATA", d.clone())])).unwrap();
        assert_eq!(f.source, "LOCALAPPDATA\\Programs");
        let pf = tmp("pf2");
        touch(&pf.join("rustyfiles").join(EXE));
        let f = discover(env_of(vec![("ProgramFiles", pf.clone())])).unwrap();
        assert_eq!(f.source, "ProgramFiles");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&pf);
    }

    #[test]
    fn nothing_found() {
        assert_eq!(discover(|_| None), None);
    }
}
