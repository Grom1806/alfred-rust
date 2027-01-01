//! Та же команда, записанная не по протоколу.
//!
//! Мозг пишет «1. launch notepad», «key ctrl+s», «wait 500ms», «set Ширина=100»: смысл однозначен, а
//! строка не читалась, и шаг пропадал. [`plain_line`] переписывает её до разбора, поэтому защита,
//! способы и записки мозгу видят одну запись, а [`parse_line`] остаётся строгим.
//!
//! Здесь только записи самих команд, смысл не угадывается. Ответ хозяину («Напиши мне, если…»,
//! «1. Открой Блокнот»), цитата («> press Назад») и строка в кавычках остаются словами: иначе ответ
//! или чужой текст со страницы стал бы шагом. Поэтому русских глаголов, `click` и `google` тут нет.

use std::borrow::Cow;
use std::time::Duration;

use alfred_domain::PlanKey;
use alfred_intent::{AppCatalog, known_host, site_titles, site_url};

use crate::line::{is_speech, split_word, words};
use crate::{MAX_WAIT_SECS, PlanLine, app_for, is_command, parse_line};

/// Чем мозг заканчивает строку: после имени, клавиши и места это лишнее.
const TAIL: [char; 5] = ['.', ';', ',', '!', ':'];

/// Строка плана записью протокола. Непонятая остаётся как была; потерянный шаг называется
/// настоящим словом команды, чтобы мозг узнал верную причину («launch» это `open`).
#[must_use]
pub fn plain_line(line: Box<str>, catalog: &AppCatalog) -> Box<str> {
    match rewritten(&line, catalog) {
        Some(plain) => plain.into(),
        None => line,
    }
}

/// Та же строка записью протокола или `None`, если менять нечего.
fn rewritten(line: &str, catalog: &AppCatalog) -> Option<String> {
    let reads = |l: &str| parse_line(l, catalog) != PlanLine::Unknown;
    let bare = without_marker(line.trim());
    if is_speech(bare) {
        return None;
    }
    let plain = if reads(bare) {
        tidy(bare)
    } else {
        match same_meaning(bare, catalog) {
            Some(meant) if reads(&meant) => meant.into(),
            // Дальше потерянный шаг. С большой буквы это скорее слова хозяину.
            _ if !starts_small(bare) => return None,
            _ if is_command(bare) => bare.into(),
            Some(meant) if is_command(&meant) => meant.into(),
            _ => return None,
        }
    };
    (plain != line).then(|| plain.into_owned())
}

/// С маленькой латинской буквы: так начинаются команды, а слова хозяину нет.
fn starts_small(line: &str) -> bool {
    line.starts_with(|c: char| c.is_ascii_lowercase())
}

/// Строка без знака списка («1. », «- »). Только перед строчным латинским словом: «1. Открой Блокнот»
/// это ответ хозяину, а кавычки и «>» после знака говорят, что строку привели в пример.
fn without_marker(line: &str) -> &str {
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = if number.len() < line.len() {
        number.strip_prefix(['.', ')'])
    } else {
        line.strip_prefix(['-', '*', '•'])
    };
    rest.filter(|r| r.starts_with(char::is_whitespace))
        .map(str::trim_start)
        .filter(|r| starts_small(r))
        .unwrap_or(line)
}

/// Прочитанная строка в одной записи: слово команды строчными, клавиша как в списке. По этим строкам
/// сверяются защита и выученные способы. «press ctrl+b» это клавиша, а не кнопка с таким именем.
fn tidy(line: &str) -> Cow<'_, str> {
    let (word, rest) = split_word(line);
    let is = |w: &str| word.eq_ignore_ascii_case(w);
    if (is("key") || is("press") && rest.contains('+'))
        && let Some(key) = key_line(rest)
    {
        return key.into();
    }
    if !word.contains(|c: char| c.is_ascii_uppercase()) {
        return line.into();
    }
    let mut line = line.to_owned();
    line[..word.len()].make_ascii_lowercase();
    line.into()
}

/// Непрочитанная строка словами протокола; прочитается ли она теперь, проверяет вызвавший. `None`:
/// такой записи не знаем.
fn same_meaning(line: &str, catalog: &AppCatalog) -> Option<String> {
    let (first, mut rest) = split_word(line);
    let mut word = first
        .trim_end_matches(TAIL)
        .to_ascii_lowercase()
        .replace('-', "_");
    if matches!(word.as_str(), "double" | "right")
        && let Some(what) = after(rest, "click")
    {
        word.push_str("_click");
        rest = what;
    }
    let name = bare_name(rest);
    if name.is_empty() {
        return lone_word(first, &word);
    }
    Some(match word.as_str() {
        "open" | "launch" | "start" | "run" => {
            // «open file отчёт.docx»: «file» не часть имени.
            let name = after(name, "file").filter(|n| is_file(n)).unwrap_or(name);
            place(name, "open", is_address(name), catalog).unwrap_or_else(|| format!("open {name}"))
        }
        "switch" => {
            let name = after(name, "to")?;
            place(name, "focus", is_address(name), catalog)
                .unwrap_or_else(|| format!("focus {name}"))
        }
        // Чаще это место в самой программе: «go to line 5». Такого шага нет, и мозг это узнаёт.
        "go" => {
            let name = after(name, "to")?;
            place(name, "focus", is_address(name), catalog)
                .unwrap_or_else(|| format!("go_to {name}"))
        }
        "goto" | "navigate" => {
            let name = after(name, "to").unwrap_or(name);
            let site = is_address(name) || site_titles(name).is_some();
            place(name, "focus", site, catalog).unwrap_or_else(|| format!("go_to {name}"))
        }
        "focus" | "activate" => format!("focus {name}"),
        "close" | "quit" => format!("close {name}"),
        "minimize" | "maximize" => format!("{word} {name}"),
        "window" | "move_window" => window_place(name),
        "move" => {
            let name = after(name, "the").unwrap_or(name);
            window_place(after(name, "window")?)
        }
        "key" | "keys" | "hotkey" | "shortcut" => {
            key_line(name).unwrap_or_else(|| format!("key {name}"))
        }
        "wait" | "sleep" | "pause" => {
            format!("wait {}", whole_seconds(name)?.min(MAX_WAIT_SECS.into()))
        }
        "set" => set_line(rest)?,
        // Точка на снимке: `double click 300 200 shape`.
        "double_click" | "right_click" if crate::picture::is_mouse(&format!("{word} {rest}")) => {
            format!("{word} {rest}")
        }
        // Номер бывает со снимка и с экрана, и это разные кнопки.
        "double_click" if rest.contains(char::is_alphabetic) && !rest.contains('#') => {
            format!("press {rest}")
        }
        "double_click" | "right_click" => format!("{word} {rest}"),
        _ => return None,
    })
}

/// Одно слово на всю строку: «copy», «finish», «back.». С большой буквы это скорее слово хозяину.
fn lone_word(first: &str, word: &str) -> Option<String> {
    if !starts_small(first) {
        return None;
    }
    let shared = alfred_app_commands::builtin().generic();
    match word {
        "done" | "finish" | "finished" => Some("done".to_owned()),
        "screenshot" => Some("look image".to_owned()),
        // Своё слово протокола сильнее: `undo` возвращает настройку или файл, а не правку в окне.
        _ if words().any(|w| w == word) => Some(word.to_owned()),
        _ if shared.is_some_and(|p| p.command(word).is_some()) => Some(format!("cmd {word}")),
        _ => invented(word).then(|| word.to_owned()),
    }
}

/// Остаток после слова `word`, если строка с него начинается.
fn after<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let (first, rest) = split_word(text);
    first.eq_ignore_ascii_case(word).then_some(rest)
}

/// Имя без пояснения («notepad # открыть») и знака в конце. Для текстов, которые печатаются, не годится.
fn bare_name(rest: &str) -> &str {
    let name = match rest.find("# ") {
        Some(at) if at == 0 || rest[..at].ends_with(' ') => &rest[..at],
        _ => rest,
    };
    name.trim_end().trim_end_matches(TAIL).trim_end()
}

/// Программа, файл или сайт с таким именем; `app` это команда для программы. Программа сильнее:
/// «Battle.net» не только адрес. `None`: ничего такого нет.
fn place(name: &str, app: &str, site: bool, catalog: &AppCatalog) -> Option<String> {
    let word = if app_for(app, name, catalog).is_some() {
        app
    } else if app == "open" && is_file(name) {
        "open_file"
    } else if site {
        "site"
    } else {
        return None;
    };
    Some(format!("{word} {name}"))
}

/// Имя документа, снимка или записи. Путь не годится: файлы ищутся по имени.
fn is_file(name: &str) -> bool {
    const KINDS: [&str; 15] = [
        "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pdf", "txt", "csv", "jpg", "jpeg", "png",
        "mp3", "mp4", "zip",
    ];
    !name.contains(['/', '\\'])
        && name.rsplit_once('.').is_some_and(|(stem, kind)| {
            !stem.is_empty() && KINDS.iter().any(|k| kind.eq_ignore_ascii_case(k))
        })
}

/// Адрес сайта. Без `https://` верим известным сайтам и обычным зонам: «README.md», «main.rs» и
/// «node.js» это файлы и названия, хотя такие зоны есть. Имя с большой буквы («Paint.NET»)
/// остаётся программой: о пропавшей хозяин должен услышать, что её нет.
fn is_address(name: &str) -> bool {
    const ZONES: [&str; 10] = [
        "com", "ru", "net", "org", "de", "рф", "info", "eu", "tv", "io",
    ];
    let host = name.split(['/', '?', '#']).next().unwrap_or(name);
    let usual = || {
        let zone = host.rsplit_once('.').map(|(_, zone)| zone);
        zone.is_some_and(|z| ZONES.contains(&z)) && !host.contains(char::is_uppercase)
    };
    let full = name.starts_with("https://") || name.starts_with("http://");
    (full || known_host(host) || usual()) && site_url(name).is_some()
}

/// «to the second monitor» и «second screen» это `window second_screen`.
fn window_place(place: &str) -> String {
    let place = place.to_lowercase().replace("monitor", "screen");
    let words = place.split([' ', '-', '_']);
    let words: Vec<&str> = words.filter(|w| !matches!(*w, "" | "to" | "the")).collect();
    format!("window {}", words.join("_"))
}

/// «Ширина=100» и «Ширина: 100» это поле и текст в нём, «volume to 50%» это настройка.
fn set_line(rest: &str) -> Option<String> {
    let Some(at) = [rest.find('='), rest.find(": ")]
        .into_iter()
        .flatten()
        .min()
    else {
        let setting = rest.replace('%', "");
        let words: Vec<&str> = setting.split_whitespace().filter(|w| *w != "to").collect();
        return Some(format!("set {}", words.join(" ")));
    };
    let (name, text) = (rest[..at].trim(), rest[at + 1..].trim());
    (!name.is_empty() && !text.is_empty()).then(|| format!("set {name} = {text}"))
}

/// Строка для одной клавиши или сочетания: «Ctrl + B», «arrow down». Сохранение и буфер обмена зовутся
/// командами. `None`: такую клавишу послать нельзя.
pub(crate) fn key_line(keys: &str) -> Option<String> {
    let keys = keys
        .to_lowercase()
        .replace("arrow", "")
        .replace("control", "ctrl");
    // Команда раньше клавиши: «вернуть» в разных программах на разных клавишах, `cmd` это знает.
    let together: String = keys.split_whitespace().collect();
    let command = match together.as_str() {
        "ctrl+s" => "save",
        "ctrl+c" => "copy",
        "ctrl+v" => "paste",
        "ctrl+x" => "cut",
        "ctrl+shift+z" => "redo",
        _ => return PlanKey::new(&keys).map(|key| format!("key {}", key.as_str())),
    };
    Some(format!("cmd {command}"))
}

/// «500ms», «0.5», «2 seconds»: целые секунды, вверх. `None`: это не время.
pub(crate) fn whole_seconds(time: &str) -> Option<u64> {
    let number = time.trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace());
    let unit = match time[number.len()..].trim().to_lowercase().as_str() {
        "" | "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "ms" | "msec" | "millisecond" | "milliseconds" => 0.001,
        "m" | "min" | "minute" | "minutes" => 60.0,
        _ => return None,
    };
    let number: f64 = number.replace(',', ".").parse().ok()?;
    let time = Duration::try_from_secs_f64(number * unit).ok()?;
    Some((time.as_secs() + u64::from(time.subsec_nanos() > 0)).max(1))
}

/// С чего ещё, кроме слов протокола, мозг начинает придуманные команды.
pub(crate) const ACTS: [&str; 15] = [
    "launch", "start", "run", "switch", "go", "save", "paste", "cut", "insert", "add", "take",
    "show", "hide", "hold", "mouse",
];

/// Что в них бывает дальше.
const THINGS: [&str; 18] = [
    "to",
    "up",
    "down",
    "left",
    "right",
    "middle",
    "double",
    "triple",
    "all",
    "app",
    "text",
    "image",
    "row",
    "column",
    "cell",
    "slide",
    "screenshot",
    "desktop",
];

/// Есть ли такое слово среди частей команд протокола («open» и «file» из `open_file`).
fn in_protocol(part: &str) -> bool {
    words().any(|w| w.split('_').any(|p| p == part))
}

/// Придуманная команда: `right_click`, `insert_table`. Такой у Альфреда нет, но это шаг, и молча его
/// терять нельзя.
pub(crate) fn invented(word: &str) -> bool {
    let act = |first: &str| in_protocol(first) || ACTS.contains(&first);
    word.contains('_')
        && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        && (word.ends_with("_click") || word.split('_').next().is_some_and(act))
}

/// Слово команды из потерянной строки для журнала: по нему видно, чего мозгу не хватает. Текста,
/// имён и набранного по клавише («key h») здесь нет: части придуманного слова и клавиши берутся из
/// закрытых списков. `None`: строка не команда.
#[must_use]
pub fn lost_word(line: &str) -> Option<Box<str>> {
    let line = line.trim();
    if !is_command(line) {
        return None;
    }
    let (word, rest) = split_word(line);
    let word = word.to_ascii_lowercase();
    if word == "key" {
        let said = lost_keys(rest).map_or(word, |keys| format!("key {keys}"));
        return Some(said.into());
    }
    if words().any(|w| w == word) {
        return Some(word.into());
    }
    let known = |p: &&str| in_protocol(p) || ACTS.contains(p) || THINGS.contains(p);
    let parts: Vec<&str> = word.split('_').take_while(known).collect();
    (!parts.is_empty()).then(|| parts.join("_").into())
}

/// Сочетание, если это оно и есть: «hunter2» мог быть паролем, а одна буква его частью.
fn lost_keys(rest: &str) -> Option<String> {
    let keys = rest.to_lowercase();
    let letter = keys.rsplit('+').next().is_some_and(|k| k.len() == 1);
    let held = keys.split('+').any(|k| matches!(k, "ctrl" | "alt"));
    let one = !keys.contains(char::is_whitespace);
    (one && (!letter || held) && alfred_app_commands::chord_ok(&keys, true)).then_some(keys)
}

#[cfg(test)]
mod tests;
