//! Сигналы системы без опроса: повод посмотреть, сбылось ли то, чего ждёт Альфред.

use std::path::PathBuf;

/// О чём сигналить.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Впереди оказалось другое окно.
    pub windows: bool,
    /// У этих процессов закрылось или спряталось окно, или процесс ушёл.
    pub pids: Vec<u32>,
    /// В папке появился, исчез или переименовался файл.
    pub folder: Option<PathBuf>,
    /// Изменился список установленных программ.
    pub installs: bool,
}

/// Установленная программа по записи Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledProgram {
    /// Название, как его пишет установщик. Чужой текст.
    pub name: String,
    /// Когда запись менялась, секунды Unix.
    pub written: i64,
    /// Имя записи, а у приложения Магазина семейство пакета.
    pub id: String,
    /// Издатель; пусто, если не назван.
    pub publisher: String,
    /// Папка программы, если по ней видно, чьё открыто окно.
    pub folder: Option<String>,
    /// Часть Windows, или запись запрещает удалять.
    pub fixed: bool,
}

/// Папка самой программы по записи установщика: `InstallLocation`, а без неё место значка. Корень
/// диска, «Program Files» целиком и папка Windows ничего о программе не говорят.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn own_folder(location: Option<&str>, icon: Option<&str>) -> Option<String> {
    let tidy = |s: &str| {
        s.trim()
            .trim_matches('"')
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let by_icon = || {
        let file = icon?.trim().trim_start_matches('"');
        file.rsplit_once('\\').map(|(folder, _)| tidy(folder))
    };
    let folder = location
        .map(tidy)
        .filter(|f| !f.is_empty())
        .or_else(by_icon)?;
    let deep = folder.split('\\').filter(|p| !p.is_empty()).count() > 2
        || folder.split_once(":\\").is_some_and(|(_, rest)| {
            !rest.is_empty() && !rest.starts_with("program") && !rest.starts_with("users")
        });
    (deep && !folder.contains(":\\windows")).then_some(folder)
}

/// Живое слежение: пока объект жив, сигналы идут.
pub struct Signals {
    #[cfg(windows)]
    _live: crate::sys::Listening,
}

/// Слушать систему. `poke` зовётся в потоке слежения и должна только разбудить получателя.
/// `None` — слежение не началось; вне Windows всегда.
#[must_use]
pub fn listen(wanted: Wanted, poke: impl Fn() + Send + 'static) -> Option<Signals> {
    #[cfg(windows)]
    {
        crate::sys::listen(wanted, poke).map(|live| Signals { _live: live })
    }
    #[cfg(not(windows))]
    {
        let _ = (wanted, poke);
        None
    }
}

/// Живо ли окно и не спрятано ли оно программой. Окно на другом рабочем столе Windows считается
/// живым. Вне Windows всегда нет.
#[must_use]
pub fn window_shown(handle: u64) -> bool {
    #[cfg(windows)]
    {
        crate::sys::is_window(handle) && crate::sys::is_visible(handle)
    }
    #[cfg(not(windows))]
    {
        let _ = handle;
        false
    }
}

/// Приложения Магазина этого пользователя. `None`: Windows список не отдала.
#[must_use]
pub fn store_programs() -> Option<Vec<InstalledProgram>> {
    #[cfg(windows)]
    {
        crate::sys::store_programs()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Открыто ли сейчас окно программы из этой папки. Вне Windows нет.
#[must_use]
pub fn open_from(folder: &str) -> bool {
    #[cfg(windows)]
    {
        let folder = format!("{}\\", folder.to_lowercase());
        let mut windows = Vec::new();
        crate::sys::top_level_windows(&mut windows);
        crate::sys::cloaked_windows(&mut windows);
        windows.iter().any(|w| {
            crate::sys::exe_path(w.pid).is_some_and(|p| p.to_lowercase().starts_with(&folder))
        })
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        false
    }
}

/// Программы из списка установленных. Вне Windows пусто.
#[must_use]
pub fn installed_programs() -> Vec<InstalledProgram> {
    #[cfg(windows)]
    {
        crate::sys::installed()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::own_folder;

    #[test]
    fn the_folder_belongs_to_the_program_alone() {
        for (location, icon, folder) in [
            (
                Some("\"C:\\Program Files\\Acme\\\""),
                None,
                Some("c:\\program files\\acme"),
            ),
            (
                Some(""),
                Some("C:\\Games\\Fun\\fun.exe,0"),
                Some("c:\\games\\fun"),
            ),
            (Some("D:\\Acme"), None, Some("d:\\acme")),
            (Some("C:\\Program Files\\"), None, None),
            (Some("C:\\"), None, None),
            (None, Some("C:\\Windows\\Installer\\{1}\\a.ico"), None),
            (None, None, None),
        ] {
            assert_eq!(
                own_folder(location, icon).as_deref(),
                folder,
                "{location:?}"
            );
        }
    }
}
