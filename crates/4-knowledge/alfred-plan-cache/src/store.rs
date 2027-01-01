//! Файл навыков: JSONL, дозапись с fsync и атомарная перезапись.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::SkillError;
use crate::skill::Skill;

/// Имя файла в папке данных.
const FILE: &str = "skills.jsonl";

/// Файл книги.
#[derive(Debug)]
pub(crate) struct Store {
    path: PathBuf,
}

/// По чему видно, что файл сменился: длина и время записи.
pub(crate) type Stamp = Option<(u64, SystemTime)>;

impl Store {
    /// Отметка файла сейчас. `None`: его нет или не узнать.
    pub(crate) fn stamp(&self) -> Stamp {
        let meta = fs::metadata(&self.path).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    }

    /// Замок книги: пока значение живо, другие книги этой папки ждут, в том числе в других
    /// процессах. Сам файл навыков запереть нельзя: перезапись подменяет его новым.
    pub(crate) fn lock(&self) -> io::Result<File> {
        let mut open = OpenOptions::new();
        let lock = open.create(true).truncate(false).write(true);
        let lock = lock.open(self.path.with_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    /// Файл в папке `dir`; папка создаётся.
    pub(crate) fn in_dir(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            path: dir.join(FILE),
        })
    }

    /// Читает все записи; негодные и оборванные строки пропускаются.
    pub(crate) fn load(&self) -> io::Result<Vec<Skill>> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(bytes
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .filter_map(|l| serde_json::from_slice(l).ok())
            .filter(|s: &Skill| !s.unproven())
            .collect())
    }

    /// Дописывает запись и сбрасывает её на диск: после сбоя питания навык не пропадёт.
    pub(crate) fn append(&self, skill: &Skill) -> Result<(), SkillError> {
        let mut line = serde_json::to_vec(skill)?;
        line.push(b'\n');
        // Оборванный хвост прошлой записи не должен склеиться с новой строкой.
        let torn = fs::read(&self.path).is_ok_and(|b| b.last().is_some_and(|&c| c != b'\n'));
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        if torn {
            f.write_all(b"\n")?;
        }
        f.write_all(&line)?;
        f.sync_data()?;
        Ok(())
    }

    /// Атомарная перезапись: временный файл, fsync, переименование поверх.
    pub(crate) fn rewrite(&self, skills: &[Skill]) -> Result<(), SkillError> {
        let tmp = self.path.with_extension("jsonl.tmp");
        let mut buf = Vec::new();
        for s in skills {
            serde_json::to_writer(&mut buf, s)?;
            buf.push(b'\n');
        }
        let mut f = File::create(&tmp)?;
        f.write_all(&buf)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}
