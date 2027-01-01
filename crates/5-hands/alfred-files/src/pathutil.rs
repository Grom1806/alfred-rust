//! Работа с путями без обращения к диску (кроме проверки занятости имени).

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::error::FilesError;

/// Предел «безопасной» длины пути Windows без префикса `\\?\`.
const SHORT_LIMIT: usize = 240;
/// Сколько вариантов «(N)» перебирать.
const MAX_SUFFIX: u32 = 9999;

/// Снимает префикс `\\?\` (и `\\?\UNC\`) для сравнения. Вне Windows ничего не делает.
fn strip_verbatim(path: &Path) -> Cow<'_, Path> {
    if !cfg!(windows) {
        return Cow::Borrowed(path);
    }
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(PathBuf::from(format!(r"\\{rest}")))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        Cow::Owned(PathBuf::from(rest))
    } else {
        Cow::Borrowed(path)
    }
}

/// Лексическая нормализация: убирает `.`, сворачивает `..`, снимает `\\?\`.
#[must_use]
pub(crate) fn clean(path: &Path) -> PathBuf {
    let path = strip_verbatim(path);
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            other => out.push(other),
        }
    }
    out.iter().collect()
}

/// Настоящий путь: символьные ссылки, junction и короткие имена 8.3 раскрываются через самый
/// глубокий существующий предок, несуществующий хвост дописывается как есть. Не вышло - просто
/// лексическая нормализация. Нужен защите: лексическая проверка обходится ссылкой в безопасную
/// на вид папку.
#[must_use]
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let p = clean(path);
    let mut tail: Vec<OsString> = Vec::new();
    let mut cur = p.clone();
    loop {
        if let Ok(real) = std::fs::canonicalize(fs_path(&cur)) {
            let mut out = clean(&real);
            out.extend(tail.iter().rev());
            return out;
        }
        match (cur.file_name().map(OsString::from), cur.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                cur = parent.to_owned();
            }
            _ => return p,
        }
    }
}

fn same_component(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Одно ли это имя: большие и малые буквы Windows не различает.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    let mut low = a.chars().flat_map(char::to_lowercase);
    a == b || cfg!(windows) && b.chars().flat_map(char::to_lowercase).eq(&mut low)
}

/// `path` лежит внутри `base` (или равен ему). На Windows без учёта регистра.
/// Оба пути должны быть уже нормализованы [`clean`].
#[must_use]
pub(crate) fn starts_with(path: &Path, base: &Path) -> bool {
    let mut p = path.components();
    for b in base.components() {
        match p.next() {
            Some(c) if same_component(&c, &b) => {}
            _ => return false,
        }
    }
    true
}

/// Корень диска: путь без родителя или только префикс и корень (`C:\`, `/`).
#[must_use]
pub(crate) fn is_root(path: &Path) -> bool {
    path.components()
        .all(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
}

/// Путь для вызовов файловой системы: на Windows длинные абсолютные пути получают `\\?\`.
#[must_use]
pub(crate) fn fs_path(path: &Path) -> Cow<'_, Path> {
    if cfg!(windows) && path.is_absolute() {
        let s = path.to_string_lossy();
        if s.len() > SHORT_LIMIT && !s.starts_with(r"\\?\") {
            let long = s
                .strip_prefix(r"\\")
                .map_or_else(|| format!(r"\\?\{s}"), |unc| format!(r"\\?\UNC\{unc}"));
            return Cow::Owned(PathBuf::from(long));
        }
    }
    Cow::Borrowed(path)
}

fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(fs_path(path)).is_ok()
}

/// Свободное имя в `dir`: `name`, иначе `name (2)`, `name (3)`... Никогда не перезаписывает.
/// У файла суффикс ставится перед расширением, у папки - в конец.
pub(crate) fn unique_in(dir: &Path, name: &str, is_dir: bool) -> Result<PathBuf, FilesError> {
    let first = dir.join(name);
    if !taken(&first) {
        return Ok(first);
    }
    let (stem, ext) = if is_dir {
        (name, None)
    } else {
        let p = Path::new(name);
        match (p.file_stem(), p.extension()) {
            (Some(s), Some(e)) => (
                s.to_str().unwrap_or(name),
                Some(e.to_str().unwrap_or_default()),
            ),
            _ => (name, None),
        }
    };
    for n in 2..=MAX_SUFFIX {
        let mut candidate = OsString::from(format!("{stem} ({n})"));
        if let Some(e) = ext {
            candidate.push(".");
            candidate.push(e);
        }
        let path = dir.join(candidate);
        if !taken(&path) {
            return Ok(path);
        }
    }
    Err(FilesError::Io {
        op: "unique_name",
        kind: std::io::ErrorKind::AlreadyExists,
    })
}

/// Имя из одного компонента: не пустое, без разделителей, не `.`/`..`, без управляющих символов.
pub(crate) fn check_name(name: &str) -> Result<&str, FilesError> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        });
    if bad || name.ends_with(' ') || name.ends_with('.') {
        Err(FilesError::InvalidName)
    } else {
        Ok(name)
    }
}

/// Абсолютный путь для тестов, одинаково записанный на всех системах: `/a/b` остаётся собой
/// на Unix, а на Windows превращается в `C:\a\b` (без диска путь вида `/a` там не абсолютный).
#[cfg(test)]
pub(crate) fn test_abs(unix_like: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("C:{}", unix_like.replace('/', "\\")))
    } else {
        PathBuf::from(unix_like)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_collapses() {
        let a = test_abs;
        assert_eq!(clean(&a("/a/./b/../c")), a("/a/c"));
        assert_eq!(clean(&a("/a/../../b")), a("/b"));
    }

    #[test]
    fn prefix_check() {
        let a = test_abs;
        assert!(starts_with(&a("/a/b/c"), &a("/a/b")));
        assert!(!starts_with(&a("/a/bc"), &a("/a/b")));
        assert!(starts_with(&a("/a"), &a("/a")));
    }

    #[test]
    fn roots() {
        assert!(is_root(&test_abs("/")));
        assert!(!is_root(&test_abs("/a")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_compare_without_case_and_verbatim_prefix() {
        assert!(starts_with(
            &clean(Path::new(r"c:\windows\system32\cmd.exe")),
            &clean(Path::new(r"C:\Windows"))
        ));
        assert_eq!(
            clean(Path::new(r"\\?\C:\Users\x\..\y")),
            PathBuf::from(r"C:\Users\y")
        );
        assert!(is_root(Path::new(r"C:\")));
        assert!(!starts_with(
            Path::new(r"C:\Windows2\a"),
            Path::new(r"C:\Windows")
        ));
    }

    #[test]
    fn names() {
        assert!(check_name("отчёт.docx").is_ok());
        assert!(check_name("a/b").is_err());
        assert!(check_name("..").is_err());
        assert!(check_name("").is_err());
        assert!(check_name("x*").is_err());
    }
}
