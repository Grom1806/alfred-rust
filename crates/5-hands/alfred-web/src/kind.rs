//! Какие бывают браузеры, как их узнать по слову хозяина и как выбрать нужный.
//!
//! Всё здесь чистые функции без ввода-вывода: реестр и файлы читает [`crate::launch`], а сюда
//! приходят уже прочитанные строки. Поэтому правила выбора проверяются на любой ОС.

use std::path::PathBuf;

/// Протокол управления браузером.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Chrome `DevTools` Protocol: все браузеры на Chromium.
    Cdp,
    /// `WebDriver` `BiDi`: Firefox.
    Bidi,
}

/// Браузер, которым умеет управлять Альфред.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BrowserKind {
    /// Google Chrome.
    Chrome,
    /// Microsoft Edge.
    Edge,
    /// Brave.
    Brave,
    /// Opera.
    Opera,
    /// Vivaldi.
    Vivaldi,
    /// Яндекс Браузер.
    Yandex,
    /// Mozilla Firefox.
    Firefox,
}

impl BrowserKind {
    /// Все известные браузеры в порядке предпочтения запасного выбора.
    pub const ALL: [Self; 7] = [
        Self::Chrome,
        Self::Edge,
        Self::Brave,
        Self::Opera,
        Self::Vivaldi,
        Self::Yandex,
        Self::Firefox,
    ];

    /// Протокол управления.
    pub const fn protocol(self) -> Protocol {
        match self {
            Self::Firefox => Protocol::Bidi,
            _ => Protocol::Cdp,
        }
    }

    /// Имя каталога профиля Альфреда: `%LOCALAPPDATA%\alfred\profiles\<имя>`.
    pub const fn profile_name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Brave => "brave",
            Self::Opera => "opera",
            Self::Vivaldi => "vivaldi",
            Self::Yandex => "yandex",
            Self::Firefox => "firefox",
        }
    }

    /// Название для хозяина.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Brave => "Brave",
            Self::Opera => "Opera",
            Self::Vivaldi => "Vivaldi",
            Self::Yandex => "Яндекс Браузер",
            Self::Firefox => "Firefox",
        }
    }

    /// Имя исполняемого файла (ключ `App Paths` в реестре).
    pub const fn exe_name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome.exe",
            Self::Edge => "msedge.exe",
            Self::Brave => "brave.exe",
            Self::Opera => "opera.exe",
            Self::Vivaldi => "vivaldi.exe",
            Self::Yandex => "browser.exe",
            Self::Firefox => "firefox.exe",
        }
    }

    /// Обычные места установки относительно каталогов `base` (Program Files, `LocalAppData`).
    /// Первый элемент пары: какая переменная окружения даёт корень.
    pub fn install_tails(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Chrome => &[
                ("PROGRAMFILES", r"Google\Chrome\Application\chrome.exe"),
                ("PROGRAMFILES(X86)", r"Google\Chrome\Application\chrome.exe"),
                ("LOCALAPPDATA", r"Google\Chrome\Application\chrome.exe"),
            ],
            Self::Edge => &[
                (
                    "PROGRAMFILES(X86)",
                    r"Microsoft\Edge\Application\msedge.exe",
                ),
                ("PROGRAMFILES", r"Microsoft\Edge\Application\msedge.exe"),
            ],
            Self::Brave => &[
                (
                    "PROGRAMFILES",
                    r"BraveSoftware\Brave-Browser\Application\brave.exe",
                ),
                (
                    "PROGRAMFILES(X86)",
                    r"BraveSoftware\Brave-Browser\Application\brave.exe",
                ),
                (
                    "LOCALAPPDATA",
                    r"BraveSoftware\Brave-Browser\Application\brave.exe",
                ),
            ],
            Self::Opera => &[
                ("LOCALAPPDATA", r"Programs\Opera\opera.exe"),
                ("PROGRAMFILES", r"Opera\opera.exe"),
                ("PROGRAMFILES(X86)", r"Opera\opera.exe"),
            ],
            Self::Vivaldi => &[
                ("LOCALAPPDATA", r"Vivaldi\Application\vivaldi.exe"),
                ("PROGRAMFILES", r"Vivaldi\Application\vivaldi.exe"),
            ],
            Self::Yandex => &[
                (
                    "LOCALAPPDATA",
                    r"Yandex\YandexBrowser\Application\browser.exe",
                ),
                (
                    "PROGRAMFILES",
                    r"Yandex\YandexBrowser\Application\browser.exe",
                ),
                (
                    "PROGRAMFILES(X86)",
                    r"Yandex\YandexBrowser\Application\browser.exe",
                ),
            ],
            Self::Firefox => &[
                ("PROGRAMFILES", r"Mozilla Firefox\firefox.exe"),
                ("PROGRAMFILES(X86)", r"Mozilla Firefox\firefox.exe"),
            ],
        }
    }

    /// Слова хозяина: «эдж», «в фаерфоксе» и т. п. (свёрнутый регистр, формы падежей).
    const fn words(self) -> &'static [&'static str] {
        match self {
            Self::Chrome => &[
                "хром",
                "хроме",
                "хрома",
                "хромом",
                "хрому",
                "гугл хром",
                "chrome",
                "google chrome",
            ],
            Self::Edge => &[
                "эдж",
                "эдже",
                "эджа",
                "эджем",
                "эджу",
                "эдге",
                "эдга",
                "edge",
                "microsoft edge",
                "майкрософт эдж",
            ],
            Self::Brave => &[
                "брейв",
                "брейве",
                "брейва",
                "брэйв",
                "брэйве",
                "брэйва",
                "brave",
            ],
            Self::Opera => &["опера", "опере", "оперу", "оперы", "оперой", "opera"],
            Self::Vivaldi => &["вивальди", "вивалди", "вивальдях", "vivaldi"],
            Self::Yandex => &[
                "яндекс браузер",
                "яндекс браузере",
                "яндекс браузера",
                "яндексбраузер",
                "яндекс.браузер",
                "yandex browser",
            ],
            Self::Firefox => &[
                "фаерфокс",
                "фаерфоксе",
                "фаерфокса",
                "файерфокс",
                "файерфоксе",
                "файерфокса",
                "файрфокс",
                "файрфоксе",
                "файрфокса",
                "огнелис",
                "огнелисе",
                "firefox",
                "mozilla",
                "мозилла",
                "мозилле",
            ],
        }
    }

    /// Узнать браузер по слову или короткой фразе хозяина (без учёта регистра и «ё»).
    pub fn from_word(word: &str) -> Option<Self> {
        let w = fold(word);
        let w = w.trim();
        if w.is_empty() {
            return None;
        }
        Self::ALL.into_iter().find(|k| k.words().contains(&w))
    }

    /// Браузер по `ProgId` ссылок `http` из реестра (`ChromeHTML`, `MSEdgeHTM`, `FirefoxURL-…`).
    pub fn from_prog_id(prog_id: &str) -> Option<Self> {
        let p = prog_id.trim().to_ascii_lowercase();
        let starts = |s: &str| p.starts_with(s);
        if starts("chromehtml") {
            Some(Self::Chrome)
        } else if starts("msedgehtm") {
            Some(Self::Edge)
        } else if starts("bravehtml") || starts("bravefile") {
            Some(Self::Brave)
        } else if starts("opera") {
            Some(Self::Opera)
        } else if starts("vivaldihtm") || starts("vivaldi") {
            Some(Self::Vivaldi)
        } else if starts("yandexhtml") || starts("yandex") {
            Some(Self::Yandex)
        } else if starts("firefoxurl") || starts("firefoxhtml") {
            Some(Self::Firefox)
        } else {
            None
        }
    }
}

/// Свёртка для сравнения слов: нижний регистр, «ё» как «е», без точек и тире по краям.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect::<String>()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_owned()
}

/// Значение параметра из вывода `reg query … /v Имя` (строка `    ProgId    REG_SZ    ChromeHTML`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_reg_value(output: &str, name: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(name)?;
        let (_, value) = rest.split_once("REG_SZ")?;
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// Значение пути из вывода `reg query … /ve` (строка вида `    (По умолчанию)    REG_SZ    C:\...\chrome.exe`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_reg_default_value(output: &str) -> Option<PathBuf> {
    output.lines().find_map(|line| {
        let (_, value) = line.split_once("REG_SZ")?;
        let value = value.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    })
}

/// Выбор браузера: названный в команде, иначе браузер по умолчанию, иначе Chrome.
///
/// Названный отдаётся как есть (если его нет, ошибку скажет запуск: «Edge не установлен»).
/// Браузер по умолчанию берётся, только если он установлен и мы умеем им управлять; иначе Chrome,
/// а если и Chrome нет, то первый установленный из известных.
pub fn choose(
    named: Option<BrowserKind>,
    default: Option<BrowserKind>,
    installed: &[BrowserKind],
) -> BrowserKind {
    if let Some(k) = named {
        return k;
    }
    if let Some(k) = default.filter(|k| installed.contains(k)) {
        return k;
    }
    if installed.is_empty() || installed.contains(&BrowserKind::Chrome) {
        return BrowserKind::Chrome;
    }
    BrowserKind::ALL
        .into_iter()
        .find(|k| installed.contains(k))
        .unwrap_or(BrowserKind::Chrome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_map_to_browsers_with_case_and_yo() {
        for (w, k) in [
            ("в эдже", None),
            ("эдже", Some(BrowserKind::Edge)),
            ("Эдж", Some(BrowserKind::Edge)),
            ("EDGE", Some(BrowserKind::Edge)),
            ("фаерфоксе", Some(BrowserKind::Firefox)),
            ("файрфокс", Some(BrowserKind::Firefox)),
            ("хроме", Some(BrowserKind::Chrome)),
            ("брейве", Some(BrowserKind::Brave)),
            ("опере", Some(BrowserKind::Opera)),
            ("вивальди", Some(BrowserKind::Vivaldi)),
            ("яндекс браузере", Some(BrowserKind::Yandex)),
            ("", None),
            ("гугле", None),
        ] {
            assert_eq!(BrowserKind::from_word(w), k, "{w:?}");
        }
    }

    #[test]
    fn every_kind_has_distinct_words_profile_and_exe() {
        let mut names = Vec::new();
        for k in BrowserKind::ALL {
            assert!(!k.words().is_empty());
            assert!(k.exe_name().to_ascii_lowercase().ends_with(".exe"));
            assert!(!k.install_tails().is_empty());
            for w in k.words() {
                assert_eq!(BrowserKind::from_word(w), Some(k), "{w}");
            }
            names.push(k.profile_name());
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), BrowserKind::ALL.len());
    }

    #[test]
    fn protocol_firefox_is_bidi_rest_cdp() {
        assert_eq!(BrowserKind::Firefox.protocol(), Protocol::Bidi);
        for k in BrowserKind::ALL
            .into_iter()
            .filter(|k| *k != BrowserKind::Firefox)
        {
            assert_eq!(k.protocol(), Protocol::Cdp);
        }
    }

    #[test]
    fn prog_ids_of_real_browsers() {
        for (id, k) in [
            ("ChromeHTML", Some(BrowserKind::Chrome)),
            ("MSEdgeHTM", Some(BrowserKind::Edge)),
            ("BraveHTML", Some(BrowserKind::Brave)),
            ("OperaStable", Some(BrowserKind::Opera)),
            ("VivaldiHTM.ABC123", Some(BrowserKind::Vivaldi)),
            ("YandexHTML.XYZ", Some(BrowserKind::Yandex)),
            ("FirefoxURL-308046B0AF4A39CB", Some(BrowserKind::Firefox)),
            ("IE.HTTP", None),
            ("", None),
        ] {
            assert_eq!(BrowserKind::from_prog_id(id), k, "{id}");
        }
    }

    #[test]
    fn reg_output_parsers() {
        let out = "\r\nHKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\http\\UserChoice\r\n    Hash    REG_SZ    abc=\r\n    ProgId    REG_SZ    MSEdgeHTM\r\n";
        assert_eq!(parse_reg_value(out, "ProgId").as_deref(), Some("MSEdgeHTM"));
        assert_eq!(parse_reg_value(out, "Nope"), None);
        assert_eq!(parse_reg_value("ERROR: not found", "ProgId"), None);
        let exe = "\r\nHKEY_LOCAL_MACHINE\\X\r\n    (Default)    REG_SZ    C:\\Program Files\\Mozilla Firefox\\firefox.exe\r\n";
        assert_eq!(
            parse_reg_default_value(exe).unwrap(),
            PathBuf::from(r"C:\Program Files\Mozilla Firefox\firefox.exe")
        );
        assert!(parse_reg_default_value("ERROR").is_none());
    }

    #[test]
    fn choice_named_then_default_then_chrome() {
        use BrowserKind::{Chrome, Edge, Firefox, Opera};
        let inst = [Chrome, Edge, Firefox];
        // названный берётся всегда
        assert_eq!(choose(Some(Opera), Some(Edge), &inst), Opera);
        // по умолчанию установленный
        assert_eq!(choose(None, Some(Edge), &inst), Edge);
        // по умолчанию неизвестный или не установлен: Chrome
        assert_eq!(choose(None, None, &inst), Chrome);
        assert_eq!(choose(None, Some(Opera), &inst), Chrome);
        // Chrome нет: первый установленный
        assert_eq!(choose(None, None, &[Firefox, Edge]), Edge);
        // ничего не известно: Chrome (ошибку скажет запуск)
        assert_eq!(choose(None, None, &[]), Chrome);
    }
}
