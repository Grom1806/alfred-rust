//! Тёплая сессия: один процесс `claude` на много ходов.

use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use crate::config::CliConfig;
use crate::error::BrainError;
use crate::event::BrainEvent;
use crate::protocol::{encode_interrupt, encode_user, encode_user_jpegs};
use crate::pump::{SharedRing, pump_stderr, pump_stdout};

/// Живой процесс `claude` в режиме потокового JSON.
///
/// Процесс запускается один раз и переиспользуется. При `Drop` он убивается.
pub struct CliSession {
    child: Child,
    stdin: ChildStdin,
    events: Receiver<BrainEvent>,
    stderr: SharedRing,
    out: Vec<u8>,
    interrupts: u32,
}

/// Переменные, по которым CLI определяет «поверхность» (приложение, мост) и включает итог хода.
const SURFACE_ENV: [&str; 3] = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_ENVIRONMENT_KIND",
    "CLAUDE_CODE_REMOTE",
];

/// Что сделать с каждым запущенным процессом: сюда приходит его номер.
static ON_SPAWN: OnceLock<fn(u32)> = OnceLock::new();

/// Звать `f` с номером каждого процесса мозга, который запустит Альфред. `Drop` упавшего
/// Альфреда не выполняется, и без привязки к его жизни процессы остались бы висеть. Одно место на
/// всю программу: сессию поднимают из десятка мест, и забыть привязку нельзя. Первый вызов главный.
pub fn on_spawn(f: fn(u32)) {
    let _ = ON_SPAWN.set(f);
}

/// Запущен процесс мозга `pid`. Зовёт и другой поставщик, у которого процесс свой.
pub fn spawned(pid: u32) {
    if let Some(f) = ON_SPAWN.get() {
        f(pid);
    }
}

impl CliSession {
    /// Запускает процесс и потоки-читатели. Подсказка в stdin не пишется.
    pub fn spawn(config: &CliConfig) -> Result<Self, BrainError> {
        let mut cmd = Command::new(&config.program);
        cmd.args(config.argv())
            .envs(config.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Унаследованное от запустившего приложения (Claude Desktop, мост) включает у CLI
        // «итог хода» отдельным запросом: `result` приходит на 1,5-2 с позже текста, а следующий
        // ход ждёт его. Мозгу эти поверхности не нужны (замер 21.12: ход 2,4 с -> 0,7 с).
        for key in SURFACE_ENV {
            cmd.env_remove(key);
        }
        alfred_env::scrub_alfred_secrets(&mut cmd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: без мелькающего окна консоли.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(BrainError::Spawn)?;
        spawned(child.id());
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BrainError::Io(std::io::Error::other(
                "нет каналов процесса",
            )));
        };
        let (tx, events) = mpsc::channel();
        let ring = SharedRing::default();
        let ring_w = ring.clone();
        let started = thread::Builder::new()
            .name("brain-stdout".into())
            .spawn(move || pump_stdout(stdout, &tx))
            .and_then(|_| {
                thread::Builder::new()
                    .name("brain-stderr".into())
                    .spawn(move || pump_stderr(stderr, &ring_w))
            });
        if let Err(e) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BrainError::Io(e));
        }
        Ok(Self {
            child,
            stdin,
            events,
            stderr: ring,
            out: Vec::with_capacity(512),
            interrupts: 0,
        })
    }

    /// Отправляет реплику хозяина как новый ход.
    pub fn send(&mut self, text: &str) -> Result<(), BrainError> {
        self.out.clear();
        encode_user(text, &mut self.out)?;
        self.write_out()
    }

    /// Новый ход с картинкой JPEG (снимок окна для самопроверки). Буфер после отправки
    /// освобождается: картинка в памяти не задерживается.
    pub fn send_jpeg(&mut self, text: &str, jpeg: &[u8]) -> Result<(), BrainError> {
        self.send_jpegs(text, &[jpeg])
    }

    /// То же с несколькими картинками: они идут по порядку перед текстом.
    pub fn send_jpegs(&mut self, text: &str, jpegs: &[&[u8]]) -> Result<(), BrainError> {
        self.out.clear();
        encode_user_jpegs(text, jpegs, &mut self.out)?;
        let sent = self.write_out();
        self.out = Vec::with_capacity(512);
        sent
    }

    /// Просит прервать текущий ход управляющим запросом `interrupt`.
    ///
    /// Процесс остаётся тёплым; ход закончится событием `Done` (обычно с ошибкой).
    pub fn interrupt(&mut self) -> Result<(), BrainError> {
        self.interrupts = self.interrupts.wrapping_add(1);
        self.out.clear();
        encode_interrupt(self.interrupts, &mut self.out);
        self.write_out()
    }

    /// Канал событий для самостоятельного опроса.
    #[must_use]
    pub fn events(&self) -> &Receiver<BrainEvent> {
        &self.events
    }

    /// Ждёт следующее событие не дольше `timeout`.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<BrainEvent, BrainError> {
        match self.events.recv_timeout(timeout) {
            Ok(ev) => Ok(ev),
            Err(RecvTimeoutError::Timeout) => Err(BrainError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Err(BrainError::ProcessExited {
                code: self.exit_code(),
            }),
        }
    }

    /// Идентификатор процесса ОС.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Последние строки stderr (ограниченное кольцо) для диагностики.
    #[must_use]
    pub fn stderr_tail(&self) -> Vec<String> {
        self.stderr
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .snapshot()
    }

    fn exit_code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }

    fn write_out(&mut self) -> Result<(), BrainError> {
        if let Ok(Some(st)) = self.child.try_wait() {
            return Err(BrainError::ProcessExited { code: st.code() });
        }
        self.stdin
            .write_all(&self.out)
            .and_then(|()| self.stdin.flush())
            .map_err(|e| match self.child.try_wait() {
                Ok(Some(st)) => BrainError::ProcessExited { code: st.code() },
                _ => BrainError::Io(e),
            })
    }
}

impl Drop for CliSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
