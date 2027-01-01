//! Жизнь процесса окон: он поднимается с первой просьбой, уходит вскоре после последнего окна и
//! поднимается снова, если упал. Говорит с ним один поток, слушает его другой, и голос не ждёт ни
//! того, ни другого.

use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write as _};
use std::mem;
use std::path::PathBuf;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use super::super::face::spawn;
use super::Heard;
use super::known::Answer;
use super::line::{self, Said};
use super::mine::Mine;
use super::room::{End, Order, Room};
use super::secret::{Secret, wipe};

/// Вывод мёртвого процесса бывает ещё открыт, поэтому иногда смотрим и на него самого.
const LOOK: Duration = Duration::from_secs(2);
/// Столько процесс ещё спит без окон. Уйди он сразу, точки обрывались бы, не разобрав последнее, а
/// окно, которое просят следом, ждало бы нового запуска.
const SITS: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(20)
};
/// Сколько ждать ухода: плееру нужно дописать, где он остановился.
const LEAVING: Duration = Duration::from_secs(3);
/// Код «неверные слова запуска или нет папки»: второй раз будет то же.
const NOT_HERE: i32 = 1;
/// Как часто смотреть, не вышел ли хозяин из игры: карточка звонка его ждёт.
const HOLD: Duration = Duration::from_secs(1);
/// Длиннее ответ окон не бывает: в нём целиком приходит то, что хозяин дописал в своё окно.
const LONGEST: usize = 256 * 1024;

pub(super) enum Post {
    Do(Order),
    /// Что сказал процесс с этим номером.
    Said(u64, Said),
    /// Его вывод кончился.
    Over(u64),
    /// Ручек больше нет.
    Leave,
}

struct Live {
    life: u64,
    child: Child,
    /// `None`: ему сказано уходить.
    input: Option<ChildStdin>,
    /// Дольше уходящего не ждём.
    until: Option<Instant>,
}

impl Live {
    fn leave(&mut self, now: Instant) {
        if self.input.take().is_some() {
            self.until = Some(now + LEAVING);
        }
    }

    /// Дождаться конца. `None`: не ушёл сам и закрыт нами или кода нет.
    fn end(mut self) -> Option<i32> {
        let until = Instant::now() + LEAVING;
        self.input = None;
        while Instant::now() < until {
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.kill();
        None
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Тот, кто держит процесс.
pub(super) struct Host {
    exe: PathBuf,
    args: Vec<OsString>,
    /// Сюда же отвечает процесс.
    tx: Sender<Post>,
    mine: Mine,
    room: Room,
    /// Карточка звонка, которая ждёт конца игры или фильма на весь экран.
    held: Option<Secret>,
    live: Option<Live>,
    /// С какой минуты процессу нечего делать.
    idle: Option<Instant>,
    lives: u64,
}

impl Host {
    pub(super) fn new(exe: PathBuf, args: Vec<OsString>, tx: Sender<Post>, mine: Mine) -> Self {
        Self {
            exe,
            args,
            tx,
            mine,
            room: Room::default(),
            held: None,
            live: None,
            idle: None,
            lives: 0,
        }
    }

    /// Поток окон: спит, пока ничего не просят и ничего не происходит.
    pub(super) fn run(mut self, rx: &Receiver<Post>, heard: &Heard) {
        loop {
            let post = match self.sleeps(Instant::now()) {
                Some(within) => rx.recv_timeout(within),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            let is_quiet = matches!(post, Err(RecvTimeoutError::Timeout));
            match post {
                Ok(Post::Leave) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Post::Do(Order::Ring(Some(card)))) => self.held = Some(card),
                Ok(Post::Do(order)) => {
                    if matches!(order, Order::Ring(_)) {
                        self.held = None;
                    }
                    self.room.order(order);
                }
                Ok(Post::Said(life, said)) if self.is_now(life) => {
                    let answer = self.kept(&said);
                    heard.bell.learn(&said);
                    self.room.said(said);
                    if let Some(answer) = answer {
                        self.room.order(Order::Answer(answer));
                    }
                }
                Ok(Post::Over(life)) if self.is_now(life) => self.over(now),
                _ => {}
            }
            if self.held.is_some() && !heard.bell.is_in_the_way() {
                self.room.order(Order::Ring(self.held.take()));
            }
            self.watch(is_quiet, now);
            self.feed(now);
            heard.learn(&mut self.room);
        }
        if let Some(live) = self.live {
            live.end();
        }
    }

    /// Вписанное в «Моих данных» кладём в карман сразу: хозяин смотрит на поле и ждёт ответа.
    fn kept(&self, said: &Said) -> Option<Answer> {
        match said {
            Said::Keep { part, text } => Some(self.mine.keep(part.clone(), text)),
            Said::Forget(part) => Some(self.mine.forget(part.clone())),
            _ => None,
        }
    }

    fn is_now(&self, life: u64) -> bool {
        self.live.as_ref().is_some_and(|live| live.life == life)
    }

    fn sleeps(&self, now: Instant) -> Option<Duration> {
        if self.held.is_some() {
            return Some(HOLD);
        }
        if self.live.is_some() {
            let left = |since: Instant| (since + SITS).saturating_duration_since(now);
            return Some(self.idle.map_or(LOOK, |since| left(since).min(LOOK)));
        }
        let at = self.room.raise_at(now)?;
        Some(at.saturating_duration_since(now))
    }

    /// Не пропал ли процесс молча. `is_quiet`: всё, что он сказал, уже разобрано.
    fn watch(&mut self, is_quiet: bool, now: Instant) {
        let Some(live) = &mut self.live else {
            return;
        };
        if self.room.is_stuck(now) {
            live.kill();
            self.live = None;
            self.room.over(End::Refused, now);
        } else if live.until.is_some_and(|until| now > until) {
            live.kill();
            self.over(now);
        } else if is_quiet && !matches!(live.child.try_wait(), Ok(None)) {
            self.over(now);
        }
    }

    fn over(&mut self, now: Instant) {
        let Some(live) = self.live.take() else {
            return;
        };
        let was_leaving = live.input.is_none();
        let end = match live.end() {
            _ if was_leaving => End::Left,
            Some(0) => End::Left,
            Some(NOT_HERE) => End::Refused,
            _ => End::Fell,
        };
        self.room.over(end, now);
    }

    /// Отдать процессу всё, что накопилось; нет его, а он нужен: поднять.
    fn feed(&mut self, now: Instant) {
        if self.live.is_none() && self.room.raise_at(now).is_some_and(|at| at <= now) {
            self.raise(now);
        }
        // Уходящий новую просьбу уже не услышит: она подождёт следующего.
        let Some(live) = &mut self.live else {
            return;
        };
        let Some(input) = &mut live.input else {
            return;
        };
        for line in self.room.send(now) {
            // Не записалось: процесса уже нет, об этом сейчас скажет конец его вывода.
            let sent = input.write_all(line.bytes()).and_then(|()| input.flush());
            if sent.is_err() {
                break;
            }
        }
        if !self.room.is_idle() {
            self.idle = None;
        } else if now >= *self.idle.get_or_insert(now) + SITS {
            self.idle = None;
            live.leave(now);
        }
    }

    fn raise(&mut self, now: Instant) {
        self.lives += 1;
        self.idle = None;
        self.room.started(now);
        match self.launch() {
            Ok(live) => self.live = Some(live),
            Err(e) => {
                eprintln!("окна не запустились ({})", e.kind());
                self.room.over(End::Refused, now);
            }
        }
    }

    fn launch(&self) -> io::Result<Live> {
        let (child, input, output) = spawn(&self.exe, &self.args)?;
        let (life, tx) = (self.lives, self.tx.clone());
        // Поток кончается вместе с выводом процесса.
        std::thread::Builder::new()
            .name("alfred-panes-say".to_owned())
            .spawn(move || {
                hear(output, |line| {
                    if let Some(said) = line::said(line) {
                        let _ = tx.send(Post::Said(life, said));
                    }
                });
                let _ = tx.send(Post::Over(life));
            })?;
        Ok(Live {
            life,
            child,
            input: Some(input),
            until: None,
        })
    }
}

/// Читать ответы до самого конца. Берутся только целые строки, а прочитанное сразу затирается: в
/// нём бывает то, что хозяин вписал о себе.
fn hear(mut out: impl Read, mut tell: impl FnMut(&Secret)) {
    let mut piece = [0; 4096];
    let mut line = Secret::default();
    let mut is_long = false;
    loop {
        let read = match out.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for part in piece[..read].split_inclusive(|byte| *byte == b'\n') {
            is_long |= line.bytes().len() + part.len() > LONGEST;
            if !is_long {
                let _ = line.write_all(part);
            }
            if part.ends_with(b"\n") {
                let whole = mem::take(&mut line);
                if !mem::take(&mut is_long) {
                    tell(&whole);
                }
            }
        }
        wipe(&mut piece[..read]);
    }
}
