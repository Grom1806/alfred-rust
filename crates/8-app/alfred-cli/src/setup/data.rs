//! Папка данных Альфреда: память и долгие дела лежат рядом.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Папка данных Альфреда: `%LOCALAPPDATA%\alfred`, иначе `$XDG_DATA_HOME/alfred`,
/// иначе `~/.local/share/alfred`.
pub(crate) fn data_dir(
    local_app_data: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    let non_empty = |v: Option<OsString>| v.filter(|s| !s.is_empty());
    if let Some(p) = non_empty(local_app_data) {
        return Some(Path::new(&p).join("alfred"));
    }
    if let Some(p) = non_empty(xdg_data_home) {
        return Some(Path::new(&p).join("alfred"));
    }
    non_empty(home).map(|h| Path::new(&h).join(".local/share/alfred"))
}

/// Папка данных по окружению процесса.
pub(crate) fn process_data_dir() -> Option<PathBuf> {
    data_dir(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    )
}

/// Папка хозяина `%USERPROFILE%\Alfred`: в ней лежат разделы плеера («Нашиды», «Коран», «Лекции»).
#[cfg(all(windows, feature = "voice"))]
pub(crate) fn owner_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").filter(|home| !home.is_empty())?;
    Some(Path::new(&home).join("Alfred"))
}

/// Запомненные страницы. Отдельная папка: в банк знаний и в выученное они не попадают. Книга не
/// прочиталась: говорим об этом без её содержимого, хозяин иначе не узнает, почему «запомни» молчит.
pub(crate) fn kept_pages(data: Option<&Path>) -> Option<alfred_turn::PageBook> {
    match alfred_turn::PageBook::open(&data?.join("pages")) {
        Ok(book) => Some(book),
        Err(e) => {
            eprintln!("запомненные страницы не открылись: {:?}", e.kind());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_prefers_localappdata_then_xdg_then_home() {
        let o = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(
            data_dir(o("/l"), o("/x"), o("/h")),
            Some(Path::new("/l").join("alfred"))
        );
        assert_eq!(
            data_dir(None, o("/x"), o("/h")),
            Some(Path::new("/x").join("alfred"))
        );
        assert_eq!(
            data_dir(None, o(""), o("/h")),
            Some(Path::new("/h").join(".local/share/alfred"))
        );
        assert_eq!(data_dir(None, None, None), None);
    }
}
