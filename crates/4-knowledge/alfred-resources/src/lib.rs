//! Команды и горячие клавиши программы из её файла, без запуска программы.
//!
//! У программ на Win32 меню и таблицы ускорителей лежат в ресурсах `.exe` и `.dll` (`RT_MENU`,
//! `RT_ACCELERATOR`), подписи на языке системы в `.mui`. Из них видны функции без кнопки: клавиша
//! в таблице ускорителей есть, а элемента в окне нет. Читается только чужой файл, ничего не
//! запускается и не меняется.
//!
//! Предел честно: ленты Office, XAML-меню `WinUI` и меню, которые программа строит кодом, в
//! ресурсах не лежат. Для программ с пустыми ресурсами есть [`read_install`] (файлы установки),
//! дальше остаётся живая карта окна.

mod accel;
mod install;
mod labels;
mod menu;
mod pe;
mod qm;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

pub use accel::{Accel, parse_accel};
pub use install::read_install;
pub use labels::read_labels;
pub use menu::{Budget, Leaf, parse_menu, parse_menu_in};

/// Тип ресурса меню.
const RT_MENU: u32 = 4;
/// Тип ресурса таблицы ускорителей.
const RT_ACCELERATOR: u32 = 9;

/// Что нашли в файле программы.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Raw {
    /// Пункты меню без вложенных.
    pub menus: Vec<Leaf>,
    /// Записи таблиц ускорителей.
    pub accels: Vec<Accel>,
}

/// Команда программы: пункт меню и все её клавиши.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// Путь в меню «Файл > Создать»; у команды без пункта пусто.
    pub path: String,
    /// Номер команды внутри программы.
    pub id: u32,
    /// Клавиши из таблицы ускорителей: `ctrl+n`.
    pub chords: Vec<String>,
    /// Клавиша, написанная в самом пункте меню после табуляции: `Ctrl+N`.
    pub shown: Option<String>,
}

impl Command {
    /// У команды нет пункта меню: её знает только таблица клавиш.
    #[must_use]
    pub fn keys_only(&self) -> bool {
        self.path.is_empty()
    }
}

/// Объединить пункты меню и клавиши по номеру команды. Сначала команды с пунктом (в порядке
/// меню), затем те, что есть только в таблице клавиш.
#[must_use]
pub fn join(raw: &Raw) -> Vec<Command> {
    let mut chords: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for a in &raw.accels {
        let list = chords.entry(a.id).or_default();
        if !list.contains(&a.chord) {
            list.push(a.chord.clone());
        }
    }
    let mut out: Vec<Command> = Vec::new();
    let mut seen: BTreeSet<(u32, &str)> = BTreeSet::new();
    for leaf in raw.menus.iter().filter(|l| l.id != 0) {
        if !seen.insert((leaf.id, leaf.path.as_str())) {
            continue;
        }
        out.push(Command {
            path: leaf.path.clone(),
            id: leaf.id,
            chords: chords.get(&leaf.id).cloned().unwrap_or_default(),
            shown: leaf.shown.clone(),
        });
    }
    let with_menu: BTreeSet<u32> = out.iter().map(|c| c.id).collect();
    for (id, list) in chords {
        if !with_menu.contains(&id) {
            out.push(Command {
                path: String::new(),
                id,
                chords: list,
                shown: None,
            });
        }
    }
    out
}

/// Меню и клавиши из байтов PE-файла.
#[must_use]
pub fn read_bytes(bytes: &[u8]) -> Raw {
    read_bytes_in(bytes, &mut Budget::default())
}

/// То же с общим пределом на программу и её языковые файлы.
#[must_use]
pub fn read_bytes_in(bytes: &[u8], bud: &mut Budget) -> Raw {
    let mut raw = Raw::default();
    for r in pe::resources_of(bytes, RT_MENU) {
        raw.menus.extend(parse_menu_in(r, bud));
    }
    for r in pe::resources_of(bytes, RT_ACCELERATOR) {
        let take = parse_accel(r);
        let n = take.len().min(bud.items);
        bud.items -= n;
        raw.accels.extend(take.into_iter().take(n));
    }
    raw
}

/// Файлы языковых ресурсов рядом с программой: `<папка>/<язык>/<имя>.mui`.
fn mui_files(exe: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return Vec::new();
    };
    let mut mui = name.to_os_string();
    mui.push(".mui");
    let Ok(langs) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    langs
        .flatten()
        .map(|e| e.path().join(&mui))
        .filter(|p| p.is_file())
        .collect()
}

/// Меню и клавиши программы и её языковых файлов. Файл больше 256 МБ не читается.
///
/// # Errors
/// Сам файл программы не читается.
pub fn read(exe: &Path) -> io::Result<Raw> {
    const MAX: u64 = 256 * 1024 * 1024;
    let load = |p: &Path| -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut buf = Vec::new();
        std::fs::File::open(p)?
            .take(MAX + 1)
            .read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(buf)
    };
    let mut bud = Budget::default();
    let mut raw = read_bytes_in(&load(exe)?, &mut bud);
    // Подписи меню на языке системы лежат в .mui, а клавиши в самой программе.
    for mui in mui_files(exe) {
        if let Ok(bytes) = load(&mui) {
            let extra = read_bytes_in(&bytes, &mut bud);
            raw.menus.extend(extra.menus);
            raw.accels.extend(extra.accels);
        }
    }
    Ok(raw)
}

#[cfg(test)]
mod tests;
