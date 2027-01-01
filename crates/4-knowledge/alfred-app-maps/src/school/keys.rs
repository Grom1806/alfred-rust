//! Какие клавиши мозгу в какой программе закрыты.
//!
//! Мозг знает горячие клавиши сотен программ на память, поэтому открыто почти всё, а здесь только
//! то, что нажимать нельзя: сохраняет поверх файла, печатает, отправляет или запускает. Одна
//! клавиша в разных программах значит разное, поэтому таблица по видам программ. Каждая строка
//! сверена со справкой программы, а где справка молчит, сказано об этом.
//!
//! Имена файлов сверяются целиком (с номером версии: `gimp-2.10`), не куском: «code» не должно
//! узнаваться в «barcode».

use super::rules::{enter_sends, exe_stem};

/// Файл `stem` это программа `name`, может быть, с номером версии или разрядностью: `idea64`.
fn is(stem: &str, name: &str) -> bool {
    stem.strip_prefix(name)
        .is_some_and(|rest| rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'.' | b'-')))
}

fn any(stem: &str, names: &[&str]) -> bool {
    names.iter().any(|n| is(stem, n))
}

/// Деньги, переписка и почта, которых нет в общем списке личных программ.
const PERSONAL: &[&str] = &[
    "sparkasse",
    "sfirm",
    "elster",
    "elsterformular",
    "wiso",
    "paypal",
    "quicken",
    "coinbase",
    "bitcoin-qt",
    "trezor suite",
    "ledger live",
    "line",
    "kakaotalk",
    "webex",
    "ciscocollabhost",
    "ringcentral",
    "trillian",
    "mirc",
    "hexchat",
    "tutanota",
    "tuta",
    "betterbird",
    "spark",
    "claws-mail",
    "session",
    "jami",
    "wire",
    "zalo",
    "wickr",
];

/// Средства самой системы: клавиша там меняет реестр, диски, службы, завершает программы.
const SYSTEM_TOOLS: &[&str] = &[
    "regedit",
    "mmc",
    "taskmgr",
    "msconfig",
    "msinfo32",
    "systemsettings",
    "control",
    "rundll32",
    "consent",
    "credentialuibroker",
    "logonui",
    "lockapp",
    "securityhealthhost",
    "diskpart",
    "cleanmgr",
    "dfrgui",
    "partitionwizard",
    "partassist",
    "diskgenius",
    "rufus",
    "balenaetcher",
    "veracrypt",
    "macrium reflect",
    "trueimage",
    "ccleaner",
    "bleachbit",
    "procexp",
    "processhacker",
    "systeminformer",
    "autoruns",
    "perfmon",
    "resmon",
    "recoverydrive",
    // Рамка приложений Магазина одна на всех: точного имени программы в ней нет.
    "applicationframehost",
];

/// Начала имён установщиков: `setup-x64.exe`, `unins000.exe`.
const INSTALLERS: &[&str] = &[
    "setup",
    "install",
    "unins",
    "msiexec",
    "update",
    "vc_redist",
];

/// Терминалы, которых нет в списке консолей исполнителя.
const TERMINALS: &[&str] = &[
    "mobaxterm",
    "securecrt",
    "termius",
    "conemu",
    "xshell",
    "ghostty",
    "rio",
    "cmder",
];

/// Чужой экран: клавиша уходит в другой компьютер.
const REMOTE: &[&str] = &[
    "vmware",
    "vmware-view",
    "vmplayer",
    "virtualbox",
    "virtualboxvm",
    "vmconnect",
    "parsecd",
    "parsec",
    "moonlight",
    "ultraviewer",
    "ultraviewer_desktop",
    "vncviewer",
    "tvnviewer",
    "nxplayer",
    "quickassist",
    "wfica32",
    "splashtop",
    "strwinclt",
    "wfreerdp",
    "remotedesktop",
];

/// Игры и их магазины. Игру во весь экран узнаёт и исполнитель.
const GAMES: &[&str] = &[
    "steam",
    "steamwebhelper",
    "epicgameslauncher",
    "battle.net",
    "riotclientux",
    "cs2",
    "csgo",
    "dota2",
    "valorant",
    "fortniteclient-win64-shipping",
    "minecraft",
    "minecraftlauncher",
    "robloxplayerbeta",
    "leagueclient",
    "leagueclientux",
    "eldenring",
];

/// Начала имён игр: у их запускателей в имени номер сборки (`fivem_b2699_gtaprocess.exe`).
const GAME_STARTS: &[&str] = &[
    "gta",
    "fivem",
    "redm",
    "ragemp",
    "altv",
    "majestic launcher",
];

/// Файлы и картинки списком: `Delete` там удаляет, а в архиве и на сервере насовсем.
const FILE_MANAGERS: &[&str] = &[
    "7zfm",
    "winrar",
    "peazip",
    "nanazip",
    "bandizip",
    "everything",
    "winscp",
    "filezilla",
    "cyberduck",
    "photos",
    "microsoft.photos",
    "i_view",
    "xnview",
    "xnviewmp",
    "imageglass",
    "acdsee",
    "files",
    "xplorer2",
    "dopus",
    "totalcmd",
    "far",
    "q-dir",
    "freecommander",
    "doublecmd",
    "onecommander",
    "freefilesync",
    "treesizefree",
    "windirstat",
    "qbittorrent",
    "utorrent",
    "bittorrent",
    "transmission-qt",
];

/// Программы Git: половина их клавиш отправляет код, сливает и удаляет ветки
/// (docs.github.com, «GitHub Desktop keyboard shortcuts»).
const GIT: &[&str] = &[
    "githubdesktop",
    "gitkraken",
    "sourcetree",
    "fork",
    "tortoisegitproc",
    "smartgit",
    "sublime_merge",
    "gitextensions",
];

/// Программы баз данных: клавиша выполняет запрос из окна, и удалённое им не вернуть.
const DATABASES: &[&str] = &[
    "ssms",
    "azuredatastudio",
    "dbeaver",
    "heidisql",
    "mysqlworkbench",
    "pgadmin",
    "sqldeveloper",
    "sqldeveloperw",
    "sqldeveloper64w",
    "plsqldev",
    "sqlitestudio",
    "db browser for sqlite",
    "db browser for sqlcipher",
    "tableplus",
    "beekeeper studio",
    "beekeeper-studio",
    "toad",
    "navicat",
    "dbvis",
    "linqpad",
];

const OFFICE: &[&str] = &[
    "winword", "excel", "powerpnt", "msaccess", "mspub", "visio", "winproj", "wps", "et", "wpp",
];
const WORD: &[&str] = &["winword"];
const SHEETS: &[&str] = &["excel", "et"];
const SLIDES: &[&str] = &["powerpnt", "wpp"];
const LIBRE: &[&str] = &[
    "soffice",
    "soffice.bin",
    "swriter",
    "scalc",
    "simpress",
    "sdraw",
];

/// Редакторы кода и среды, где клавиша запускает программу хозяина. Python и Java: под этими
/// файлами работают IDLE, Thonny, Spyder и часть сред.
const CODE: &[&str] = &[
    "code",
    "code - insiders",
    "vscodium",
    "cursor",
    "windsurf",
    "trae",
    "antigravity",
    "positron",
    "devenv",
    "blend",
    "idea",
    "pycharm",
    "webstorm",
    "phpstorm",
    "clion",
    "rider",
    "goland",
    "rubymine",
    "rustrover",
    "datagrip",
    "dataspell",
    "studio",
    "fleet",
    "eclipse",
    "eclipsew",
    "netbeans",
    "notepad++",
    "sublime_text",
    "zed",
    "geany",
    "codeblocks",
    "devcpp",
    "qtcreator",
    "lazarus",
    "rstudio",
    "spyder",
    "thonny",
    "matlab",
    "arduino",
    "arduino ide",
    "unity",
    "godot",
    "gvim",
    "emacs",
    "kate",
    "brackets",
    "python",
    "pythonw",
    "java",
    "javaw",
];

/// VS Code и его ветви: там `Ctrl+R` показывает недавние папки, а `Ctrl+Shift+K` удаляет строку.
const VSCODE: &[&str] = &["code", "code - insiders", "vscodium", "cursor", "windsurf"];

const SAVES: &str = "здесь она сохраняет файл, пишите cmd save";
const PRINTS: &str = "здесь она ведёт к печати, пишите key ctrl+p";
const MACROS: &str = "здесь она открывает или запускает макрос";
const RUNS: &str = "здесь она запускает программу, собирает её или сохраняет все файлы";
const QUERIES: &str = "здесь она выполняет запрос к базе или меняет её записи";
const SYSTEM_WIDE: &str = "на ней бывает ярлык Windows, нажмите кнопку по имени";
const SENDS: &str = "здесь она отправляет наружу";

/// Рабочая ли это программа, где годятся её собственные сочетания (имя или путь к exe). Личные,
/// системные, установщики, терминалы, чужой экран, игры и файловые менеджеры нет.
#[must_use]
pub fn own_keys_fit(name: &str) -> bool {
    let low = name.to_lowercase();
    let stem = exe_stem(&low);
    let closed = [
        PERSONAL,
        SYSTEM_TOOLS,
        TERMINALS,
        REMOTE,
        GAMES,
        FILE_MANAGERS,
        GIT,
    ];
    !enter_sends(name)
        && !closed.iter().any(|names| any(stem, names))
        && !INSTALLERS.iter().any(|i| stem.starts_with(i))
        && !GAME_STARTS.iter().any(|g| stem.starts_with(g))
        && !stem.contains("installer")
}

/// Почему клавиша `key` закрыта именно в программе `exe` (имя файла или путь).
#[must_use]
pub fn key_closed(exe: &str, key: &str) -> Option<&'static str> {
    let low = exe.to_lowercase();
    let stem = exe_stem(&low);
    let (mods, main) = key.rsplit_once('+').unwrap_or(("", key));
    if mods == "ctrl+alt" && main.len() == 1 && !any(stem, WORD) {
        return Some(SYSTEM_WIDE);
    }
    if any(stem, DATABASES) && runs_query(key, mods, main) {
        return Some(QUERIES);
    }
    if any(stem, GIT) && key == "ctrl+p" {
        return Some(SENDS);
    }
    if any(stem, OFFICE) {
        // Справка Word: Shift+F12 и Alt+Shift+F2 сохраняют, Ctrl+F2 и Ctrl+Shift+F12 открывают
        // печать, Alt+F11 редактор макросов, Alt+Shift+F9 запускает поле MACROBUTTON. F12 открыта:
        // это окно «Сохранить как», само оно ничего не пишет.
        match key {
            "shift+f12" | "alt+shift+f2" => return Some(SAVES),
            "ctrl+f2" | "ctrl+shift+f12" => return Some(PRINTS),
            "alt+f11" | "alt+shift+f11" | "alt+shift+f9" => return Some(MACROS),
            _ => {}
        }
    }
    // Справка Excel советует вешать макросы книги на Ctrl+Shift+буква: у них нет своего дела.
    // Открыты только занятые самим Excel; O и P в нынешней справке уже не названы.
    if any(stem, SHEETS) {
        let letter = main.len() == 1 && main.bytes().all(|b| b.is_ascii_lowercase());
        let own = matches!(main, "a" | "f" | "g" | "l" | "o" | "p" | "u");
        if letter && (mods == "ctrl+shift" && !own || mods == "ctrl" && matches!(main, "j" | "m")) {
            return Some(MACROS);
        }
    }
    // Показ в сети. В нынешней справке PowerPoint клавиши уже нет, в прежних версиях она есть.
    if any(stem, SLIDES) && matches!(key, "ctrl+f5" | "ctrl+shift+f5") {
        return Some(SENDS);
    }
    if any(stem, LIBRE) && key == "alt+f11" {
        return Some(MACROS);
    }
    // Ctrl+E пишет поверх ранее выгруженного файла без вопроса; справка называет только
    // Ctrl+Shift+E, которая спрашивает имя.
    if any(stem, &["gimp"]) && key == "ctrl+e" {
        return Some(SAVES);
    }
    if any(stem, VSCODE) && matches!(key, "ctrl+r" | "ctrl+shift+k") {
        return None;
    }
    (any(stem, CODE) && runs_code(key, mods, main)).then_some(RUNS)
}

/// Клавиши запуска, отладки, сборки, терминала и «сохранить всё» у Visual Studio, VS Code,
/// `IntelliJ`, Notepad++ (справки программ). Функциональные закрыты рядом: F7 в одной среде шаг
/// отладки, F10 и F11 в другой запускают программу с начала.
fn runs_code(key: &str, mods: &str, main: &str) -> bool {
    matches!(main, "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11")
        || (main == "enter" && !mods.is_empty())
        || (main == "backtick" && mods.contains("ctrl"))
        || matches!(
            key,
            // Палитра команд; в Notepad++ проигрывает макрос.
            "ctrl+shift+p"
                | "ctrl+shift+r"
                | "ctrl+shift+b"
                | "ctrl+shift+s"
                | "ctrl+shift+k"
                | "ctrl+r"
                | "ctrl+f2"
                | "ctrl+shift+f2"
                | "alt+delete"
        )
}

/// Клавиши, которые в программах баз данных выполняют запрос, подтверждают или откатывают правку и
/// удаляют записи (справки SSMS, `DBeaver`, `MySQL` Workbench; шпаргалки `HeidiSQL`, SQL Developer,
/// `SQLiteStudio`). У соседних программ они разные, поэтому закрыты все вместе.
fn runs_query(key: &str, mods: &str, main: &str) -> bool {
    matches!(
        main,
        "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" | "delete"
    ) || (main == "enter" && !mods.is_empty())
        || matches!(key, "ctrl+e" | "ctrl+r" | "ctrl+shift+r" | "ctrl+backslash")
}

/// Меняет ли клавиша документ, лист или вкладку в том же окне: по окну этого не видно, и текст
/// следом лёг бы в другой документ хозяина.
#[must_use]
pub fn turns_document(key: &str) -> bool {
    let (mods, main) = key.rsplit_once('+').unwrap_or(("", key));
    match main {
        "tab" | "pageup" | "pagedown" | "f6" => mods.contains("ctrl"),
        "n" | "o" | "t" => matches!(mods, "ctrl" | "ctrl+shift"),
        "f12" => mods == "ctrl",
        "f11" => matches!(mods, "" | "shift"),
        "f1" => mods == "alt+shift",
        _ => false,
    }
}

/// Удаляет ли клавиша то, что под курсором или выделено.
#[must_use]
pub fn deletes(key: &str) -> bool {
    matches!(key.rsplit('+').next(), Some("delete" | "backspace"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_programs_are_told_by_the_whole_file_name() {
        for good in [
            "winword.exe",
            "soffice.bin",
            "Photoshop.exe",
            "notepad.exe",
            "idea64.exe",
            "gimp-2.10.exe",
            "barcode.exe",
            "blender.exe",
            "Notion.exe",
        ] {
            assert!(own_keys_fit(good), "{good}");
        }
        for bad in [
            "chrome.exe",
            "outlook.exe",
            "regedit.exe",
            "taskmgr.exe",
            "setup-x64.exe",
            "unins000.exe",
            "mobaxterm.exe",
            "VirtualBoxVM.exe",
            "7zFM.exe",
            "GitHubDesktop.exe",
            "GTA5_Enhanced.exe",
            "FiveM_b2699_GTAProcess.exe",
            "elster.exe",
            "explorer.exe",
            "ApplicationFrameHost.exe",
            "",
        ] {
            assert!(!own_keys_fit(bad), "{bad}");
        }
    }

    #[test]
    fn a_key_is_closed_only_where_it_does_harm() {
        for (exe, key, closed) in [
            ("winword.exe", "shift+f12", true),
            ("soffice.bin", "shift+f12", false),
            ("winword.exe", "f12", false),
            ("excel.exe", "ctrl+shift+q", true),
            ("excel.exe", "ctrl+shift+l", false),
            ("winword.exe", "ctrl+shift+l", false),
            ("powerpnt.exe", "ctrl+f5", true),
            ("gimp-3.0.exe", "ctrl+e", true),
            ("winword.exe", "ctrl+e", false),
            ("idea64.exe", "shift+f10", true),
            ("photoshop.exe", "shift+f10", false),
            ("code.exe", "ctrl+enter", true),
            ("winword.exe", "ctrl+enter", false),
            ("code.exe", "f12", false),
            ("githubdesktop.exe", "ctrl+p", true),
            ("ssms.exe", "f5", true),
            ("dbeaver.exe", "ctrl+enter", true),
            ("heidisql.exe", "ctrl+delete", true),
            ("ssms.exe", "ctrl+n", false),
            ("code.exe", "ctrl+shift+k", false),
            ("idea64.exe", "ctrl+shift+k", true),
            ("winword.exe", "ctrl+alt+1", false),
            ("excel.exe", "ctrl+alt+1", true),
        ] {
            assert_eq!(key_closed(exe, key).is_some(), closed, "{exe} {key}");
        }
    }
}
