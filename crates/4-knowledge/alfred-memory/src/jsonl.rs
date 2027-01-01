//! Построчные файлы JSONL: чтение, переживающее оборванную строку, дозапись и атомарная перезапись.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Результат чтения файла.
pub(crate) struct Loaded<T> {
    pub(crate) records: Vec<T>,
    /// Строки файла всего, включая негодные.
    pub(crate) lines: usize,
    /// Кончается ли файл переводом строки (иначе последняя строка оборвана).
    pub(crate) clean_end: bool,
}

/// Читает файл; строки, которые не разбираются (в т. ч. оборванная последняя), пропускаются.
pub(crate) fn load<T: DeserializeOwned>(path: &Path) -> io::Result<Loaded<T>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let clean_end = bytes.last().is_none_or(|&b| b == b'\n');
    let mut records = Vec::new();
    let mut lines = 0;
    for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        lines += 1;
        if let Ok(r) = serde_json::from_slice(line) {
            records.push(r);
        }
    }
    Ok(Loaded {
        records,
        lines,
        clean_end,
    })
}

/// Файл для дозаписи.
pub(crate) struct Appender {
    path: PathBuf,
    file: Option<File>,
    /// Нужно ли сначала закрыть оборванную строку переводом.
    fix_newline: bool,
}

impl Appender {
    pub(crate) fn new(path: PathBuf, clean_end: bool) -> Self {
        Self {
            path,
            file: None,
            fix_newline: !clean_end,
        }
    }

    /// Дописывает запись одной строкой; `sync` - fsync (для фактов).
    pub(crate) fn append<T: Serialize>(
        &mut self,
        rec: &T,
        sync: bool,
    ) -> Result<(), crate::MemoryError> {
        let mut line = Vec::new();
        if self.fix_newline {
            line.push(b'\n');
        }
        serde_json::to_writer(&mut line, rec)?;
        line.push(b'\n');
        let file = match &mut self.file {
            Some(f) => f,
            slot => slot.insert(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.path)?,
            ),
        };
        file.write_all(&line)?;
        if sync {
            file.sync_data()?;
        }
        self.fix_newline = false;
        Ok(())
    }

    /// Закрывает дескриптор и после перезаписи файла начинает с чистого конца.
    pub(crate) fn reset(&mut self) {
        self.file = None;
        self.fix_newline = false;
    }
}

/// Атомарная перезапись: временный файл, fsync, переименование поверх.
pub(crate) fn rewrite<T: Serialize>(
    path: &Path,
    records: impl IntoIterator<Item = T>,
) -> Result<(), crate::MemoryError> {
    let tmp = path.with_extension("jsonl.tmp");
    let mut buf = Vec::new();
    for r in records {
        serde_json::to_writer(&mut buf, &r)?;
        buf.push(b'\n');
    }
    let mut f = File::create(&tmp)?;
    f.write_all(&buf)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    Ok(())
}
