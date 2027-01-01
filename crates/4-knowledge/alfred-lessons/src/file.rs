//! Файлы опыта: строка JSON на запись, замена целиком через временный файл.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Файл больше этого не читается.
const MAX_BYTES: u64 = 1024 * 1024;

/// Папка файла: там же лежит банк знаний.
pub(crate) fn dir_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("."))
}

/// Записи файла; нет файла: пусто, испорченная строка пропускается.
pub(crate) fn read_lines<T: DeserializeOwned>(path: &Path) -> io::Result<Vec<T>> {
    let text = match fs::metadata(path) {
        Ok(m) if m.len() <= MAX_BYTES => fs::read_to_string(path)?,
        Ok(_) => return Err(io::ErrorKind::FileTooLarge.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

/// Заменить файл записями: обрыв питания оставит либо старый файл, либо новый.
pub(crate) fn write_lines<T: Serialize>(
    path: &Path,
    records: impl IntoIterator<Item = T>,
) -> io::Result<()> {
    let mut buf = Vec::new();
    for r in records {
        serde_json::to_writer(&mut buf, &r)?;
        buf.push(b'\n');
    }
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(&buf)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}
