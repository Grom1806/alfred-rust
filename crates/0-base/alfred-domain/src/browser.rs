//! Какая программа — браузер: один список на весь Альфред.
//!
//! В окне браузера заголовок и вкладки — чужие страницы, а не программа, поэтому правила для
//! него особые. Раньше у каждого крейта был свой список, и они расходились: `LibreWolf` или
//! Яндекс Браузер где-то считались браузером, а где-то нет.

/// Слова имени программы, по которым она браузер (`google-chrome`, `browser.exe`, `opera-gx`).
const WORDS: &[&str] = &[
    "browser",
    "brave",
    "catsxp",
    "centbrowser",
    "chrome",
    "chromium",
    "duckduckgo",
    "falkon",
    "firefox",
    "floorp",
    "iexplore",
    "librewolf",
    "maxthon",
    "msedge",
    "opera",
    "palemoon",
    "safari",
    "seamonkey",
    "slimjet",
    "supermium",
    "thorium",
    "vivaldi",
    "waterfox",
];

/// Обычные слова: браузер, только если это всё имя (`arc`, а не `arc-map`; `yandex`, а не
/// `yandex-disk`).
const WHOLE: &[&str] = &[
    "arc",
    "atlas",
    "comet",
    "dia",
    "edge",
    "helium",
    "mercury",
    "microsoft-edge",
    "tor",
    "whale",
    "yandex",
    "zen",
];

/// Браузер ли это: имя программы (`google-chrome`), имя файла (`chrome.exe`) или путь к нему.
#[must_use]
pub fn is_browser(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    let file = low.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    WHOLE.contains(&stem)
        || stem
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| WORDS.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::is_browser;

    #[test]
    fn browsers_are_known_by_id_file_and_path_and_others_are_not() {
        for name in [
            "google-chrome",
            "opera-gx",
            "microsoft-edge",
            "yandex",
            "browser.exe",
            "LibreWolf.exe",
            "CentBrowser.exe",
            r"C:\Program Files\Zen\zen.exe",
            "Comet.exe",
            "dia",
        ] {
            assert!(is_browser(name), "{name}");
        }
        for name in [
            "",
            "solid-edge",
            "yandex-disk",
            "arc-map",
            "media-player",
            "msedgewebview2.exe",
        ] {
            assert!(!is_browser(name), "{name}");
        }
    }
}
