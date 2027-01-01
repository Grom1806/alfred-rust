//! Копирование дерева с уборкой своего начала при срыве.

use super::stat;
use crate::error::FilesError;
use crate::pathutil::fs_path;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Глубина вложенности, глубже которой копирование отказывается идти (защита от циклов).
const MAX_COPY_DEPTH: usize = 64;

/// Что скопировано: по этому списку перенос между дисками убирает исходное, и только его.
#[derive(Debug, Default)]
pub(crate) struct Copied {
    /// Файлы исходника: размер и время изменения сняты до копирования.
    pub(crate) files: Vec<(PathBuf, u64, Option<SystemTime>)>,
    /// Папки исходника, внешние раньше вложенных.
    pub(crate) dirs: Vec<PathBuf>,
    /// Сколько ссылок и устройств пропущено.
    pub(crate) skipped: usize,
}

/// Скопировать `src` в новое место `dst`. Сорвалось на полпути (файл занят, кончилось место): своё
/// начало убирается, иначе рядом осталась бы половина, похожая на целую копию.
pub(crate) fn copy_whole(src: &Path, dst: &Path) -> Result<Copied, FilesError> {
    let mut out = Copied::default();
    let done = copy_tree(src, dst, 0, &mut out);
    let Err(why) = done else {
        return Ok(out);
    };
    let made = |p: &Path| {
        let rel = p.strip_prefix(src).ok()?;
        Some(fs_path(&dst.join(rel)).into_owned())
    };
    for (file, len, _) in &out.files {
        // Другой размер: хозяин успел открыть копию и поправить, она его.
        if let Some(copy) = made(file)
            && fs::symlink_metadata(&copy).is_ok_and(|m| m.is_file() && m.len() == *len)
        {
            let _ = fs::remove_file(copy);
        }
    }
    for dir in out.dirs.iter().rev() {
        let _ = made(dir).map(fs::remove_dir);
    }
    Err(why)
}

/// Скопировать файл на свободное место. Появился там тем временем другой файл: он цел, копии нет.
fn copy_file(src: &Path, dst: &Path, len: u64) -> Result<(), FilesError> {
    #[cfg(windows)]
    crate::sys::copy_new(&fs_path(src), &fs_path(dst))?;
    #[cfg(not(windows))]
    {
        fs::File::create_new(dst).map_err(FilesError::io("copy"))?;
        fs::copy(src, dst).map_err(|e| {
            let _ = fs::remove_file(dst);
            FilesError::io("copy")(e)
        })?;
    }
    // Перенос между дисками убирает исходник, только если копия такой же длины.
    if stat(dst)?.len() != len {
        let _ = fs::remove_file(fs_path(dst));
        return Err(FilesError::Io {
            op: "copy_short",
            kind: std::io::ErrorKind::UnexpectedEof,
        });
    }
    Ok(())
}

/// Рекурсивное копирование. Ссылки пропускаются, чтобы не выйти за пределы копируемого.
fn copy_tree(src: &Path, dst: &Path, depth: usize, out: &mut Copied) -> Result<(), FilesError> {
    if depth > MAX_COPY_DEPTH {
        return Err(FilesError::Io {
            op: "copy_depth",
            kind: std::io::ErrorKind::InvalidInput,
        });
    }
    let meta = stat(src)?;
    if meta.is_dir() {
        fs::create_dir(fs_path(dst)).map_err(FilesError::io("mkdir"))?;
        out.dirs.push(src.to_path_buf());
        for e in fs::read_dir(fs_path(src)).map_err(FilesError::io("read_dir"))? {
            let name = e.map_err(FilesError::io("read_dir"))?.file_name();
            copy_tree(&src.join(&name), &dst.join(&name), depth + 1, out)?;
        }
    } else if meta.is_file() {
        copy_file(src, dst, meta.len())?;
        out.files
            .push((src.to_path_buf(), meta.len(), meta.modified().ok()));
    } else {
        out.skipped += 1;
    }
    Ok(())
}
