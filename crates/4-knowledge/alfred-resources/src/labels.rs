//! Подписи меню из переводов рядом с программой: `.ini` (`locale/ru-RU.ini`) и переводы Qt `.qm`
//! (`translations/app_ru.qm`). Клавиш там нет, но имена команд известны до первого взгляда на окно.
//! Только чтение; по сети не ходим.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::install::{clean, list, name, read_limited};
use crate::qm;

/// Подписей, не больше.
const MAX_LABELS: usize = 2000;
/// Файлов переводов за раз, каждого вида.
const MAX_FILES: usize = 16;
/// Строк в наборе до отбора: враждебные файлы не раздуют память.
const MAX_SEEN: usize = 20_000;
/// Папок за один поиск.
const MAX_DIRS: usize = 500;
/// Глубина поиска папки переводов.
const DEPTH: usize = 3;
/// Подпись длиннее этого не команда.
const MAX_LABEL: usize = 80;
const LOCALE_DIRS: [&str; 6] = [
    "locale",
    "locales",
    "lang",
    "languages",
    "translations",
    "i18n",
];
/// Переводы самой библиотеки Qt: там её сообщения, а не команды программы.
const QT_CATALOGS: [&str; 14] = [
    "qt",
    "qtbase",
    "qt_help",
    "qtconnectivity",
    "qtdeclarative",
    "qtlocation",
    "qtmultimedia",
    "qtquickcontrols",
    "qtquickcontrols2",
    "qtscript",
    "qtserialport",
    "qtwebengine",
    "qtwebsockets",
    "qtxmlpatterns",
];
/// Нужные языки по убыванию желанности.
const LANGS: [&str; 2] = ["ru", "en"];
/// Программа лежит в такой папке — переводы на уровень выше.
const BIN_DIRS: [&str; 5] = ["bin", "64bit", "32bit", "x64", "x86"];

/// Подписи меню из переводов программы `exe`. Нечего читать — пусто.
#[must_use]
pub fn read_labels(exe: &Path) -> Vec<String> {
    let Some(home) = exe.parent().filter(|_| !on_network(exe)) else {
        return Vec::new();
    };
    let mut root = home;
    // Не выше двух папок: дальше уже чужие программы.
    for _ in 0..2 {
        match root.parent() {
            Some(up) if BIN_DIRS.contains(&name(root).as_str()) => root = up,
            _ => break,
        }
    }
    let (ini, mut compiled) = translations(root);
    // Qt часто кладёт `.qm` прямо рядом с программой.
    if home != root {
        compiled.extend(
            list(home)
                .0
                .into_iter()
                .filter(|f| qm_language(f).is_some()),
        );
    }
    // Если файлов больше предела, русские не должны проиграть английским по алфавиту.
    compiled.sort_by_key(|f| qm_language(f));
    let mut labels = BTreeSet::new();
    for file in ini {
        if let Some(bytes) = read_limited(&file) {
            menu_values(&String::from_utf8_lossy(&bytes), &mut labels);
        }
    }
    for file in compiled.into_iter().take(MAX_FILES) {
        if let Some(bytes) = read_limited(&file) {
            qm::translations(&bytes, &mut |text| qm_label(text, &mut labels));
        }
    }
    labels.into_iter().take(MAX_LABELS).collect()
}

/// Сетевой путь (`\\сервер\папка`): чтение по нему ушло бы в сеть и могло бы надолго повиснуть.
fn on_network(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('/', "\\");
    text.strip_prefix(r"\\").is_some_and(|rest| {
        // `\\?\C:\…` — длинный локальный путь.
        rest.strip_prefix(r"?\")
            .is_none_or(|local| local.starts_with("UNC"))
    })
}

/// Номер языка в [`LANGS`] для `.qm` по имени (`app_ru`, `ru_RU`) или по папке (`ru/app.qm`).
/// `None`: не `.qm`, чужой язык или каталог самой Qt.
fn qm_language(file: &Path) -> Option<usize> {
    let n = name(file);
    let parts: Vec<&str> = n.strip_suffix(".qm")?.split(['_', '-', '.']).collect();
    let found = parts
        .iter()
        .enumerate()
        .find_map(|(at, p)| Some((at, LANGS.iter().position(|l| l == p)?)));
    let (catalog, lang) = if let Some((at, lang)) = found {
        (parts[..at].join("_"), lang)
    } else {
        let folder = name(file.parent()?);
        let code = folder.split(['_', '-']).next()?;
        (parts.join("_"), LANGS.iter().position(|l| *l == code)?)
    };
    (!QT_CATALOGS.contains(&catalog.as_str())).then_some(lang)
}

/// Файлы переводов нужных языков из папок под `root`: (`.ini`, `.qm`).
fn translations(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut ini, mut compiled) = (Vec::new(), Vec::new());
    let mut queue = vec![(root.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        let (files, dirs) = list(&dir);
        if depth > 0 && LOCALE_DIRS.contains(&name(&dir).as_str()) {
            for sub in dirs {
                let n = name(&sub);
                if LANGS.iter().any(|l| n.starts_with(l)) && seen < MAX_DIRS {
                    seen += 1;
                    compiled.extend(
                        list(&sub)
                            .0
                            .into_iter()
                            .filter(|f| qm_language(f).is_some()),
                    );
                }
            }
            for file in files {
                let n = name(&file);
                if n.strip_suffix(".ini")
                    .is_some_and(|stem| LANGS.iter().any(|l| stem.starts_with(l)))
                {
                    ini.push(file);
                } else if qm_language(&file).is_some() {
                    compiled.push(file);
                }
            }
        } else {
            if depth == 0 {
                compiled.extend(files.into_iter().filter(|f| qm_language(f).is_some()));
            }
            if depth < DEPTH {
                queue.extend(dirs.into_iter().map(|d| (d, depth + 1)));
            }
        }
    }
    ini.truncate(MAX_FILES);
    (ini, compiled)
}

/// Перевод из `.qm`, похожий на команду: не сообщение, не разметка и не подстановка.
fn qm_label(text: &str, into: &mut BTreeSet<String>) {
    // После табуляции в пункте меню пишут клавишу.
    let text = text.split('\t').next().unwrap_or_default().trim();
    let sentence = text.ends_with(['!', '?']) || text.ends_with('.') && !text.ends_with("...");
    if !sentence
        && !text.contains(['<', '{'])
        && !text.contains(char::is_control)
        && text.contains(char::is_alphabetic)
    {
        push_label(text, into);
    }
}

/// Общий отбор подписи для обоих форматов.
fn push_label(value: &str, into: &mut BTreeSet<String>) {
    // Подстановки и переносы это сообщения, а не пункты; U+FFFD значит, что файл не в UTF-8.
    if value.contains(['%', '\\', '\u{FFFD}']) || into.len() >= MAX_SEEN {
        return;
    }
    let label = clean(value);
    if !label.is_empty()
        && label.chars().count() <= MAX_LABEL
        && label.split_whitespace().count() <= 8
    {
        into.insert(label);
    }
}

/// Значения ключей про меню; в файле без таких ключей — значения с буквой-ускорителем `&`.
fn menu_values(text: &str, into: &mut BTreeSet<String>) {
    let pairs: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches('"')))
        .collect();
    let menu = |key: &str| key.to_ascii_lowercase().contains("menu");
    let keyed = pairs.iter().any(|(k, _)| menu(k));
    for (key, value) in pairs {
        if keyed && !menu(key) || !keyed && !value.contains('&') {
            continue;
        }
        push_label(value, into);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn menu_labels_come_from_the_translation_above_the_bin_folder() {
        let dir = std::env::temp_dir().join(format!("alfred-labels-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let locale = dir.join("data/app/locale");
        let ini = "Basic.MainMenu.File.Export=\"&Export\"\nBasic.MainMenu.File.Show=\"Show &Recordings...\"\n\
                   Basic.Status=\"Ready\"\nBasic.MainMenu.Count=\"%1 files\"\n";
        let made = fs::create_dir_all(&locale)
            .and_then(|()| fs::write(locale.join("en-US.ini"), ini))
            .and_then(|()| fs::write(locale.join("de-DE.ini"), "Menu.X=\"Datei\"\n"));
        assert!(made.is_ok(), "{made:?}");
        assert_eq!(
            read_labels(&dir.join("bin/64bit/app.exe")),
            ["Export", "Show Recordings"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn qt_translations_of_the_user_language_give_labels() {
        let dir = std::env::temp_dir().join(format!("alfred-qm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let tr = dir.join("translations");
        let ru = qm::tests::file(&[
            "&Открыть...\tCtrl+O",
            "Файл не найден.",
            "Удалено %n",
            "<b>Важно</b>",
        ]);
        let made = fs::create_dir_all(&tr)
            .and_then(|()| fs::write(tr.join("app_ru.qm"), ru))
            .and_then(|()| fs::write(tr.join("app_de.qm"), qm::tests::file(&["Datei"])))
            .and_then(|()| fs::write(tr.join("qtbase_ru.qm"), qm::tests::file(&["Отмена"])))
            .and_then(|()| fs::write(dir.join("ru_RU.qm"), qm::tests::file(&["Вид"])));
        assert!(made.is_ok(), "{made:?}");
        assert_eq!(read_labels(&dir.join("app.exe")), ["Вид", "Открыть"]);
        assert!(on_network(Path::new(r"\\host\share\app.exe")));
        assert!(!on_network(Path::new(r"\\?\C:\app\app.exe")));
        let _ = fs::remove_dir_all(&dir);
    }
}
