//! Журнал банка: первая строка называет версию формата и поколение файла, дальше по строке на
//! изменение. Последняя строка о ключе главная, строка без тела убирает знание.
//!
//! Писать могут несколько Альфредов сразу: запись идёт под замком соседнего файла, а чужие строки
//! дочитываются с места, где остановились. Перезапись начисто меняет поколение, и остальные
//! читают файл заново.

use std::borrow::Borrow;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Версия формата. Более новую не трогаем: старая сборка испортила бы её.
const FORMAT: u32 = 1;
/// Больше этого файл не читается.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Дольше этого чужую запись не ждём: остановленный процесс держал бы замок вечно.
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_POLL: Duration = Duration::from_millis(2);

#[derive(Serialize, Deserialize)]
struct Head {
    bank: u32,
    #[serde(default)]
    generation: u64,
}

/// Строка журнала.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Line {
    #[serde(rename = "s")]
    pub(crate) shelf: Box<str>,
    #[serde(rename = "k")]
    pub(crate) key: Box<str>,
    #[serde(rename = "a", default, skip_serializing_if = "str::is_empty")]
    pub(crate) app: Box<str>,
    #[serde(rename = "v", default, skip_serializing_if = "str::is_empty")]
    pub(crate) version: Box<str>,
    #[serde(rename = "w", default, skip_serializing_if = "str::is_empty")]
    pub(crate) words: Box<str>,
    /// Нет тела: знание убрано.
    #[serde(rename = "b", default, skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<Box<RawValue>>,
}

impl Line {
    /// Строка без программы и слов.
    pub(crate) fn bare(shelf: &str, key: &str, body: Option<Box<RawValue>>) -> Self {
        Self {
            shelf: shelf.into(),
            key: key.into(),
            app: Box::default(),
            version: Box::default(),
            words: Box::default(),
            body,
        }
    }
}

/// Что изменилось в файле с прошлого взгляда.
pub(crate) enum News {
    /// Ничего.
    Same,
    /// Новые строки в конце.
    More(Vec<Line>),
    /// Файл другой: всё прежнее забыть.
    Fresh(Vec<Line>),
}

/// Файл журнала.
#[derive(Debug)]
pub(crate) struct Log {
    path: PathBuf,
    generation: Option<u64>,
    /// Прочитано до этого места, всегда конец целой строки.
    at: u64,
    seen: Option<(u64, SystemTime)>,
}

impl Log {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            generation: None,
            at: 0,
            seen: None,
        }
    }

    /// Замок записи в журнал `path`: держится, пока жив файл.
    pub(crate) fn lock(path: &Path) -> io::Result<File> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        let until = Instant::now() + LOCK_WAIT;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::TimedOut.into()),
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    /// Дочитать новое. Без изменений стоит одного вопроса о размере файла.
    pub(crate) fn news(&mut self) -> io::Result<News> {
        let meta = match fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.seen = None;
                return Ok(if self.generation.take().is_some() {
                    self.at = 0;
                    News::Fresh(Vec::new())
                } else {
                    News::Same
                });
            }
            Err(e) => return Err(e),
        };
        let stamp = (meta.len(), meta.modified()?);
        if self.seen == Some(stamp) {
            return Ok(News::Same);
        }
        if meta.len() > MAX_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut file = File::open(&self.path)?;
        let (generation, body_at) = head(&mut file)?;
        let fresh = self.generation != Some(generation) || meta.len() < self.at;
        let from = if fresh { body_at } else { self.at };
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // Недописанную строку оставляем: её дочитаем, когда она закончится.
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let lines = parsed(&bytes[..whole]).collect();
        self.generation = Some(generation);
        self.at = from + whole as u64;
        self.seen = Some(stamp);
        Ok(if fresh {
            News::Fresh(lines)
        } else {
            News::More(lines)
        })
    }

    /// Дописать строки. Звать под замком и после [`Self::news`].
    pub(crate) fn append(&self, lines: &[Line], sync: bool) -> io::Result<()> {
        // Первый файл появляется сразу целым: другой Альфред не застанет его без первой строки.
        if self.generation.is_none() {
            return self.rewrite(lines.iter());
        }
        let mut buf = Vec::new();
        for line in lines {
            write_line(&mut buf, line)?;
        }
        if self.at + buf.len() as u64 > MAX_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut file = OpenOptions::new().append(true).open(&self.path)?;
        file.write_all(&buf)?;
        if sync {
            file.sync_data()?;
        }
        Ok(())
    }

    /// Закончить строку, оборванную сбоем питания: под замком никто не пишет, значит хвост ничей.
    /// Звать под замком и после [`Self::news`]; `true` — журнал надо дочитать.
    pub(crate) fn close_tail(&self) -> io::Result<bool> {
        if self.generation.is_none() || self.seen.is_none_or(|(len, _)| len <= self.at) {
            return Ok(false);
        }
        let mut file = OpenOptions::new().append(true).open(&self.path)?;
        file.write_all(b"\n")?;
        Ok(true)
    }

    /// Спасти файл с испорченной первой строкой: сам он остаётся рядом под именем `bank.bad`, а
    /// всё, что в нём разбирается, переписывается начисто. Звать под замком.
    pub(crate) fn salvage(&self) -> io::Result<()> {
        let mut bytes = Vec::new();
        File::open(&self.path)?
            .take(MAX_BYTES)
            .read_to_end(&mut bytes)?;
        fs::copy(&self.path, self.path.with_extension("bad"))?;
        let lines: Vec<Line> = parsed(&bytes).collect();
        self.rewrite(lines.iter())
    }

    /// Прочитано байт.
    pub(crate) const fn size(&self) -> u64 {
        self.at
    }

    /// Переписать начисто: только живые строки, через временный файл. Звать под замком.
    pub(crate) fn rewrite<L: Borrow<Line>>(
        &self,
        lines: impl Iterator<Item = L>,
    ) -> io::Result<()> {
        let mut buf = Vec::new();
        write_line(&mut buf, &new_head(self.generation.unwrap_or(0)))?;
        for line in lines {
            write_line(&mut buf, line.borrow())?;
        }
        if buf.len() as u64 > MAX_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let tmp = self.path.with_extension("tmp");
        let mut file = File::create(&tmp)?;
        file.write_all(&buf)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &self.path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// Первая строка нового файла. Поколение берётся от часов: файл, удалённый и созданный заново,
/// не должен сойти за прежний.
fn new_head(last: u64) -> Head {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(0));
    Head {
        bank: FORMAT,
        generation: now.max(last.saturating_add(1)),
    }
}

/// Записи из байтов по строкам; то, что не разбирается, пропускается.
pub(crate) fn parsed<T: DeserializeOwned>(bytes: &[u8]) -> impl Iterator<Item = T> {
    bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .filter_map(|l| serde_json::from_slice(l).ok())
}

fn write_line(buf: &mut Vec<u8>, line: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *buf, line)?;
    buf.push(b'\n');
    Ok(())
}

/// Поколение файла и место, где кончается первая строка.
fn head(file: &mut File) -> io::Result<(u64, u64)> {
    let mut start = [0; 128];
    let mut got = 0;
    while got < start.len() {
        match file.read(&mut start[got..])? {
            0 => break,
            n => got += n,
        }
    }
    let end = start[..got]
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(io::ErrorKind::InvalidData)?;
    let head: Head =
        serde_json::from_slice(&start[..end]).map_err(|_| io::ErrorKind::InvalidData)?;
    if head.bank != FORMAT {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((head.generation, end as u64 + 1))
}
