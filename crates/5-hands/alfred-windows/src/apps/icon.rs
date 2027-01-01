//! Где лежит значок программы. Здесь только адрес: сам значок рисует чужой код оболочки, поэтому
//! достаёт его лицо, отдельной программой.

use std::path::Path;

use alfred_domain::AppId;

use super::{AppTable, store_name};
use crate::app_index::{AppEntry, Launch};
use crate::catalog;

impl AppTable {
    /// Откуда оболочка возьмёт значок программы: ярлык, сама программа или её имя среди программ
    /// Магазина. `windows` это папка Windows. `None`: такой программы здесь нет.
    #[must_use]
    pub fn icon_of(&self, app: &AppId, windows: Option<&Path>) -> Option<Box<str>> {
        if let Some(entry) = self.entry(app) {
            return address(entry);
        }
        // Встроенной программы в таблице под её именем нет. Магазинная первой: рядом с новым
        // «Блокнотом» в папке Windows остался файл старого, и значок у него прежний.
        let name = app.as_str();
        let file = catalog::launch_command(name)?;
        let of_store = |e: &AppEntry| store_name(e).is_some_and(|n| n.eq_ignore_ascii_case(name));
        if let Some(entry) = self.find(of_store) {
            return address(entry);
        }
        // Ярлыков на сам Проводник в «Пуске» много, и значки у них чужие.
        let own = windows.into_iter();
        let mut own = own.flat_map(|dir| [dir.join("System32").join(file), dir.join(file)]);
        if let Some(path) = own.find(|path| path.is_file()) {
            return path.to_str().map(Box::from);
        }
        let exes = catalog::exes_of(name);
        let of_file = |e: &AppEntry| {
            let hint = e.exe_hint.as_deref();
            hint.is_some_and(|hint| exes.iter().any(|exe| exe.eq_ignore_ascii_case(hint)))
        };
        self.find(of_file).and_then(address)
    }

    fn find(&self, is_it: impl Fn(&AppEntry) -> bool) -> Option<&AppEntry> {
        self.apps.iter().map(|a| &a.entry).find(|e| is_it(e))
    }
}

fn address(entry: &AppEntry) -> Option<Box<str>> {
    match &entry.launch {
        Launch::Shortcut(path) | Launch::Program(path) => path.to_str().map(Box::from),
        Launch::Aumid(id) => Some(format!(r"shell:AppsFolder\{id}").into()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::app_index::AppIndex;

    /// У встроенных программ своей записи в таблице нет, а значок нужен и им.
    #[test]
    fn every_program_knows_where_its_icon_is() {
        let entry = |name: &str, launch, exe: Option<&str>| AppEntry {
            name: name.into(),
            launch,
            exe_hint: exe.map(Into::into),
            also: Vec::new(),
            side: false,
        };
        let link = |name: &str| Launch::Shortcut(format!("C:\\Пуск\\{name}.lnk").into());
        let store = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
        let table = AppTable::from_index(&AppIndex::from_entries(vec![
            entry("Блокнот", Launch::Aumid(store.into()), None),
            entry("Выполнить", link("Выполнить"), Some("explorer.exe")),
            entry("Обзор", link("Обзор"), Some("chrome.exe")),
            entry("Палитра", link("Палитра"), Some("palette.exe")),
        ]));
        let windows = std::env::temp_dir().join(format!("alfred-icons-{}", std::process::id()));
        std::fs::create_dir_all(windows.join("System32")).unwrap();
        for file in ["explorer.exe", "System32/notepad.exe", "System32/calc.exe"] {
            std::fs::write(windows.join(file), "").unwrap();
        }
        let icon = |app: &str| {
            let icon = table.icon_of(&AppId::new(app).unwrap(), Some(&windows));
            icon.map(|from| {
                from.replace(windows.to_str().unwrap(), "")
                    .replace('\\', "/")
            })
        };
        assert_eq!(icon("palitra").unwrap(), "C:/Пуск/Палитра.lnk");
        assert_eq!(icon("chrome").unwrap(), "C:/Пуск/Обзор.lnk");
        assert_eq!(
            icon("notepad").unwrap(),
            format!("shell:AppsFolder/{store}")
        );
        assert_eq!(icon("explorer").unwrap(), "/explorer.exe");
        assert_eq!(icon("calculator").unwrap(), "/System32/calc.exe");
        assert_eq!((icon("telegram"), icon("unknown")), (None, None));
        std::fs::remove_dir_all(&windows).unwrap();
    }
}
