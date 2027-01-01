//! `alfred --explore ПРОГРАММА`: изучить открытую программу сейчас и напечатать итог.
//!
//! Раскрываются меню и листаются вкладки (ничего не нажимается), карта сохраняется в
//! `%LOCALAPPDATA%\alfred\maps`. Названия пунктов не печатаются: это содержимое окна хозяина.

// Вне Windows изучение не запускается; ядро собирается для тестов.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use std::fmt::Write as _;

use alfred_app_maps::ExploreReport;
use alfred_desktop::Stop;

/// Итог изучения одной строкой с цифрами.
pub(crate) fn render(app: &str, r: &ExploreReport) -> String {
    let mut out = format!(
        "explore {app}: узлов в карте {}, добавлено раскрытием {}, разделов изучено {} (без изменений пропущено {}), {} мс",
        r.nodes,
        r.revealed,
        r.sections,
        r.skipped,
        r.elapsed.as_millis()
    );
    let why = match r.stop {
        None => "изучено всё",
        Some(Stop::Budget) => "вышло время, продолжу в следующий раз",
        Some(Stop::Aborted) => "остановлено, всё возвращено как было",
        Some(Stop::NodeCap) => "набран предел узлов",
        Some(Stop::Gone) => "программа закрылась во время обхода, этот раздел дальше пропускаю",
    };
    let _ = write!(out, "; {why}");
    out
}

/// Изучить программу `app` (Windows).
#[cfg(windows)]
pub(crate) fn run_windows(app: &str) -> std::process::ExitCode {
    use alfred_desktop::Desktop;
    use alfred_domain::AppId;
    use std::process::ExitCode;

    let print = |t: &str| {
        let _ = crate::setup::out::print_line(t);
    };
    let Some(id) = AppId::new(app) else {
        print("explore: имя программы: строчные латинские буквы, цифры, -");
        return ExitCode::from(2);
    };
    let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) else {
        print("explore: нет LOCALAPPDATA, карту хранить негде");
        return ExitCode::from(2);
    };
    let desktop = alfred_windows::WindowsDesktop::new();
    let _apps = crate::setup::apps::start(&desktop);
    let window = match desktop.find_app(&id).map(|w| w.first().copied()) {
        Ok(Some(w)) => w,
        Ok(None) => {
            print("explore: у программы нет открытого окна: откройте её и повторите");
            return ExitCode::from(2);
        }
        Err(e) => {
            print(&format!("explore: окна не прочитать: {e}"));
            return ExitCode::from(2);
        }
    };
    print("explore: раскрываю меню, ничего не нажимаю; не трогайте окно до конца");
    let store = alfred_app_maps::MapStore::new(dir);
    // Хозяин только что нажимал Enter в консоли: следить за вводом нет смысла.
    match alfred_app_maps::explore_app(
        &store,
        &id,
        &desktop.version_hint(window),
        window,
        &desktop,
        false,
        crate::lessons::learn::unix_now(),
        &|| false,
    ) {
        Ok(r) => {
            print(&render(app, &r));
            ExitCode::SUCCESS
        }
        Err(e) => {
            print(&format!("explore: не вышло: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Не Windows: изучать нечем.
#[cfg(not(windows))]
pub(crate) fn run_other(_app: &str) -> std::process::ExitCode {
    let _ = crate::setup::out::print_line("explore: только Windows");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn report_has_counts_time_and_the_reason_but_no_names() {
        let r = ExploreReport {
            nodes: 312,
            revealed: 140,
            sections: 9,
            skipped: 3,
            stop: Some(Stop::Budget),
            elapsed: Duration::from_millis(2400),
        };
        let t = render("notepad", &r);
        for want in ["312", "140", "9", "3", "2400 мс", "вышло время"] {
            assert!(t.contains(want), "{t}");
        }
    }
}
