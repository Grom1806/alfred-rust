//! Меню и клавиши из файлов установки: для программ с пустыми ресурсами (Electron, Qt).
//!
//! Только чтение, ничего не запускается. Три источника: шаблоны меню Electron в `resources/app.asar`
//! или `resources/app`, файлы Qt `.ui` и таблицы клавиш в справке программы. Подписи чужие: что из
//! них брать, решает тот, кто просил (как и для ресурсов самой программы).
//!
//! Предел честно: что собрано в двоичный вид (XAML в новом Paint, меню, которое код строит без
//! строковых подписей), отсюда не видно; переводы Qt `.qm` читает [`crate::read_labels`].

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{Accel, Leaf, Raw};

/// Один файл больше этого не читается.
const MAX_FILE: u64 = 8 * 1024 * 1024;
/// Всего байт за одно знакомство.
const MAX_TOTAL: u64 = 32 * 1024 * 1024;
/// Заголовок архива больше этого не наш.
const MAX_HEADER: u32 = 16 * 1024 * 1024;
/// Файлов за одно знакомство.
const MAX_FILES: usize = 2000;
/// Мест со словом `accelerator` за одно знакомство: в настоящем меню их сотни.
const MAX_MATCHES: usize = 5000;
/// Дольше скрипты не разбираем: знакомство идёт, пока программа уже впереди.
const SCRIPT_TIME: Duration = Duration::from_secs(1);
/// Команд из всех источников.
const MAX_PAIRS: usize = 2000;
/// Подпись длиннее этого не команда.
const MAX_LABEL: usize = 80;
/// Дальше объект меню от своей клавиши не ищем.
const REACH: usize = 600;
/// Глубина папок.
const DEPTH: usize = 4;
/// Папки справки.
const HELP_DIRS: [&str; 5] = ["help", "doc", "docs", "documentation", "manual"];
/// Файл вне папки справки берётся, только если имя говорит о клавишах.
const KEY_NAMES: [&str; 4] = ["shortcut", "hotkey", "keyboard", "keybind"];
/// Языки справки по убыванию желанности.
const LANGS: [&str; 3] = ["ru", "en", "de"];

/// Найденные команды: сначала из самой программы, потом из справки.
#[derive(Default)]
struct Found {
    pairs: Vec<(String, String)>,
    seen: BTreeSet<(String, String)>,
    chords: BTreeSet<String>,
    bytes: u64,
    files: usize,
    matches: usize,
    /// Когда кончается время на разбор скриптов; ставится с первым скриптом.
    until: Option<Instant>,
}

impl Found {
    fn push(&mut self, label: &str, chord: &str) {
        let label = clean(label);
        let Some(chord) = chord_of(chord) else {
            return;
        };
        // U+FFFD: файл не в UTF-8, подпись испорчена.
        if label.contains('\u{FFFD}')
            || label.is_empty()
            || label.chars().count() > MAX_LABEL
            || self.pairs.len() >= MAX_PAIRS
        {
            return;
        }
        if self.seen.insert((label.to_lowercase(), chord.clone())) {
            self.pairs.push((label, chord));
        }
    }

    /// Можно ли прочитать ещё `size` байт; да — они засчитаны.
    fn take(&mut self, size: u64) -> bool {
        let fits = size <= MAX_FILE && self.bytes + size <= MAX_TOTAL && self.files < MAX_FILES;
        if fits {
            self.bytes += size;
            self.files += 1;
        }
        fits
    }

    fn load(&mut self, path: &Path) -> Option<String> {
        let size = fs::metadata(path).ok()?.len();
        if !self.take(size) {
            return None;
        }
        Some(String::from_utf8_lossy(&read_limited(path)?).into_owned())
    }
}

/// Файл не длиннее [`MAX_FILE`]. Размер на диске мог измениться после замера, поэтому предел
/// стоит и на самом чтении.
pub(crate) fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MAX_FILE + 1).read_to_end(&mut body).ok()?;
    (body.len() as u64 <= MAX_FILE).then_some(body)
}

/// Меню и клавиши из папки установки программы `exe`. Нечего читать — пусто.
#[must_use]
pub fn read_install(exe: &Path) -> Raw {
    let Some(dir) = exe.parent() else {
        return Raw::default();
    };
    let mut found = Found::default();
    let resources = dir.join("resources");
    asar(&resources.join("app.asar"), &mut found);
    for path in files(&resources.join("app")) {
        if is_script(&path)
            && let Some(text) = found.load(&path)
        {
            script(&text, &mut found);
        }
    }
    let (ui, help) = documents(dir);
    for path in ui {
        if let Some(text) = found.load(&path) {
            qt_ui(&text, &mut found);
        }
    }
    // Клавиша, уже названная самой программой, из справки не берётся: справка бывает старой.
    found.chords = found.pairs.iter().map(|(_, c)| c.clone()).collect();
    for path in help {
        if let Some(text) = found.load(&path) {
            manual(&text, &mut found);
        }
    }
    let mut raw = Raw::default();
    for (id, (label, chord)) in (1u32..).zip(found.pairs) {
        raw.menus.push(Leaf {
            path: label,
            id,
            shown: None,
        });
        raw.accels.push(Accel { id, chord });
    }
    raw
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn is_script(path: &Path) -> bool {
    matches!(extension(path).as_str(), "js" | "mjs" | "cjs")
        && !path.components().any(|c| c.as_os_str() == "node_modules")
}

/// Содержимое папки без переходов по ссылкам: (файлы, папки), по алфавиту.
pub(crate) fn list(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(t) if t.is_file() => files.push(entry.path()),
            Ok(t) if t.is_dir() => dirs.push(entry.path()),
            _ => {}
        }
    }
    files.sort();
    dirs.sort();
    (files, dirs)
}

/// Все файлы под `root`, не глубже [`DEPTH`] и не больше [`MAX_FILES`].
fn files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut queue = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = queue.pop() {
        let (mut here, dirs) = list(&dir);
        out.append(&mut here);
        if depth < DEPTH && out.len() < MAX_FILES {
            queue.extend(
                dirs.into_iter()
                    .filter(|d| !d.ends_with("node_modules"))
                    .map(|d| (d, depth + 1)),
            );
        }
    }
    out.truncate(MAX_FILES);
    out
}

pub(crate) fn name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

/// Файлы Qt `.ui` и страницы справки в папке установки.
fn documents(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut ui, mut help) = (Vec::new(), Vec::new());
    let page = |p: &Path| matches!(extension(p).as_str(), "html" | "htm" | "txt" | "md");
    let (top, dirs) = list(dir);
    for path in top {
        if extension(&path) == "ui" {
            ui.push(path);
        } else if page(&path) && KEY_NAMES.iter().any(|k| name(&path).contains(k)) {
            help.push(path);
        }
    }
    for sub in dirs {
        if HELP_DIRS.contains(&name(&sub).as_str()) {
            help.extend(files(&one_language(&sub)).into_iter().filter(|p| page(p)));
        } else if name(&sub) == "ui" {
            ui.extend(files(&sub).into_iter().filter(|p| extension(p) == "ui"));
        }
    }
    (ui, help)
}

/// Если справка разложена по языкам, читается один: иначе у каждой клавиши было бы по подписи на
/// язык, и все они считались бы спорными.
fn one_language(help: &Path) -> PathBuf {
    let (_, dirs) = list(help);
    LANGS
        .iter()
        .find_map(|lang| {
            dirs.iter().find(|d| {
                let n = name(d);
                n == *lang
                    || n.starts_with(&format!("{lang}-"))
                    || n.starts_with(&format!("{lang}_"))
            })
        })
        .map_or_else(|| help.to_path_buf(), Clone::clone)
}

/// Скрипты из архива `app.asar`: заголовок JSON говорит, где лежит каждый файл.
fn asar(path: &Path, found: &mut Found) {
    let Ok(mut file) = File::open(path) else {
        return;
    };
    let mut head = [0; 16];
    if file.read_exact(&mut head).is_err() {
        return;
    }
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (pickle, json) = (word(4), word(12));
    if word(0) != 4 || json > MAX_HEADER || json > pickle {
        return;
    }
    let mut header = vec![0; json as usize];
    if file.read_exact(&mut header).is_err() {
        return;
    }
    let Ok(tree) = serde_json::from_slice::<Value>(&header) else {
        return;
    };
    let mut queue = vec![&tree];
    while let Some(node) = queue.pop() {
        for (name, entry) in node
            .get("files")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if entry.get("files").is_some() {
                if name != "node_modules" {
                    queue.push(entry);
                }
                continue;
            }
            let size = entry.get("size").and_then(Value::as_u64);
            let offset = entry
                .get("offset")
                .and_then(Value::as_str)
                .and_then(|o| o.parse::<u64>().ok());
            let (Some(size), Some(offset)) = (size, offset) else {
                continue;
            };
            let at = offset.saturating_add(8 + u64::from(pickle));
            if !is_script(Path::new(name)) || !found.take(size) {
                continue;
            }
            let mut body = Vec::new();
            if file.seek(SeekFrom::Start(at)).is_ok()
                && (&mut file).take(size).read_to_end(&mut body).is_ok()
            {
                script(&String::from_utf8_lossy(&body), found);
            }
        }
    }
}

/// Объекты `{label: "…", accelerator: "…"}` в тексте скрипта, в том числе сжатого. Ищем от слова
/// `accelerator` к открывающей скобке его объекта: ошибка разбора не уходит дальше этого объекта.
fn script(text: &str, found: &mut Found) {
    let bytes = text.as_bytes();
    let mut done = 0;
    let until = *found
        .until
        .get_or_insert_with(|| Instant::now() + SCRIPT_TIME);
    for (at, _) in text.match_indices("accelerator") {
        found.matches += 1;
        if found.matches > MAX_MATCHES || Instant::now() > until {
            break;
        }
        if at < done {
            continue;
        }
        let Some(open) = opening(bytes, at) else {
            continue;
        };
        let (label, accel, end) = object(bytes, open);
        done = end;
        if let (Some(label), Some(accel)) = (label, accel) {
            found.push(&label, &accel);
        }
    }
}

/// Ближайшая незакрытая `{` перед `at`.
fn opening(bytes: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0;
    for i in (at.saturating_sub(REACH)..at).rev() {
        match bytes[i] {
            b'}' => depth += 1,
            b'{' if depth == 0 => return Some(i),
            b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Подпись и клавиша объекта, открытого в `open`, и место, где разбор остановился.
fn object(bytes: &[u8], open: usize) -> (Option<String>, Option<String>, usize) {
    let (mut label, mut accel) = (None, None);
    let (mut depth, mut i) = (0, open);
    let end = bytes.len().min(open + REACH * 2);
    let mut word: &[u8] = &[];
    let mut key: &[u8] = &[];
    while i < end {
        let b = bytes[i];
        match b {
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b'"' | b'\'' | b'`' => {
                let (text, next) = quoted(bytes, i);
                // Строка сразу после `ключ:` это значение; иначе это ключ в кавычках.
                match key {
                    b"label" if depth == 1 => label = Some(text),
                    b"accelerator" if depth == 1 => accel = Some(text),
                    _ => word = &bytes[i + 1..next.saturating_sub(1).max(i + 1)],
                }
                key = &[];
                i = next;
                continue;
            }
            b':' => key = std::mem::take(&mut word),
            _ if b.is_ascii_alphanumeric() || b == b'_' => {
                let from = i;
                while i < end && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                word = &bytes[from..i];
                key = &[];
                continue;
            }
            _ if b.is_ascii_whitespace() => {}
            _ => key = &[],
        }
        i += 1;
    }
    (label, accel, i)
}

/// Строка в кавычках с позиции `at`: текст и место после закрывающей кавычки.
fn quoted(bytes: &[u8], at: usize) -> (String, usize) {
    let quote = bytes[at];
    let mut out = Vec::new();
    let mut i = at + 1;
    while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' && out.len() < 256 {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let code = (bytes[i + 1] == b'u')
                .then(|| bytes.get(i + 2..i + 6))
                .flatten()
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .and_then(char::from_u32);
            if let Some(c) = code {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                i += 6;
                continue;
            }
            i += 1;
        }
        out.push(bytes[i]);
        i += 1;
    }
    (String::from_utf8_lossy(&out).into_owned(), i + 1)
}

/// Действия из файла Qt `.ui`: свойства `text` и `shortcut`.
fn qt_ui(text: &str, found: &mut Found) {
    for action in text.split("<action ").skip(1) {
        let action = action.split("</action>").next().unwrap_or_default();
        let property = |name: &str| {
            let from = action.split_once(&format!("<property name=\"{name}\">"))?.1;
            let value = from.split_once("<string>")?.1.split_once("</string>")?.0;
            Some(unescape(value))
        };
        if let (Some(label), Some(chord)) = (property("text"), property("shortcut")) {
            found.push(&label, &chord);
        }
    }
}

/// Строки таблиц клавиш: в HTML, в таблице Markdown или «Ctrl+N — Создать».
fn manual(text: &str, found: &mut Found) {
    if text.contains("</tr>") || text.contains("</TR>") {
        for row in text.split("</tr>").flat_map(|r| r.split("</TR>")) {
            let cells: Vec<String> = row
                .split("</t")
                .map(|c| {
                    // Начало куска это хвост прошлого закрывающего тега.
                    let c = c
                        .strip_prefix(['d', 'h', 'D', 'H'])
                        .map_or(c, |c| c.strip_prefix('>').unwrap_or(c));
                    unescape(&untag(c))
                })
                .collect();
            line(&cells.iter().map(String::as_str).collect::<Vec<_>>(), found);
        }
        return;
    }
    for row in text.lines() {
        let row = unescape(&untag(row));
        let parts: Vec<&str> = ["|", "\t", " — ", " – ", " - ", ": "]
            .iter()
            .find(|sep| row.contains(**sep))
            .map_or_default(|sep| row.split(sep).collect());
        line(&parts, found);
    }
}

/// Строка таблицы: ровно одна ячейка целиком клавиша, подпись — первая из остальных.
fn line(cells: &[&str], found: &mut Found) {
    let cells: Vec<&str> = cells
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .collect();
    // Только «клавиша и подпись»: в широких таблицах не угадать, какой столбец про команду.
    if cells.len() != 2 {
        return;
    }
    let mut chords = cells.iter().filter_map(|c| chord_of(c));
    let (Some(chord), None) = (chords.next(), chords.next()) else {
        return;
    };
    if found.chords.contains(&chord) {
        return;
    }
    if let Some(label) = cells.iter().find(|c| chord_of(c).is_none())
        && label.split_whitespace().count() <= 8
    {
        found.push(label, &chord);
    }
}

fn untag(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn unescape(text: &str) -> String {
    [
        ("&nbsp;", " "),
        ("&plus;", "+"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(text.to_owned(), |t, (from, to)| t.replace(from, to))
}

/// Подпись без `&`, многоточия и лишних пробелов.
pub(crate) fn clean(label: &str) -> String {
    let label: String = label
        .replace("&&", "\u{1}")
        .replace('&', "")
        .replace('\u{1}', "&");
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    label.trim_end_matches(['.', '…', ':']).trim().to_owned()
}

/// Сочетание в нашей записи (`ctrl+shift+s`). `None`: не клавиша, клавиша без Ctrl и Alt (кроме
/// F1–F24) или клавиша, которой на этой системе нет.
fn chord_of(text: &str) -> Option<String> {
    let (mut ctrl, mut shift, mut alt) = (false, false, false);
    let mut key = None;
    for part in text.trim().split('+') {
        let part = part.trim().to_lowercase();
        if key.is_some() {
            return None;
        }
        match part.as_str() {
            "ctrl" | "control" | "strg" | "cmdorctrl" | "commandorcontrol" => ctrl = true,
            "shift" | "umschalt" => shift = true,
            "alt" | "option" => alt = true,
            other => key = Some(key_of(other)?),
        }
    }
    let key = key?;
    let function = key.len() > 1 && key.starts_with('f');
    if !(ctrl || alt || function) {
        return None;
    }
    let mut out = String::new();
    for (on, name) in [(ctrl, "ctrl+"), (shift, "shift+"), (alt, "alt+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&key);
    Some(out)
}

fn key_of(name: &str) -> Option<String> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(name.to_owned());
    }
    if name
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
    {
        return Some(name.to_owned());
    }
    let known = match name {
        "enter" | "return" => "enter",
        "esc" | "escape" => "escape",
        "del" | "delete" | "entf" => "delete",
        "tab" => "tab",
        "space" => "space",
        "backspace" => "backspace",
        "insert" => "insert",
        "home" => "home",
        "end" => "end",
        "pageup" => "pageup",
        "pagedown" => "pagedown",
        "left" => "left",
        "up" => "up",
        "right" => "right",
        "down" => "down",
        "," => "comma",
        "." => "period",
        "-" => "minus",
        "=" => "equal",
        "/" => "slash",
        "\\" => "backslash",
        "`" => "backtick",
        "[" => "bracketleft",
        "]" => "bracketright",
        ";" => "semicolon",
        "'" => "quote",
        _ => return None,
    };
    Some(known.to_owned())
}

#[cfg(test)]
mod tests;
