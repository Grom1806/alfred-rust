//! Процесс лица: `alfred-matter` рядом с Альфредом, по строке JSON в стандартный ввод и ответы из
//! его вывода. Упавшее лицо поднимается не больше трёх раз; Альфред работает и без него.

use std::ffi::OsStr;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::grips::Grips;
use super::guard::{Ask, Awaited};

const MAX_RAISES: u32 = 3;
/// Пауза перед подъёмом: падающее сразу лицо не должно грузить компьютер.
const PAUSE: Duration = Duration::from_secs(2);
/// Столько проработало: прошлые падения не в счёт.
const STEADY: Duration = Duration::from_mins(10);

/// Коды выхода, с которыми лицо ушло само и поднимать его незачем: неверные слова запуска,
/// Windows считает слой игрой, слой закрыл бы мышь.
const NOT_HERE: [i32; 3] = [1, 5, 6];
/// Сколько ждать кода уходящего лица.
const LEAVING: Duration = Duration::from_millis(500);

/// Живой процесс лица.
struct Live {
    child: Child,
    input: ChildStdin,
    /// Просьбы, на которые отвечает он, и только он.
    awaited: Arc<Awaited>,
    /// Что ему сказано о полном доступе.
    open: bool,
}

pub(super) struct Matter {
    exe: PathBuf,
    live: Option<Live>,
    /// Включён ли полный доступ.
    open: Arc<AtomicBool>,
    /// Кому сказать, держат ли точки окно.
    grips: Grips,
    raises: u32,
    started: Instant,
    /// Больше не поднимаем.
    gone: bool,
}

impl Matter {
    /// Запустить. Не вышло сразу: лица не будет, повторять незачем.
    pub(super) fn open(exe: &Path, open: Arc<AtomicBool>, grips: Grips) -> io::Result<Self> {
        let live = launch(exe, &grips)?;
        Ok(Self {
            exe: exe.to_owned(),
            live: Some(live),
            open,
            grips,
            raises: 0,
            started: Instant::now(),
            gone: false,
        })
    }

    pub(super) const fn is_gone(&self) -> bool {
        self.gone
    }

    /// Когда поднимать упавшее.
    pub(super) fn raise_at(&self) -> Option<Instant> {
        (self.live.is_none() && !self.gone).then(|| self.started + PAUSE)
    }

    /// Поднять упавшее, если пауза прошла. `true`: поднято, нужно повторить состояние.
    pub(super) fn raise(&mut self, now: Instant) -> bool {
        if self.raise_at().is_none_or(|at| now < at) {
            return false;
        }
        self.raises += 1;
        self.started = now;
        self.live = launch(&self.exe, &self.grips).ok();
        if self.live.is_none() {
            self.fell();
        }
        self.live.is_some()
    }

    /// Отдать строку. `false`: лицо упало, строка не показана.
    pub(super) fn send(&mut self, line: &str) -> bool {
        self.mark() && self.write(line)
    }

    /// Красная точка, потом просьбы: ненужные убрать, новые отдать. `stopped`: хозяин сказал
    /// «стоп», и прежние не нужны все. `true`: с экрана ушло красное окно, прежнего под ним нет.
    pub(super) fn guard(&mut self, asks: Vec<Ask>, stopped: bool) -> bool {
        self.mark();
        let live = self.live.as_ref();
        let (away, window) = live.map_or_default(|l| l.awaited.idle(stopped));
        for line in &away {
            self.write(line);
        }
        for ask in asks {
            self.ask(ask);
        }
        window
    }

    fn ask(&mut self, mut ask: Ask) {
        let Some(live) = self.live.as_ref().filter(|_| ask.is_needed()) else {
            return;
        };
        let words = ask.take_line();
        // Сначала ждать, потом просить: ответ бывает готов раньше, чем кончится запись.
        live.awaited.add(ask);
        self.write(&words);
    }

    /// Сказать о полном доступе, если этот процесс о нём не знает: новый узнаёт раньше всего
    /// остального.
    fn mark(&mut self) -> bool {
        let open = self.open.load(Ordering::SeqCst);
        match &mut self.live {
            Some(live) if live.open != open => {
                live.open = open;
                self.write(&format!(r#"{{"open":{open}}}"#))
            }
            live => live.is_some(),
        }
    }

    fn write(&mut self, line: &str) -> bool {
        let Some(Live {
            child,
            input,
            awaited,
            ..
        }) = self.live.as_mut()
        else {
            return false;
        };
        // Вывод кончается чуть раньше процесса: строка тогда ещё пишется, а прочесть её уже некому.
        let sent = awaited.is_open()
            && matches!(child.try_wait(), Ok(None))
            && input
                .write_all(format!("{line}\n").as_bytes())
                .and_then(|()| input.flush())
                .is_ok();
        if !sent {
            self.fall();
        }
        sent
    }

    /// Лицо упало: узнать почему и решить, поднимать ли.
    fn fall(&mut self) {
        if self.close().is_some_and(|code| NOT_HERE.contains(&code)) {
            self.raises = MAX_RAISES;
        } else if self.started.elapsed() > STEADY {
            self.raises = 0;
        }
        self.fell();
    }

    fn fell(&mut self) {
        if self.raises >= MAX_RAISES {
            self.gone = true;
            eprintln!("лицо: не держится, дальше работаю без него");
        }
    }

    /// Дождаться ухода; `None`: не ушло само и закрыто нами или кода нет.
    fn close(&mut self) -> Option<i32> {
        let live = self.live.take()?;
        // Не дожидаясь конца его вывода: тот бывает открыт и после конца самого процесса.
        live.awaited.close(&self.grips);
        drop(live.input);
        let mut child = live.child;
        let until = Instant::now() + LEAVING;
        while Instant::now() < until {
            if let Ok(Some(status)) = child.try_wait() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

/// Запустить процесс, с которым говорят строками: секретов Альфреда в его окружении нет, окно
/// консоли не мелькает, и Альфреда он не переживёт.
pub(crate) fn spawn(
    exe: &Path,
    args: &[impl AsRef<OsStr>],
) -> io::Result<(Child, ChildStdin, ChildStdout)> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    alfred_env::scrub_all_secrets(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: без мелькающего окна консоли.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    #[cfg(windows)]
    let _ = alfred_windows::die_with_me(child.id());
    let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok((child, input, output))
}

fn launch(exe: &Path, grips: &Grips) -> io::Result<Live> {
    let (child, input, output) = spawn(exe, &["--live"])?;
    let awaited = Arc::new(Awaited::new());
    let (hears, grips) = (Arc::clone(&awaited), grips.clone());
    // Поток кончается вместе с выводом лица.
    std::thread::Builder::new()
        .name("alfred-face-says".to_owned())
        .spawn(move || hears.hear(output, &grips))?;
    Ok(Live {
        child,
        input,
        awaited,
        open: false,
    })
}
