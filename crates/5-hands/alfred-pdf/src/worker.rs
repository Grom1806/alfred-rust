//! Работа с документами в отдельном процессе той же программы.
//!
//! Разборщик не наш, а файл может быть битым нарочно. В Альфреде паника завершает программу,
//! поэтому здесь падает помощник, и хозяин слышит отказ. Память большого файла уходит вместе с ним.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{MAX_BYTES, PageSpec, Paper, PdfError, Taken};

/// Скрытый запуск помощника: `alfred.exe --pdf-work`.
pub const FLAG: &str = "--pdf-work";
/// Дольше одно дело с документом не идёт.
const LIMIT: Duration = Duration::from_secs(60);
/// Так часто проверяется, не сказал ли хозяин «стоп».
const TICK: Duration = Duration::from_millis(20);
/// Простой текст не больше этого читается без помощника.
const SHORT: u64 = 1 << 20;
/// Готовый файл не больше этого.
const MAX_MADE: u64 = 2 * MAX_BYTES;

/// Что сделать. Пути полные, проверены тем, кто просит.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    /// Прочитать текст: PDF, Word, Excel, `PowerPoint` или обычный файл.
    Read(PathBuf),
    /// Собрать в один файл по порядку.
    Join(Vec<PathBuf>),
    /// Новый файл из этих страниц, а с `drop` без них.
    Pick {
        /// Откуда.
        file: PathBuf,
        /// Какие страницы, запись [`PageSpec`].
        pages: String,
        /// Эти страницы выкинуть, остальные оставить.
        drop: bool,
    },
    /// Когда сняты эти фотографии: по записи камеры.
    Taken(Vec<PathBuf>),
}

/// Что вышло.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Текст по страницам, листам или слайдам.
    Text(Paper),
    /// Дата съёмки каждого файла по порядку; `None`: камера её не записала.
    Taken(Vec<Option<Taken>>),
    /// Новый документ.
    Made {
        /// Готовый файл.
        #[serde(skip)]
        bytes: Vec<u8>,
        /// Сколько в нём страниц.
        count: usize,
        /// Их номера в исходном файле; у склейки пусто.
        kept: Vec<usize>,
    },
    /// Не вышло.
    Failed {
        /// Который из файлов виноват, с нуля.
        at: usize,
        /// Почему.
        why: PdfError,
    },
}

fn load(path: &Path, left: &mut u64) -> Result<Vec<u8>, PdfError> {
    let file = std::fs::File::open(path).map_err(|_| PdfError::Unreadable)?;
    let mut bytes = Vec::new();
    file.take(*left + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PdfError::Unreadable)?;
    *left = left
        .checked_sub(bytes.len() as u64)
        .ok_or(PdfError::TooBig)?;
    Ok(bytes)
}

/// Текст любого документа, который мы читаем. PDF узнаём и под чужим именем.
fn document(bytes: &[u8], file: &Path) -> Result<Paper, PdfError> {
    let ext = file.extension().and_then(OsStr::to_str).unwrap_or_default();
    if ext.eq_ignore_ascii_case("pdf") || bytes.starts_with(b"%PDF-") {
        return crate::read(bytes);
    }
    Ok(alfred_papers::read(bytes, ext)?)
}

fn attempt(job: &Job) -> Result<Answer, (usize, PdfError)> {
    let mut left = MAX_BYTES;
    match job {
        Job::Read(file) => load(file, &mut left)
            .and_then(|b| document(&b, file))
            .map(Answer::Text)
            .map_err(|why| (0, why)),
        Job::Taken(files) => {
            let day = |file: &PathBuf| {
                let file = std::fs::File::open(file).ok()?;
                alfred_papers::taken(&mut BufReader::new(file))
            };
            Ok(Answer::Taken(files.iter().map(day).collect()))
        }
        Job::Join(files) => {
            let parts = files.iter().map(|f| load(f, &mut left));
            let (bytes, count) = crate::join(parts)?;
            Ok(Answer::Made {
                bytes,
                count,
                kept: Vec::new(),
            })
        }
        Job::Pick { file, pages, drop } => {
            let made = || {
                let spec = PageSpec::parse(pages).ok_or(PdfError::NoSuchPages(0))?;
                crate::pick(&load(file, &mut left)?, &spec, *drop)
            };
            let mut made = made;
            let (bytes, kept) = made().map_err(|why| (0, why))?;
            Ok(Answer::Made {
                bytes,
                count: kept.len(),
                kept,
            })
        }
    }
}

/// Сделать прямо здесь: для помощника и для проверок.
pub fn here(job: &Job) -> Answer {
    attempt(job).unwrap_or_else(|(at, why)| Answer::Failed { at, why })
}

/// Помощник: просьба строкой на входе, ответ строкой на выходе, за ним готовый файл.
pub fn serve(input: impl Read, mut output: impl Write) -> std::io::Result<()> {
    let mut line = String::new();
    BufReader::new(input).read_line(&mut line)?;
    let answer = here(&serde_json::from_str(&line)?);
    serde_json::to_writer(&mut output, &answer)?;
    output.write_all(b"\n")?;
    if let Answer::Made { bytes, .. } = &answer {
        output.write_all(&(bytes.len() as u64).to_le_bytes())?;
        output.write_all(bytes)?;
    }
    output.flush()
}

fn receive(output: impl Read) -> Option<Answer> {
    // Чужой файл мог сломать помощника: больше обещанного от него не берём.
    let mut output = BufReader::new(output.take(MAX_MADE));
    let mut line = String::new();
    output.read_line(&mut line).ok()?;
    let mut answer = serde_json::from_str(&line).ok()?;
    if let Answer::Made { bytes, .. } = &mut answer {
        let mut len = [0; 8];
        output.read_exact(&mut len).ok()?;
        output.read_to_end(bytes).ok()?;
        // Помощник упал посреди файла: половина документа хуже отказа.
        if bytes.len() as u64 != u64::from_le_bytes(len) {
            return None;
        }
    }
    Some(answer)
}

/// Короткий простой текст: сломать разборщик он не может, а запуск помощника дольше самого чтения.
fn plain(job: &Job) -> Option<Answer> {
    let Job::Read(file) = job else {
        return None;
    };
    let ext = file.extension().and_then(OsStr::to_str)?;
    let bytes = load(file, &mut { SHORT }).ok()?;
    alfred_papers::simple(&bytes, ext).map(Answer::Text)
}

/// Сделать в отдельном процессе. `exe` это та же программа; «стоп» и долгое дело его закрывают.
/// `None`: хозяин остановил.
pub fn run(exe: &Path, job: &Job, stop: &dyn Fn() -> bool) -> Option<Answer> {
    if let Some(answer) = plain(job) {
        return Some(answer);
    }
    let failed = |why| Answer::Failed { at: 0, why };
    let Ok(ask) = serde_json::to_vec(job) else {
        return Some(failed(PdfError::Unreadable));
    };
    let mut command = Command::new(exe);
    command
        .arg(FLAG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: без мелькающего окна консоли.
        command.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = command.spawn() else {
        return Some(failed(PdfError::Failed));
    };
    let (input, output) = (child.stdin.take(), child.stdout.take());
    let reader = std::thread::spawn(move || {
        let mut input = input?;
        input.write_all(&ask).ok()?;
        input.write_all(b"\n").ok()?;
        drop(input);
        receive(output?)
    });
    let started = Instant::now();
    let mut stopped = false;
    while !reader.is_finished() {
        stopped = stop();
        if stopped || started.elapsed() > LIMIT {
            break;
        }
        std::thread::sleep(TICK);
    }
    // Дочитан ответ или нет, помощник больше не нужен.
    let _ = child.kill();
    let _ = child.wait();
    let answer = reader.join().ok().flatten();
    if stopped {
        return None;
    }
    Some(answer.unwrap_or_else(|| failed(PdfError::Failed)))
}
