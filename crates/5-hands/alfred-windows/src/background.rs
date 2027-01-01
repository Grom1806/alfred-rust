//! Закрытие программы без видимых окон (трей): чистые правила, что можно трогать.
//!
//! Настоящие вызовы Win32 живут в `sys`; здесь только решение «этот exe можно закрыть» и
//! «какие exe принадлежат программе». Проверяется на любой ОС.

use alfred_domain::AppId;

use crate::app_index::AppEntry;

/// Процессы, которые нельзя завершать ни при каких условиях: система, оболочка, браузеры
/// (в них живёт профиль самого Альфреда и вкладки хозяина), общие хосты, где одно имя
/// скрывает много разных программ.
const NEVER_END: &[&str] = &[
    "system",
    "registry",
    // Общие хосты: под одним именем живут чужие программы.
    "python.exe",
    "pythonw.exe",
    "node.exe",
    "claude.exe",
    "wsl.exe",
    "windowsterminal.exe",
    "electron.exe",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "searchindexer.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "securityhealthservice.exe",
    "msmpeng.exe",
    "explorer.exe",
    "applicationframehost.exe",
    "cmd.exe",
    "conhost.exe",
    "powershell.exe",
    "pwsh.exe",
    "rundll32.exe",
    "mmc.exe",
    "msiexec.exe",
    "wscript.exe",
    "cscript.exe",
    "java.exe",
    "javaw.exe",
    "update.exe",
];

/// Можно ли завершать процесс с таким exe, если он ушёл не по просьбе. Альфред (`alfred*.exe`)
/// браузеры и всё из [`NEVER_END`] — нет.
#[must_use]
pub(crate) fn can_end(exe: &str) -> bool {
    let exe = exe.trim();
    if exe.is_empty() || !exe.to_ascii_lowercase().ends_with(".exe") {
        return false;
    }
    let lower = exe.to_ascii_lowercase();
    !lower.starts_with("alfred")
        && !NEVER_END.contains(&lower.as_str())
        && !alfred_domain::is_browser(&lower)
}

/// Ярлык некоторых программ ведёт на обновлятор (`LauncherPatcher.exe`), а работает соседний
/// `Launcher.exe`. Для процесса `exe` из такой пары — имя обновлятора; вызывающий обязан
/// убедиться, что он лежит в одной папке с процессом: само имя `launcher.exe` ничьё.
#[must_use]
pub(crate) fn patcher_of<'a>(exe: &str, exes: &'a [String]) -> Option<&'a str> {
    let base = exe.strip_suffix(".exe").filter(|_| can_end(exe))?;
    exes.iter()
        .find(|e| e.strip_suffix("patcher.exe") == Some(base))
        .map(String::as_str)
}

/// Имена exe, процессы которых принадлежат программе и которые можно закрыть. Для программы
/// из индекса — только надёжный exe ярлыка; для встроенной — имена каталога. Пусто — закрывать
/// вслепую нельзя (Магазин, ярлык без exe, общий процесс, инструмент самой Windows).
#[must_use]
pub(crate) fn exes_of(app: &AppId, entry: Option<&AppEntry>) -> Vec<String> {
    let names: Vec<String> = match entry {
        Some(e) if e.is_tool() => Vec::new(),
        Some(e) => e.exe_hint.iter().map(ToString::to_string).collect(),
        None => crate::catalog::exes_of(app.as_str())
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    };
    names
        .into_iter()
        .map(|n| n.to_ascii_lowercase())
        .filter(|n| can_end(n))
        .collect()
}

/// Лежит ли образ процесса в той же папке, что цель ярлыка: одно имя файла программу не
/// определяет (у многих есть свой `launcher.exe`).
#[must_use]
pub(crate) fn same_folder(image: &str, target: &str) -> bool {
    let folder = |p: &str| {
        p.replace('/', "\\")
            .to_lowercase()
            .rsplit_once('\\')
            .map(|(dir, _)| dir.to_owned())
    };
    folder(image).is_some_and(|dir| Some(dir) == folder(target))
}

/// Папка, где лежит много разных программ: соседство в ней ничего не говорит.
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn shared_folder(target: &str) -> bool {
    let path = target.replace('/', "\\").to_lowercase();
    let dir = path.rsplit_once('\\').map_or("", |(dir, _)| dir);
    // `C:\Windows\…` и папка прямо в корне диска или на рабочем столе.
    let mut parts = dir.split('\\').skip(1);
    matches!(parts.next(), None | Some("windows"))
        || [
            "\\desktop",
            "\\downloads",
            "\\program files",
            "\\program files (x86)",
        ]
        .iter()
        .any(|end| dir.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_index::Launch;
    use std::path::PathBuf;

    fn entry(exe: Option<&str>) -> AppEntry {
        AppEntry {
            name: "Rockstar Games Launcher".into(),
            launch: Launch::Shortcut(PathBuf::from("x.lnk")),
            exe_hint: exe.map(Into::into),
            also: Vec::new(),
            side: false,
        }
    }

    #[test]
    fn shared_hosts_are_never_ended_and_a_namesake_elsewhere_is_not_ours() {
        for exe in [
            "pythonw.exe",
            "Node.exe",
            "claude.exe",
            "electron.exe",
            "wsl.exe",
        ] {
            assert!(!can_end(exe), "{exe}");
        }
        let target = r"C:\Games\Rockstar\Launcher.exe";
        assert!(same_folder(r"c:\games\rockstar\launcher.exe", target));
        assert!(!same_folder(r"C:\Other\Launcher.exe", target));
        assert!(!same_folder("launcher.exe", target));
    }

    #[test]
    fn system_shell_browsers_and_alfred_are_never_ended() {
        for exe in [
            "csrss.exe",
            "lsass.exe",
            "svchost.exe",
            "explorer.exe",
            "chrome.exe",
            "Chrome.EXE",
            "alfred-cli.exe",
            "alfred.exe",
            "system",
            "",
            "notes.txt",
        ] {
            assert!(!can_end(exe), "{exe}");
        }
        assert!(can_end("launcher.exe"));
    }

    #[test]
    fn a_patcher_shortcut_points_at_its_sibling_only() {
        let exes = vec!["launcherpatcher.exe".to_owned()];
        assert_eq!(
            patcher_of("launcher.exe", &exes),
            Some("launcherpatcher.exe")
        );
        assert_eq!(patcher_of("other.exe", &exes), None);
        assert_eq!(
            patcher_of("launcher.exe", &["launcher.exe".to_owned()]),
            None
        );
    }

    #[test]
    fn only_a_reliable_exe_of_the_app_is_a_target() {
        let id = AppId::new("rockstar-games-launcher").unwrap_or_else(|| unreachable!());
        assert_eq!(
            exes_of(&id, Some(&entry(Some("Launcher.exe")))),
            vec!["launcher.exe"]
        );
        assert_eq!(exes_of(&id, Some(&entry(None))), Vec::<String>::new());
        assert_eq!(
            exes_of(&id, Some(&entry(Some("explorer.exe")))),
            Vec::<String>::new()
        );
        let chrome = AppId::new("chrome").unwrap_or_else(|| unreachable!());
        assert_eq!(exes_of(&chrome, None), Vec::<String>::new());
        let calc = AppId::new("calculator").unwrap_or_else(|| unreachable!());
        assert_eq!(exes_of(&calc, None), vec!["calc.exe", "calculatorapp.exe"]);
    }
}
