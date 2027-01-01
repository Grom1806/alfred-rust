//! Паспорт программы: составить из того, что читается без нажатий, и `alfred --passport` с замером.
//! Печатаются только счётчики и время: названия пунктов могут быть личными.

// Вне Windows паспорт составляется только в тестах.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use std::io;
use std::path::Path;

use alfred_app_maps::{MapStore, Passport, help_files};
use alfred_domain::AppId;

/// Составить и записать паспорт программы с файлом `exe`. Ничего не запускается и не нажимается.
///
/// # Errors
/// Личная программа или запись не удалась.
pub(crate) fn compose(
    store: &MapStore,
    app: &AppId,
    version: &str,
    exe: &Path,
) -> io::Result<Passport> {
    let file = store.file_commands(app);
    let map = store.load(app).ok().flatten();
    let mut passport = Passport::assemble(
        version,
        file.as_ref(),
        map.as_ref(),
        &facts(exe),
        help_files(exe),
    );
    store.save_passport(app, &mut passport)?;
    Ok(passport)
}

fn facts(exe: &Path) -> alfred_desktop::ProgramFacts {
    #[cfg(windows)]
    {
        alfred_windows::program_facts(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        alfred_desktop::ProgramFacts::default()
    }
}

/// Счётчики паспорта одной строкой на источник.
pub(crate) fn render(app: &str, p: &Passport, took: std::time::Duration) -> String {
    let keys = p.abilities.iter().filter(|a| a.keys.is_some()).count();
    let seen = p
        .abilities
        .iter()
        .filter(|a| a.checked != alfred_app_maps::Checked::Read)
        .count();
    format!(
        "passport: {app}, версия {}\n  команд, вкладок и полей: {} (с клавишей {keys}, видели в окне {seen})\n  \
         объектов автоматизации: {}, методов и констант: {}\n  команд запуска: {}, типов файлов: {}, \
         файлов справки: {}\n  время: {:.1} с",
        if p.version.is_empty() {
            "-"
        } else {
            &p.version
        },
        p.abilities.len(),
        p.automation.len(),
        p.members.len(),
        p.switches.len(),
        p.file_types.len(),
        p.help.len(),
        took.as_secs_f64(),
    )
}

/// `alfred --passport ПРОГРАММА` для открытой программы.
#[cfg(windows)]
pub(crate) fn run_windows(app: &str) -> std::process::ExitCode {
    use std::process::ExitCode;
    use std::time::{Duration, Instant};

    use alfred_desktop::Desktop;

    let print = |t: &str| {
        let _ = crate::setup::out::print_line(t);
    };
    let fail = |t: &str| {
        print(t);
        ExitCode::from(2)
    };
    let Some(id) = AppId::new(app) else {
        return fail("passport: имя программы: строчные латинские буквы, цифры, -");
    };
    if !alfred_app_maps::may_capture(id.as_str()) {
        return fail("passport: личные программы не читаются");
    }
    let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) else {
        return fail("passport: нет LOCALAPPDATA, хранить негде");
    };
    let desktop = alfred_windows::WindowsDesktop::new();
    let _apps = crate::setup::apps::start(&desktop);
    let Some(window) = desktop.find_app(&id).ok().and_then(|w| w.first().copied()) else {
        return fail("passport: у программы нет открытого окна: откройте её и повторите");
    };
    let Some(exe) = desktop.exe_path(window) else {
        return fail("passport: файл программы не прочитать");
    };
    if crate::lessons::learn::on_network(&exe) {
        return fail("passport: программы с сетевого диска не читаются");
    }
    let store = MapStore::new(dir);
    let version = desktop.version_hint(window);
    let version = if version.is_empty() { "-" } else { &*version };
    let start = Instant::now();
    let _ = store.meet(&id, version, &exe, || alfred_windows::object_names(&exe));
    // Карты ещё нет: один пассивный снимок окна, без раскрытия меню и без нажатий.
    let now = crate::lessons::learn::unix_now();
    if store.load(&id).ok().flatten().is_none()
        && let Ok(map) =
            alfred_app_maps::learn(&id, version, window, &desktop, Duration::from_secs(20), now)
    {
        let _ = store.save(&map);
    }
    match compose(&store, &id, version, &exe) {
        Ok(p) => {
            print(&render(app, &p, start.elapsed()));
            ExitCode::SUCCESS
        }
        Err(e) => fail(&format!("passport: не записать: {e}")),
    }
}

/// Не Windows: читать нечего.
#[cfg(not(windows))]
pub(crate) fn run_other(_app: &str) -> std::process::ExitCode {
    let _ = crate::setup::out::print_line("passport: только Windows");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use alfred_app_maps::{Ability, AbilityKind, Checked, Source};

    use super::*;

    #[test]
    fn report_has_numbers_but_no_labels() {
        let p = Passport {
            version: "2".into(),
            abilities: vec![Ability {
                path: "Секретный пункт".into(),
                keys: Some("ctrl+n".into()),
                kind: AbilityKind::Command,
                source: Source::Window,
                checked: Checked::Seen,
            }],
            ..Passport::default()
        };
        let text = render("editor", &p, std::time::Duration::from_millis(1500));
        assert!(
            text.contains("с клавишей 1") && text.contains("1.5 с"),
            "{text}"
        );
        assert!(!text.contains("Секретный"), "{text}");
    }
}
