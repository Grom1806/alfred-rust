//! Отказ на уроке с причиной: мозг должен понять, что именно нельзя и чем это заменить, иначе он
//! повторяет то же самое.

use alfred_domain::kept_out;

use super::{away, leaves, may_run};

/// Команды без имени, которые трогают только сам лист.
const SHEET_COMMANDS: [&str; 3] = ["select_all", "undo", "redo"];

/// Команда листа, которой не нужна подпись.
pub(super) fn sheet_command(id: &str) -> bool {
    SHEET_COMMANDS.contains(&id.trim())
}

/// Строка без лишнего названия своей же программы: `press Ок @ npp`, `cmd npp select_all`. Урок и
/// так идёт только в ней. Чужое название остаётся, и такую строку урок не пустит.
#[must_use]
pub fn homely(line: &str, app: &str) -> String {
    let line = line.trim();
    let same = |name: &str| name.trim().to_lowercase() == app.to_lowercase();
    if line.starts_with("type ") {
        return line.to_owned();
    }
    if let Some((head, name)) = line.rsplit_once(" @ ")
        && same(name)
    {
        return head.trim_end().to_owned();
    }
    if let Some(rest) = line.strip_prefix("cmd ")
        && let Some((name, id)) = rest.trim().split_once(' ')
        && same(name)
    {
        return format!("cmd {}", id.trim());
    }
    line.to_owned()
}

/// Почему урок не пустит эту строку и что можно вместо неё. `None`: пустит.
#[must_use]
pub fn refusal(line: &str) -> Option<String> {
    let line = line.trim();
    if may_run(line) {
        return None;
    }
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let why = match verb {
        "press" | "menu" | "select" | "toggle" | "expand" | "collapse" | "set" => {
            if rest.contains(" @ ") {
                "only the program of this sheet is used, leave out `@`"
            } else if rest.contains('#') {
                "no such number on the screen now, write the visible name"
            } else if away(rest) && !kept_out(rest) {
                "it leads to files, the clipboard, the network, plugins, settings or other programs; \
                 find a command that works on the sheet itself"
            } else {
                "it may delete, replace, save, print, install or send something; find a command that \
                 only changes the text or objects of the sheet"
            }
        }
        "key" if leaves(rest) => {
            "this key leaves the sheet or uses the clipboard; use `menu`, `press` or another key"
        }
        "cmd" => {
            "here only `cmd select_all`, `cmd undo` and `cmd redo`; use `menu`, `press` or `key`"
        }
        "type" | "key" | "drag" => "not on the practice sheet",
        _ => {
            "not a command for the sheet; write only press, menu, select, toggle, expand, set, type, \
             key, `cmd select_all`, `look`, `look image`, say, done"
        }
    };
    Some(format!("`{line}`: {why}"))
}
