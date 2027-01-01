//! Запуск и остановка процесса `gigastt serve`: слух живёт отдельным процессом (≈270 МБ рабочей
//! памяти, своих из них ≈35: остальное это файл модели, отображённый в память), ядро держит
//! только дескриптор.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::num::NonZero;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::EarError;

/// Флаг Windows: не открывать окно консоли.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Шаг опроса готовности. Работает только при старте сервера.
const POLL: Duration = Duration::from_millis(25);

/// Версия модели `GigaAM` за переключателем. По умолчанию v3: v4 включается явно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GigaVersion {
    /// Нынешняя модель.
    #[default]
    V3,
    /// `GigaAM` v4 (MIT, русский WER 5,99 % против 9,51 % у v3; потоковые профили).
    V4,
}

impl GigaVersion {
    /// Разбор значения переключателя (`v4`, `4`, без учёта регистра). Всё прочее — v3.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "v4" | "4" | "gigaam-v4" => Self::V4,
            _ => Self::V3,
        }
    }
}

/// Аргументы `gigastt` для папки моделей (путь отдаётся владельцем, ничего не скачивается).
/// Версия выбирает лишь папку: для v4 нужна отдельная папка с её весами, иначе v3 остаётся.
///
/// Копия распознавателя одна: фразы идут по очереди, каждая своим соединением, а сам сервер
/// поднял бы две и держал вторую впустую (≈230 МБ рабочей памяти).
pub fn serve_args(
    models: PathBuf,
    v4_models: Option<PathBuf>,
    version: GigaVersion,
) -> Vec<OsString> {
    let dir = match (version, v4_models) {
        (GigaVersion::V4, Some(v4)) => v4,
        _ => models,
    };
    vec![
        "--offline".into(),
        "serve".into(),
        "--model-dir".into(),
        dir.into_os_string(),
        "--punctuation".into(),
        "off".into(),
        "--pool-size".into(),
        "1".into(),
        "--encoder-intra-threads".into(),
        encoder_threads(thread::available_parallelism().map_or(1, NonZero::get))
            .to_string()
            .into(),
    ]
}

/// Потоков на распознавание: половина логических ядер, как доставалось одной копии из двух.
/// Без этого единственная копия заняла бы все ядра, а сервер пересобрал бы кэш модели.
fn encoder_threads(logical: usize) -> usize {
    (logical / 2).max(1)
}

/// Как запускать сервер.
#[derive(Debug, Clone)]
pub struct GigasttServerConfig {
    /// Путь к бинарю `gigastt`.
    pub exe: PathBuf,
    /// Аргументы (по умолчанию `serve`).
    pub args: Vec<OsString>,
    /// Адрес, на котором сервер будет слушать (по умолчанию `127.0.0.1:9876`).
    pub addr: SocketAddr,
    /// Сколько ждать готовности.
    pub ready_timeout: Duration,
    /// Зовётся с номером процесса сразу после запуска, до загрузки модели: владелец привязывает
    /// сервер к своей жизни.
    pub on_spawn: Option<fn(u32)>,
}

impl GigasttServerConfig {
    /// Запуск `exe serve` с адресом по умолчанию.
    pub fn new(exe: impl Into<PathBuf>, addr: SocketAddr) -> Self {
        Self {
            exe: exe.into(),
            args: vec!["serve".into()],
            addr,
            ready_timeout: Duration::from_secs(5),
            on_spawn: None,
        }
    }
}

/// Дочерний процесс сервера; убивается при `Drop`.
#[derive(Debug)]
pub struct GigasttServer {
    child: Child,
    addr: SocketAddr,
}

impl GigasttServer {
    /// Запустить сервер и дождаться готовности (`GET /ready` = 200).
    pub fn spawn(cfg: &GigasttServerConfig) -> Result<Self, EarError> {
        let mut cmd = Command::new(&cfg.exe);
        cmd.args(&cfg.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        alfred_env::scrub_all_secrets(&mut cmd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd
            .spawn()
            .map_err(|_| EarError::Backend("gigastt: запуск процесса"))?;
        if let Some(f) = cfg.on_spawn {
            f(child.id());
        }
        // Сразу под владение: при ошибке готовности `Drop` убьёт процесс.
        let mut server = Self {
            child,
            addr: cfg.addr,
        };
        server.wait_ready(cfg.ready_timeout)?;
        Ok(server)
    }

    /// Адрес сервера.
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Номер процесса (для диагностики).
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Жив ли процесс. Упавший сам не вернётся: его запускает заново тот, кто им владеет.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn wait_ready(&mut self, limit: Duration) -> Result<(), EarError> {
        let deadline = Instant::now() + limit;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
                return Err(EarError::Backend("gigastt: сервер завершился"));
            }
            if probe_ready(self.addr) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(EarError::NotReady);
            }
            thread::sleep(POLL);
        }
    }
}

/// TCP-соединение и `GET /ready`: порт открывается раньше, чем модель загружена.
fn probe_ready(addr: SocketAddr) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(100)) else {
        return false;
    };
    let t = Some(Duration::from_millis(500));
    if s.set_read_timeout(t).is_err() || s.set_write_timeout(t).is_err() {
        return false;
    }
    if s.write_all(b"GET /ready HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut head = [0u8; 16];
    let mut n = 0;
    while n < head.len() {
        match s.read(&mut head[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    // «HTTP/1.x 200»: код начинается с девятого байта.
    head[..n].starts_with(b"HTTP/1.") && head[..n].get(8..12) == Some(b" 200".as_slice())
}

impl Drop for GigasttServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
