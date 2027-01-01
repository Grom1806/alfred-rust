//! Запись хода дела по шагам и проигрывание без ПК.
//!
//! Что видел мозг, что ответил, что сделано и сколько заняло: так ошибку, пойманную на компьютере
//! хозяина, можно повторить на любом другом, прогнав новый код по записанным ответам, пока ход не
//! разойдётся с записью ([`Replayer`]).
//!
//! Личное под защитой:
//! - уровень по умолчанию [`Level::Off`]; [`Level::Counts`] пишет только счёт (хэш, длины, вид
//!   действия, время), без текстов; полная запись [`Level::Full`] включается отдельно, и то лишь для
//!   проверочных прогонов;
//! - шаг с пометкой «личное окно» пишется как счёт даже при полной записи;
//! - файлы только в папке, которую назвал вызывающий (на ПК хозяина), старые стираются сами по
//!   возрасту и по общему месту, у одной записи свой предел.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Сколько и чего писать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Ничего.
    #[default]
    Off,
    /// Только счёт: хэш, длины, вид действия, время.
    Counts,
    /// Ещё и тексты. Только для проверочных прогонов.
    Full,
}

/// Пределы места и срока.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Размер одной записи, байт.
    pub run_bytes: u64,
    /// Размер всех записей в папке, байт.
    pub dir_bytes: u64,
    /// Возраст, после которого запись стирается, секунд.
    pub max_age_secs: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            run_bytes: 1024 * 1024,
            dir_bytes: 32 * 1024 * 1024,
            max_age_secs: 7 * 24 * 3600,
        }
    }
}

/// Тексты длиннее этого обрезаются.
const MAX_TEXT: usize = 4000;
/// Записей в проигрыше не больше этого.
const MAX_STEPS: usize = 20_000;
/// Файл больше этого не читается при проигрыше.
const MAX_READ: u64 = 16 * 1024 * 1024;

/// Один шаг, как его видит запись.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// Что получил мозг: контекст целиком.
    pub seen: &'a str,
    /// Что мозг ответил.
    pub said: &'a str,
    /// Что сделано.
    pub did: &'a str,
    /// Вид действия, как его знает исполнитель (`press`, `type`…), не слово из текста.
    pub kind: &'a str,
    /// Сколько заняло, миллисекунд.
    pub took_ms: u32,
    /// Итог, если известен.
    pub ok: Option<bool>,
    /// Окно личное (пароли, переписка): текстов не писать.
    pub private: bool,
}

/// Записанный шаг.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Номер шага с нуля.
    pub n: u32,
    /// Хэш того, что видел мозг.
    pub seen_hash: u64,
    /// Длина того, что видел мозг, знаков.
    pub seen_len: u32,
    /// Длина ответа, знаков.
    pub said_len: u32,
    /// Вид действия.
    pub did_kind: String,
    /// Шаг из личного окна: хэш не пишется, при проигрыше контекст не сверяется.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Время, миллисекунд.
    pub took_ms: u32,
    /// Итог.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// Тексты: только при полной записи не в личном окне.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Что сделано, полностью: так же.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did: Option<String>,
    /// Что видел мозг: так же.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
}

/// Хэш FNV-1a: одинаков в любой сборке, чего не обещает хэш из стандартной библиотеки.
#[must_use]
pub fn digest(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn len(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

/// Запись одного хода дела.
#[derive(Debug)]
pub struct Recorder {
    file: File,
    level: Level,
    limits: Limits,
    written: u64,
    next: u32,
    full: bool,
}

const PREFIX: &str = "trace-";
const SUFFIX: &str = ".jsonl";

impl Recorder {
    /// Открыть запись в `dir`. `Off`: `None`, ничего не создаётся. Старые записи убираются.
    ///
    /// # Errors
    /// Папка или файл недоступны.
    pub fn open(dir: &Path, level: Level, limits: Limits, now: u64) -> io::Result<Option<Self>> {
        if level == Level::Off {
            return Ok(None);
        }
        fs::create_dir_all(dir)?;
        sweep(dir, limits, now)?;
        let name = format!("{PREFIX}{now}-{}{SUFFIX}", std::process::id());
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(dir.join(name))?;
        Ok(Some(Self {
            file,
            level,
            limits,
            written: 0,
            next: 0,
            full: false,
        }))
    }

    /// Записать шаг. Когда запись достигла предела, шаги молча не пишутся.
    ///
    /// # Errors
    /// Диск не принял запись.
    pub fn note(&mut self, input: &Input<'_>) -> io::Result<()> {
        if self.full {
            return Ok(());
        }
        let texts = self.level == Level::Full && !input.private;
        let step = Step {
            n: self.next,
            seen_hash: if input.private { 0 } else { digest(input.seen) },
            seen_len: if input.private { 0 } else { len(input.seen) },
            said_len: len(input.said),
            did_kind: input
                .kind
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(24)
                .collect(),
            private: input.private,
            took_ms: input.took_ms,
            ok: input.ok,
            said: texts.then(|| cut(input.said)),
            did: texts.then(|| cut(input.did)),
            seen: texts.then(|| cut(input.seen)),
        };
        let mut line = serde_json::to_string(&step)?;
        line.push('\n');
        let size = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if self.written.saturating_add(size) > self.limits.run_bytes {
            self.full = true;
            return Ok(());
        }
        self.file.write_all(line.as_bytes())?;
        self.written += size;
        self.next += 1;
        Ok(())
    }
}

/// Стереть записи старше срока, затем самые старые, пока папка не уложится в предел. Чужие файлы
/// не трогаются: только `trace-*.jsonl`.
///
/// # Errors
/// Папка не читается.
pub fn sweep(dir: &Path, limits: Limits, now: u64) -> io::Result<()> {
    let mut files: Vec<(u64, u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(stamp) = name
            .strip_prefix(PREFIX)
            .and_then(|r| r.strip_suffix(SUFFIX))
            .and_then(|r| r.split('-').next()?.parse::<u64>().ok())
        else {
            continue;
        };
        let size = entry.metadata().map_or(0, |m| m.len());
        files.push((stamp, size, entry.path()));
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (stamp, size, path) in files {
        let old = now.saturating_sub(stamp) > limits.max_age_secs;
        if (old || total > limits.dir_bytes) && fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    Ok(())
}

/// Записанные шаги: до первой испорченной строки.
///
/// # Errors
/// Файл не читается.
pub fn load(path: &Path) -> io::Result<Vec<Step>> {
    let reader = BufReader::new(File::open(path)?.take(MAX_READ));
    // Первая испорченная строка или сбой счёта шагов обрывает чтение: дальше верить нечему.
    let mut steps: Vec<Step> = Vec::new();
    for line in reader.lines().map_while(Result::ok).take(MAX_STEPS) {
        match serde_json::from_str::<Step>(&line) {
            Ok(step) if usize::try_from(step.n).is_ok_and(|n| n == steps.len()) => steps.push(step),
            _ => break,
        }
    }
    Ok(steps)
}

/// Ход разошёлся с записью: новый код спросил мозг о другом, чем в записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diverged {
    /// Номер шага записи.
    pub n: u32,
    /// Хэш контекста в записи.
    pub expected: u64,
    /// Хэш контекста сейчас.
    pub got: u64,
}

/// Проигрыш: вместо мозга отдаёт записанные шаги по порядку и замечает первое расхождение.
#[derive(Debug)]
pub struct Replayer {
    steps: Vec<Step>,
    at: usize,
}

impl Replayer {
    /// Проигрыш записанных шагов.
    #[must_use]
    pub fn new(steps: Vec<Step>) -> Self {
        Self { steps, at: 0 }
    }

    /// Следующий шаг записи для контекста `seen`. `Ok(None)`: запись кончилась.
    ///
    /// # Errors
    /// [`Diverged`]: контекст не тот, что был.
    pub fn answer(&mut self, seen: &str) -> Result<Option<&Step>, Diverged> {
        let Some(step) = self.steps.get(self.at) else {
            return Ok(None);
        };
        let got = digest(seen);
        if !step.private && got != step.seen_hash {
            return Err(Diverged {
                n: step.n,
                expected: step.seen_hash,
                got,
            });
        }
        self.at += 1;
        Ok(self.steps.get(self.at - 1))
    }
}

#[cfg(test)]
mod tests;
