//! Чьи окна помощник не трогает и какие программы не останавливает силой.

/// Система и защита: им даже просьба закрыться не уходит. Список старого Альфреда целиком.
const PROTECTED: &[&str] = &[
    "system",
    "registry",
    "secure system",
    "memcompression",
    "idle",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "dwm",
    "fontdrvhost",
    "explorer",
    "sihost",
    "ctfmon",
    "conhost",
    "msmpeng",
    "nissrv",
    "mpdefendercoreservice",
    "mssense",
    "sensecncproxy",
    "senseir",
    "securityhealthservice",
    "securityhealthsystray",
    "securityhealthhost",
    "sgrmbroker",
    "wudfhost",
    "spoolsv",
    "audiodg",
    "lsm",
    "userinit",
    "consent",
    "trustedinstaller",
    "tiworker",
    "smartscreen",
    "taskhostw",
    "runtimebroker",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "searchhost",
    "applicationframehost",
    "dllhost",
    "wmiprvse",
    "textinputhost",
];

const PROTECTED_HEADS: &[&str] = &[
    "securityhealth",
    "sechealth",
    "msmpeng",
    "mpdefender",
    "mpcmdrun",
    "mssense",
    "sense",
    "nissrv",
    "sgrm",
    "windefend",
    "wdfilter",
    "csrss",
    "lsass",
];

/// Консоли и установщики: внутри может идти работа, прерванная на середине она ломает систему.
const WORKING: &[&str] = &[
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "windowsterminal",
    "openconsole",
    "wt",
    "bash",
    "wsl",
    "msiexec",
    "winget",
    "dism",
    "dismhost",
    "sfc",
    "chkdsk",
    "diskpart",
    "wusa",
    "regedit",
];

const WORKING_PARTS: &[&str] = &["setup", "install", "unins", "update", "upgrade", "patch"];

/// «C:\Windows\System32\Taskmgr.exe» → «taskmgr».
fn base(exe: &str) -> String {
    let name = file_name(exe).trim().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// Имя файла без папки.
#[must_use]
pub fn file_name(exe: &str) -> &str {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe)
}

/// Система или защита. Программа без имени тоже: что это, неизвестно.
#[must_use]
pub fn protected(exe: &str) -> bool {
    let base = base(exe);
    base.is_empty()
        || PROTECTED.contains(&base.as_str())
        || PROTECTED_HEADS.iter().any(|head| base.starts_with(head))
}

/// Такую программу можно только попросить закрыться.
#[must_use]
pub fn only_ask(exe: &str) -> bool {
    let base = base(exe);
    WORKING.contains(&base.as_str()) || WORKING_PARTS.iter().any(|part| base.contains(part))
}

/// Это сам Альфред: файл программы лежит в папке `app`, куда его ставит `--install`. Обновление
/// переименовывает работающую сборку, поэтому годятся и прошлые имена.
#[must_use]
pub fn is_alfred(exe: &str, app: &str) -> bool {
    let (exe, app) = (exe.to_lowercase(), app.to_lowercase());
    let Some(name) = exe
        .strip_prefix(app.trim_end_matches('\\'))
        .and_then(|rest| rest.strip_prefix('\\'))
    else {
        return false;
    };
    let old = |rest: &str| rest.strip_suffix(".exe").is_some_and(all_digits);
    name == "alfred.exe"
        || name == "alfred.prev.exe"
        || name.strip_prefix("alfred.old-").is_some_and(old)
}

pub(crate) fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_and_guard_are_never_touched() {
        for exe in [
            r"C:\Windows\System32\csrss.exe",
            r"C:\Windows\explorer.exe",
            r"C:\Program Files\Windows Defender\MsMpEng.exe",
            "SecurityHealthHost.exe",
            "SecHealthUI.exe",
            "",
        ] {
            assert!(protected(exe), "{exe}");
        }
        assert!(!protected(r"C:\Windows\System32\Taskmgr.exe"));
    }

    #[test]
    fn working_consoles_and_installers_are_only_asked() {
        for exe in [
            "cmd.exe",
            "pwsh.exe",
            "msiexec.exe",
            "ChromeSetup.exe",
            "unins000.exe",
        ] {
            assert!(only_ask(exe), "{exe}");
        }
        assert!(!only_ask("Taskmgr.exe"));
    }

    #[test]
    fn only_the_installed_alfred_may_ask() {
        let app = r"C:\Users\Me\AppData\Local\alfred\app";
        for name in [
            "alfred.exe",
            "Alfred.EXE",
            "alfred.prev.exe",
            "alfred.old-3.exe",
        ] {
            assert!(is_alfred(&format!(r"{app}\{name}"), app), "{name}");
        }
        for exe in [
            r"C:\Users\Me\AppData\Local\alfred\app\other.exe",
            r"C:\Users\Me\AppData\Local\alfred\app\x\alfred.exe",
            r"C:\Users\Me\AppData\Local\alfred\application\alfred.exe",
            r"C:\Users\Me\Downloads\alfred.exe",
            r"C:\Users\Me\AppData\Local\alfred\app\alfred.old-.exe",
        ] {
            assert!(!is_alfred(exe, app), "{exe}");
        }
    }
}
