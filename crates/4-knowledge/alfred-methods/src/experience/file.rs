//! Дневник на диске: по строке на дело, только дозапись. Пишут и читают разные процессы.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Deed, Experience, clear, deeds, hints, homework, same_ask};

const FILE: &str = "experience.jsonl";
/// Столько дел помним; старые уходят половиной сразу, чтобы не переписывать файл каждый раз.
const KEEP: usize = 2_000;

/// Дневник дел.
#[derive(Debug, Default)]
pub struct Diary {
    path: Option<PathBuf>,
    /// Файл, каким его видели: длина и время записи.
    seen: Option<(u64, SystemTime)>,
    all: Vec<Experience>,
}

impl Diary {
    /// Только в памяти.
    #[must_use]
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Дневник в папке.
    ///
    /// # Errors
    /// Папка не создалась или файл не прочитался.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut diary = Self {
            path: Some(dir.join(FILE)),
            ..Self::default()
        };
        diary.reload()?;
        Ok(diary)
    }

    /// Записать дело.
    ///
    /// # Errors
    /// Файл не прочитался или не записался: дело останется только в памяти.
    pub fn note(&mut self, one: Experience) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            self.all.push(one);
            return Ok(());
        };
        let _lock = lock(&path)?;
        self.reload()?;
        self.all.push(one);
        if self.all.len() > KEEP {
            self.all.drain(..KEEP / 2);
            self.rewrite(&path)?;
        } else if let Some(last) = self.all.last() {
            let mut bytes = line(last)?;
            // Оборванная прошлая запись не должна склеиться с новой.
            bytes.insert(0, b'\n');
            let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
            file.write_all(&bytes)?;
        }
        self.seen = stamp(&path);
        Ok(())
    }

    /// Хозяин велел забыть: дело с этой просьбой в этой программе или, без неё, весь дневник.
    /// Сколько записей ушло.
    ///
    /// # Errors
    /// Файл не прочитался или не переписался: на диске записи остались.
    pub fn forget(&mut self, deed: Option<(&str, &str)>) -> io::Result<usize> {
        let path = self.path.clone();
        let _lock = path.as_deref().map(lock).transpose()?;
        self.reload()?;
        let before = self.all.len();
        self.all.retain(|e| {
            deed.is_some_and(|(app, request)| e.app != app || !same_ask(&e.ask, request))
        });
        let gone = before - self.all.len();
        if let Some(path) = path.filter(|_| gone > 0) {
            self.rewrite(&path)?;
            self.seen = stamp(&path);
        }
        Ok(gone)
    }

    /// Весь файл заново, целиком или никак.
    fn rewrite(&self, path: &Path) -> io::Result<()> {
        let mut all = Vec::new();
        for e in &self.all {
            all.extend(line(e)?);
        }
        let draft = path.with_extension("tmp");
        let mut file = File::create(&draft)?;
        file.write_all(&all)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&draft, path)
    }

    /// Чему доучиться, самое нужное первым.
    pub fn homework(&mut self, limit: usize) -> Vec<Deed> {
        self.sync();
        homework(&self.all, limit)
    }

    /// Просьбы этой программы, которые стоит потренировать, и когда это было. Просьба, где почти
    /// всё скрыто, задания не даёт.
    pub fn practice(&mut self, app: &str, limit: usize) -> Vec<(String, u64)> {
        self.sync();
        let all = homework(&self.all, usize::MAX).into_iter();
        all.filter(|d| d.last.app == app && clear(&d.last.ask))
            .take(limit)
            .map(|d| (d.last.ask, d.last.at))
            .collect()
    }

    /// Строки мозгу перед просьбой в этой программе, не больше `limit`.
    pub fn hints(&mut self, app: &str, version: &str, request: &str, limit: usize) -> Vec<String> {
        self.sync();
        hints(&self.all, app, version, request, limit)
    }

    /// Все дела, повторы сложены.
    pub fn deeds(&mut self) -> Vec<Deed> {
        self.sync();
        deeds(&self.all)
    }

    /// Не прочиталось: остаётся то, что в памяти.
    fn sync(&mut self) {
        if self.path.as_deref().is_some_and(|p| stamp(p) != self.seen) {
            let _ = self.reload();
        }
    }

    fn reload(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        // Отметка раньше чтения: запись между ними лишь перечитается.
        let now = stamp(path);
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        self.all = bytes
            .split(|b| *b == b'\n')
            .filter_map(|l| serde_json::from_slice(l).ok())
            .collect();
        self.seen = now;
        Ok(())
    }
}

fn line(one: &Experience) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(one)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Пока значение живо, другие процессы ждут.
fn lock(path: &Path) -> io::Result<File> {
    let mut open = OpenOptions::new();
    let file = open.create(true).truncate(false).write(true);
    let file = file.open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}
