//! Журнал намерений в файле JSONL.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_domain::IntentLog;
use alfred_domain::{ActionId, ActionOutcome, ActionRequest};

use crate::line::{LineIn, LineOut};

/// Размер файла, начиная с которого при открытии журнал пересобирается (262144 байта).
pub const COMPACT_THRESHOLD: u64 = 256 * 1024;

/// Счётчик ошибок записи. Сбой `begin` возвращается вызывающему, сбой `finish` оставляет
/// действие незавершённым; оба не роняют процесс и видны здесь.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IoErrors {
    /// Сколько операций записи не удалось.
    pub count: u64,
    /// Вид последней ошибки.
    pub last: Option<io::ErrorKind>,
}

struct Inner {
    file: File,
    buf: Vec<u8>,
    pending: Vec<ActionRequest>,
    errors: IoErrors,
}

impl Inner {
    fn fail(&mut self, e: &io::Error) {
        self.errors.count = self.errors.count.saturating_add(1);
        self.errors.last = Some(e.kind());
    }

    /// Сериализовать строку в общий буфер (с переводом строки).
    fn encode(&mut self, line: &LineOut<'_>) -> io::Result<()> {
        self.buf.clear();
        serde_json::to_writer(&mut self.buf, line).map_err(io::Error::from)?;
        self.buf.push(b'\n');
        Ok(())
    }
}

/// Журнал намерений в файле: только дописывание. `begin` ждёт `sync_data`, `finish` нет.
pub struct FileIntentLog {
    inner: Mutex<Inner>,
    torn: usize,
}

impl FileIntentLog {
    /// Открыть (или создать) журнал, восстановить незавершённые действия.
    ///
    /// Оборванная последняя строка игнорируется и считается в [`Self::torn`].
    /// Файл больше [`COMPACT_THRESHOLD`] пересобирается: остаются только незавершённые.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut data = Vec::new();
        match File::open(path) {
            Ok(mut f) => {
                f.read_to_end(&mut data)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let (mut pending, torn) = replay(&data);
        let compacted = data.len() as u64 > COMPACT_THRESHOLD;
        let mut buf = Vec::with_capacity(256);
        if compacted {
            rewrite(path, &pending, &mut buf)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        // Оборванная строка без перевода строки склеилась бы со следующей записью.
        if !compacted && data.last().is_some_and(|b| *b != b'\n') {
            file.write_all(b"\n")?;
        }
        pending.shrink_to_fit();
        Ok(Self {
            inner: Mutex::new(Inner {
                file,
                buf,
                pending,
                errors: IoErrors::default(),
            }),
            torn,
        })
    }

    /// Сколько нечитаемых строк встретилось при открытии.
    pub const fn torn(&self) -> usize {
        self.torn
    }

    /// Ошибки записи с момента открытия.
    pub fn errors(&self) -> IoErrors {
        self.lock().errors
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Прочитать журнал: незавершённые начала по порядку и число нечитаемых строк.
fn replay(data: &[u8]) -> (Vec<ActionRequest>, usize) {
    let mut pending: Vec<ActionRequest> = Vec::new();
    let mut torn = 0;
    for raw in data.split(|b| *b == b'\n') {
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match LineIn::parse(raw) {
            Some(LineIn::Begin {
                id,
                turn,
                kind,
                origin,
            }) => pending.push(ActionRequest {
                id,
                turn,
                kind,
                origin,
            }),
            Some(LineIn::Finish { id, .. }) => pending.retain(|r| r.id != id),
            None => torn += 1,
        }
    }
    (pending, torn)
}

/// Атомарно заменить файл: временный файл, `sync_all`, переименование.
fn rewrite(path: &Path, pending: &[ActionRequest], buf: &mut Vec<u8>) -> io::Result<()> {
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = PathBuf::from(tmp_name);
    let mut f = File::create(&tmp)?;
    for req in pending {
        buf.clear();
        serde_json::to_writer(&mut *buf, &LineOut::begin(req)).map_err(io::Error::from)?;
        buf.push(b'\n');
        f.write_all(buf)?;
    }
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

impl IntentLog for FileIntentLog {
    fn begin(&self, req: &ActionRequest) -> io::Result<()> {
        let mut g = self.lock();
        let res = g
            .encode(&LineOut::begin(req))
            .and_then(|()| {
                let Inner { file, buf, .. } = &mut *g;
                file.write_all(buf)
            })
            // Гарантия при сбое: запись на диске до того, как начнётся действие.
            .and_then(|()| g.file.sync_data());
        match &res {
            Ok(()) => g.pending.push(req.clone()),
            Err(e) => g.fail(e),
        }
        res
    }

    fn finish(&self, id: ActionId, outcome: &ActionOutcome) {
        let mut g = self.lock();
        let res = g.encode(&LineOut::Finish { id, outcome }).and_then(|()| {
            let Inner { file, buf, .. } = &mut *g;
            file.write_all(buf)
        });
        // Итог не записался: действие остаётся незавершённым и требует сверки.
        match res {
            Ok(()) => g.pending.retain(|r| r.id != id),
            Err(e) => g.fail(&e),
        }
    }

    fn pending(&self) -> Vec<ActionRequest> {
        self.lock().pending.clone()
    }
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used)]
fn audit_begin_io_error_must_stop_desktop_effect() {
    use alfred_desktop::{FakeDesktop, LaunchScript};
    use alfred_domain::CancelToken;
    use alfred_domain::{ActionKind, AppId, Origin, TurnId};
    use alfred_exec::{ExecConfig, Executor, ManualClock};
    let d = FakeDesktop::new();
    let app = AppId::new("notepad").unwrap();
    d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let path = std::env::temp_dir().join(format!(
        "alfred-audit-{}-{:?}.jsonl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let log = FileIntentLog::open(&path).unwrap();
    log.lock().file = File::open(&path).unwrap();
    let ex = Executor::new(d, ManualClock::new(), log, ExecConfig::default());
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::OpenApp { app: app.clone() },
        origin: Origin::OWNER_VOICE,
    };
    let out = ex.execute(&req, &CancelToken::new());
    let n = ex.desktop().launches(&app);
    eprintln!(
        "audit journal: launches={n} errors={:?} outcome={out:?} bytes={}",
        ex.log().errors(),
        fs::metadata(&path).unwrap().len()
    );
    drop(ex);
    fs::remove_file(&path).unwrap();
    assert_eq!(n, 0);
}
