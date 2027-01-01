//! Другие имена программы: как она называет себя сама и как зовётся её файл.

use super::names::{is_noise, strip_all, strip_vendor};
use super::{AppEntry, Launch};

/// Длиннее этого описание уже фраза, а не имя.
const MAX_CHARS: usize = 40;

/// Имя файла программы строчными: из ярлыка или из записи `shell:AppsFolder`, где у обычных
/// программ вместо пакета стоит путь к exe.
pub(super) fn exe_of(entry: &AppEntry) -> Option<&str> {
    if let Some(exe) = entry.exe_hint.as_deref() {
        return Some(exe);
    }
    let Launch::Aumid(id) = &entry.launch else {
        return None;
    };
    let (_, file) = id.rsplit_once('\\')?;
    file.get(file.len().checked_sub(4)?..)?
        .eq_ignore_ascii_case(".exe")
        .then_some(file)
}

/// Имена, по которым программу зовут, хотя ярлык подписан иначе. Общие процессы (`is_host`)
/// имён не дают: описание `cmd.exe` не говорит, что запускает ярлык.
pub(crate) fn also_known(entry: &AppEntry, is_host: impl Fn(&str) -> bool) -> Vec<Box<str>> {
    let exe = exe_of(entry);
    if exe.is_some_and(is_host) {
        return Vec::new();
    }
    let mut out: Vec<Box<str>> = Vec::new();
    let mut add = |name: &str| {
        let name = name.trim();
        let chars = name.chars().count();
        let usable = (3..=MAX_CHARS).contains(&chars)
            && name.chars().any(char::is_alphabetic)
            && !name.chars().any(char::is_control)
            && !is_noise(name)
            && !strip_all(name).is_empty();
        if usable && !out.iter().any(|x| **x == *name) {
            out.push(name.into());
        }
    };
    for name in &entry.also {
        add(name);
        add(&strip_vendor(name));
    }
    if let Some(stem) = exe.and_then(|e| e.get(..e.len().checked_sub(4)?)) {
        add(&stem.to_lowercase());
    }
    out
}
