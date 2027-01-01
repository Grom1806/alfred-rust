//! Автозагрузка: подозрительные места запуска и слишком длинный список.

use crate::model::{Area, Evidence, Finding, Remedy, SettingsPage, Severity};
use crate::probe::StartRow;

use super::short;

const SRC: &str = "WMI Win32_StartupCommand";
/// Сколько программ в автозагрузке считать «много».
const MANY: usize = 30;
/// Места, откуда настоящие программы себя в автозагрузку не ставят.
const ODD_PLACES: [&str; 4] = [
    "\\temp\\",
    "\\users\\public\\",
    "\\downloads\\",
    "\\appdata\\local\\temp",
];

/// Только программа из командной строки автозагрузки: аргументы могут нести токены и ключи.
fn exe_only(cmd: &str) -> String {
    let cmd = cmd.trim();
    let exe = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        // Без кавычек: до первого пробела после расширения .exe (путь может содержать пробелы).
        let low = cmd.to_ascii_lowercase();
        low.find(".exe")
            .map_or_else(|| cmd.split(' ').next().unwrap_or(""), |i| &cmd[..i + 4])
    };
    short(exe, 100)
}

pub(super) fn check(rows: &[StartRow], out: &mut Vec<Finding>) {
    let odd: Vec<&StartRow> = rows
        .iter()
        .filter(|r| {
            let c = r.cmd.to_lowercase();
            ODD_PLACES.iter().any(|p| c.contains(p))
        })
        .collect();
    if !odd.is_empty() {
        out.push(
            Finding::new(
                Area::Startup,
                Severity::Warn,
                "startup.odd_place",
                format!("В автозагрузке {} запуск(а) из временных папок", odd.len()),
                "Запуск из Temp, Downloads или Public нетипичен для обычных программ. Проверьте, что это вы ставили.",
                odd.iter()
                    .take(5)
                    .map(|r| Evidence::new(SRC, format!("{} → {}", short(&r.name, 40), exe_only(&r.cmd))))
                    .collect(),
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::StartupApps)),
        );
    }
    if rows.len() > MANY {
        out.push(
            Finding::new(
                Area::Startup,
                Severity::Info,
                "startup.many",
                format!("В автозагрузке {} программ", rows.len()),
                "Чем длиннее список, тем дольше включается ПК. Лишнее можно отключить в «Параметрах».",
                vec![Evidence::new(SRC, format!("записей: {}", rows.len()))],
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::StartupApps)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::exe_only;

    #[test]
    fn only_the_program_is_printed_not_its_arguments() {
        assert_eq!(
            exe_only(r#""C:\Program Files\App\a.exe" --token=SECRET123"#),
            r"C:\Program Files\App\a.exe"
        );
        assert_eq!(
            exe_only(r"C:\Users\a\App Data\x.EXE /key abcdef"),
            r"C:\Users\a\App Data\x.EXE"
        );
        assert_eq!(exe_only("tool --pass=1"), "tool");
    }
}
