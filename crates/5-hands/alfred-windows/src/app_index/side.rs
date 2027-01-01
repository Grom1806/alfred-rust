//! Спутники программы: установщик, обновление, справка, «что нового», безопасный режим, сайт.
//!
//! Они лежат в «Пуске» рядом с программой и начинаются с её же имени: «Visual Studio Installer»
//! рядом с «Visual Studio Code». Спутник уступает программе: его зовут только точным именем, и
//! в этом имени есть слово, которое делает его спутником. Узнаётся он по виду записи (название,
//! файл, аргументы ярлыка), а не по списку программ.

use std::path::Path;

use super::also::exe_of;
use super::{AppEntry, Launch};

/// Слова названия, с которыми это уже не сама программа.
const WORDS: &[&str] = &[
    "install",
    "installer",
    "setup",
    "update",
    "updater",
    "repair",
    "manuals",
    "installationsprogramm",
    "deinstallieren",
    "deinstallation",
    "aktualisieren",
    "aktualisierung",
    "hilfe",
    "handbuch",
    "benutzerhandbuch",
    "anleitung",
    "webseite",
    "neuerungen",
    "установщик",
    "установка",
    "установить",
    "обновление",
    "обновления",
    "обновить",
];
/// То же несколькими словами.
const PHRASES: &[&str] = &[
    "safe mode",
    "what s new",
    "whats new",
    "abgesicherter modus",
    "безопасный режим",
    "безопасном режиме",
    "что нового",
];
/// Части имени файла установщика и обновлятора.
const FILES: &[&str] = &["setup", "install", "updater"];
/// Документы и страницы: справка и сайт, а не программа.
const PAGES: &[&str] = &[
    "url", "website", "htm", "html", "chm", "hlp", "txt", "pdf", "rtf", "md",
];
/// Аргументы ярлыка, с которыми та же программа запускается не для работы.
const FLAGS: &[&str] = &["safe-mode", "safemode", "safe", "uninstall", "repair"];

/// Есть ли в названии слово спутника.
pub(crate) fn side_name(name: &str) -> bool {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let whole = format!(" {} ", words.join(" "));
    words.iter().any(|w| WORDS.contains(&w.as_str()))
        || PHRASES.iter().any(|p| whole.contains(&format!(" {p} ")))
}

/// Документ или страница, а не программа.
fn is_page(target: &str) -> bool {
    let low = target.to_lowercase();
    low.starts_with("http://")
        || low.starts_with("https://")
        || Path::new(&low)
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| PAGES.contains(&x))
}

/// Ведёт ли ярлык с целью `target` и аргументами `args` не в саму программу. Сайт, поставленный
/// браузером как программа (`--app`), это программа.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn side_link(target: &str, args: &str) -> bool {
    let low = args.to_lowercase();
    let flag = |w: &str| {
        w.strip_prefix(['-', '/'])
            .is_some_and(|w| FLAGS.contains(&w.trim_start_matches('-')))
    };
    is_page(target)
        || low.split_whitespace().any(flag)
        || (!low.contains("--app") && low.split_whitespace().any(|w| is_page(w.trim_matches('"'))))
            && alfred_domain::is_browser(target)
}

/// Спутник ли эта запись.
pub(crate) fn is_side(entry: &AppEntry) -> bool {
    entry.side
        || side_name(&entry.name)
        || exe_of(entry).is_some_and(|exe| FILES.iter().any(|f| exe.to_lowercase().contains(f)))
        || matches!(&entry.launch, Launch::Aumid(id) if is_page(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_companion_is_told_by_its_name_target_and_arguments() {
        for (name, side) in [
            ("Visual Studio Installer", true),
            ("OBS Studio (Safe Mode)", true),
            ("What's New in Acme", true),
            ("Acme im abgesicherter Modus", true),
            ("Visual Studio Code", false),
            ("Google Docs", false),
            ("Safe Exam Browser", false),
        ] {
            assert_eq!(side_name(name), side, "{name}");
        }
        for (target, args, side) in [
            (r"C:\Acme\acme.exe", "", false),
            (r"C:\Acme\acme.exe", "-safe-mode", true),
            (r"C:\Acme\readme.txt", "", true),
            (r"C:\G\chrome.exe", "https://acme.example/help", true),
            (r"C:\G\chrome.exe", "--app=https://acme.example/", false),
            (r"C:\Acme\acme.exe", "--profile safe", false),
        ] {
            assert_eq!(side_link(target, args), side, "{target} {args}");
        }
    }
}
