//! Звук плеера: свой поток, который читает запись, меняет скорость и отдаёт её колонкам.
//!
//! Окно с ним не ждёт друг друга: просьбы идут в очередь, а то, что слышно, лежит в одной записи.

mod meter;
mod reader;
mod speaker;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) use meter::Meter;

use super::{Bell, Com, Result};
use crate::player::{Ask, End, Heard};
use crate::sound::{Frame, Stretch, level};
use reader::{Media, Reader};
use speaker::Speaker;

/// Столько звука лежит в колонках наперёд, секунды: меньше, и он прервётся, больше, и пауза
/// опоздает.
const AHEAD: f32 = 0.07;
/// Как часто его пополнять.
const BEAT: Duration = Duration::from_millis(20);
/// За столько секунд громкость меняется без щелчка.
const RAMP: f32 = 0.03;
/// Как часто узнавать, не сменил ли хозяин колонки.
const MOVED: Duration = Duration::from_secs(4);
/// Сколько ждать пропавшие колонки: наушники часто возвращаются сами.
const PATIENCE: Duration = Duration::from_secs(5);

/// Звук плеера.
pub(crate) struct Sound {
    asks: Sender<Ask>,
    heard: Arc<Mutex<Heard>>,
}

impl Sound {
    /// Поднять поток звука. `bell` звонит, когда запись кончилась или сломалась.
    pub(crate) fn start(bell: &Bell) -> Self {
        let (asks, inbox) = channel();
        let heard = Arc::new(Mutex::new(Heard::default()));
        let (shared, bell) = (Arc::clone(&heard), bell.clone());
        // Не поднялся поток: плеер останется без звука, но окно продолжит работать.
        let _ = std::thread::Builder::new()
            .name("alfred-sound".to_owned())
            .spawn(move || {
                let _com = Com::open();
                let Ok(_media) = Media::open() else { return };
                Desk::new(shared, bell).work(&inbox);
            });
        Self { asks, heard }
    }

    /// Попросить; ответа не ждём.
    pub(crate) fn tell(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// Что сейчас слышно.
    pub(crate) fn heard(&self) -> Heard {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Рабочее место потока звука.
struct Desk {
    heard: Arc<Mutex<Heard>>,
    bell: Bell,
    turn: u32,
    reader: Option<Reader>,
    stretch: Stretch,
    speaker: Option<Speaker>,
    /// Готовый звук, который ещё не отдан колонкам.
    ready: Vec<Frame>,
    /// Место в записи, до которого звук уже готов, секунды.
    at: f64,
    speed: f32,
    volume: f32,
    /// Громкость этого мига: к нужной она идёт плавно.
    gain: f32,
    on: bool,
    /// Звук дошёл до колонок.
    going: bool,
    /// Файл дочитан.
    read: bool,
    end: End,
    /// Громкость недавно отданных кусков и сколько в них мигов: слышен самый старый.
    levels: VecDeque<(usize, f32)>,
    /// Когда смотреть, не сменились ли колонки.
    look: Instant,
    /// С каких пор колонок нет.
    lost: Option<Instant>,
}

impl Desk {
    fn new(heard: Arc<Mutex<Heard>>, bell: Bell) -> Self {
        Self {
            heard,
            bell,
            turn: 0,
            reader: None,
            stretch: Stretch::new(48_000),
            speaker: None,
            ready: Vec::new(),
            at: 0.0,
            speed: 1.0,
            volume: 0.8,
            gain: 0.0,
            on: false,
            going: false,
            read: false,
            end: End::Not,
            levels: VecDeque::new(),
            look: Instant::now(),
            lost: None,
        }
    }

    fn work(&mut self, inbox: &Receiver<Ask>) {
        loop {
            // На паузе поток спит без единого пробуждения.
            let first = if self.on || self.gain > 0.0 {
                match inbox.recv_timeout(BEAT) {
                    Ok(ask) => Some(ask),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match inbox.recv() {
                    Ok(ask) => Some(ask),
                    Err(_) => return,
                }
            };
            let mut asks: Vec<Ask> = first.into_iter().chain(inbox.try_iter()).collect();
            // Пока узор ведут пальцем, просьб встать на место много, а нужна только последняя.
            let last = asks.iter().rposition(|ask| matches!(ask, Ask::Seek { .. }));
            let mut n = 0;
            asks.retain(|ask| {
                n += 1;
                !matches!(ask, Ask::Seek { .. }) || Some(n - 1) == last
            });
            let moved = asks
                .iter()
                .any(|ask| matches!(ask, Ask::Load { .. } | Ask::Seek { .. }));
            for ask in asks {
                self.ask(ask);
            }
            self.play();
            self.report();
            if moved && !self.on {
                // На паузе окно спит, а длина новой записи и место уже другие.
                self.bell.ring();
            }
        }
    }

    fn ask(&mut self, ask: Ask) {
        match ask {
            Ask::Load { turn, path, at } => {
                self.turn = turn;
                self.load(&path, at);
            }
            Ask::Seek { turn, at } => {
                self.turn = turn;
                self.seek(at);
            }
            Ask::Play => {
                self.on = true;
                self.lost = None;
            }
            Ask::Pause => (self.on, self.going) = (false, false),
            Ask::Speed(speed) => {
                self.speed = speed;
                self.stretch.speed(speed);
            }
            Ask::Volume(volume) => self.volume = volume,
            Ask::Measure(_) | Ask::Pick | Ask::Save => {}
        }
    }

    fn load(&mut self, path: &Path, at: f32) {
        self.hush();
        self.end = End::Not;
        self.going = false;
        match Reader::open(path) {
            Ok(reader) => {
                self.stretch = Stretch::new(reader.rate);
                self.stretch.speed(self.speed);
                if self.speaker.as_ref().is_some_and(|s| s.rate != reader.rate) {
                    self.speaker = None;
                }
                self.reader = Some(reader);
                self.at = 0.0;
                self.read = false;
                if at > 0.0 {
                    self.seek(at);
                }
            }
            Err(why) => {
                eprintln!("Плеер: {why}");
                self.reader = None;
                self.finish(End::Broken);
            }
        }
    }

    /// Выбросить всё, что ещё не прозвучало.
    fn hush(&mut self) {
        if let Some(speaker) = &mut self.speaker {
            speaker.stop();
        }
        self.ready.clear();
        self.levels.clear();
        self.stretch.clear();
        self.gain = 0.0;
    }

    fn seek(&mut self, at: f32) {
        self.hush();
        let Some(reader) = &mut self.reader else {
            return;
        };
        let far = if reader.secs > 0.0 {
            reader.secs - 0.05
        } else {
            f32::MAX
        };
        let at = at.clamp(0.0, far.max(0.0));
        match reader.seek(at) {
            Ok(()) => {
                self.at = f64::from(at);
                self.read = false;
            }
            Err(why) => eprintln!("Плеер: {why}"),
        }
    }

    fn finish(&mut self, end: End) {
        self.end = end;
        self.on = false;
        self.gain = 0.0;
        if let Some(speaker) = &mut self.speaker {
            speaker.stop();
        }
        self.report();
        self.bell.ring();
    }

    /// Пополнить колонки.
    fn play(&mut self) {
        if self.reader.is_none() || (!self.on && self.gain <= 0.0) {
            return;
        }
        if let Err(why) = self.fill() {
            eprintln!("Плеер: {why}");
            self.speaker = None;
            let since = *self.lost.get_or_insert_with(Instant::now);
            if since.elapsed() > PATIENCE {
                self.finish(End::Mute);
            }
        }
    }

    fn fill(&mut self) -> Result<()> {
        let Some(rate) = self.reader.as_ref().map(|reader| reader.rate) else {
            return Ok(());
        };
        if self.look.elapsed() > MOVED {
            self.look = Instant::now();
            if self.speaker.as_ref().is_some_and(Speaker::is_moved) {
                self.speaker = None;
            }
        }
        if self.speaker.is_none() {
            self.speaker = Some(Speaker::open(rate)?);
            self.lost = None;
        }
        let queued = match &self.speaker {
            Some(speaker) => speaker.queued()? as usize,
            None => 0,
        };
        let want = ((AHEAD * rate as f32) as usize).saturating_sub(queued);
        self.prepare(want);
        let piece: Vec<Frame> = self.ready.drain(..want.min(self.ready.len())).collect();
        let piece = self.ramp(piece, rate);
        if !piece.is_empty() {
            self.levels.push_back((piece.len(), level(&piece)));
        }
        let Some(speaker) = &mut self.speaker else {
            return Ok(());
        };
        speaker.write(&piece)?;
        speaker.start()?;
        self.going |= self.on && !piece.is_empty();
        let empty = self.read && self.ready.is_empty() && queued == 0 && piece.is_empty();
        if !self.on && self.gain <= 0.0 {
            // Пауза: громкость уже сошла на нет, остальное подождёт в памяти.
            self.settle(queued + piece.len());
        } else if empty {
            self.finish(End::Done);
        }
        Ok(())
    }

    /// Дождаться, пока прозвучит затихание, и остановить колонки.
    fn settle(&mut self, queued: usize) {
        if let Some(speaker) = &mut self.speaker {
            std::thread::sleep(Duration::from_secs_f32(
                (queued as f32 / speaker.rate as f32).min(0.2),
            ));
            speaker.stop();
        }
        self.levels.clear();
    }

    /// Прочитать и растянуть столько, чтобы хватило на `want` мигов.
    fn prepare(&mut self, want: usize) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        let mut raw = Vec::new();
        while self.ready.len() < want {
            while !self.read && self.stretch.is_hungry() {
                raw.clear();
                match reader.next(&mut raw) {
                    Ok(more) => self.read = !more,
                    // Файл испорчен посередине: доигрываем то, что прочитали.
                    Err(why) => {
                        eprintln!("Плеер: {why}");
                        self.read = true;
                    }
                }
                self.stretch.feed(&raw);
            }
            let gone = self.stretch.take(&mut self.ready, self.read);
            self.at += gone / f64::from(reader.rate);
            if gone == 0.0 {
                break;
            }
        }
    }

    /// Громкость плавно идёт к нужной: ни пауза, ни ползунок не щёлкают.
    fn ramp(&mut self, mut piece: Vec<Frame>, rate: u32) -> Vec<Frame> {
        let to = if self.on { loudness(self.volume) } else { 0.0 };
        let step = 1.0 / (RAMP * rate as f32);
        let mut used = piece.len();
        for (n, frame) in piece.iter_mut().enumerate() {
            self.gain += (to - self.gain).clamp(-step, step);
            *frame = frame.map(|v| v * self.gain);
            if !self.on && self.gain <= 0.0 {
                used = n + 1;
                break;
            }
        }
        // Нетронутое возвращается в очередь: после паузы запись продолжится с этого слова.
        let rest = piece.split_off(used);
        self.ready.splice(0..0, rest);
        piece
    }

    /// Рассказать окну, где мы.
    fn report(&mut self) {
        let (rate, secs) = self
            .reader
            .as_ref()
            .map_or((48_000, 0.0), |reader| (reader.rate, reader.secs));
        let queued = self.speaker.as_ref().and_then(|s| s.queued().ok());
        let queued = queued.unwrap_or(0) as usize;
        let mut inside: usize = self.levels.iter().map(|(count, _)| count).sum();
        while self.levels.len() > 1 && inside - self.levels[0].0 >= queued.max(1) {
            inside -= self.levels[0].0;
            self.levels.pop_front();
        }
        let waiting = (queued + self.ready.len()) as f64 / f64::from(rate);
        let at = self.at - waiting * f64::from(self.speed);
        let now = Heard {
            turn: self.turn,
            at: at.max(0.0) as f32,
            secs,
            level: self.levels.front().map_or(0.0, |(_, level)| *level),
            going: self.going,
            end: self.end,
        };
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let was = std::mem::replace(&mut *heard, now);
        drop(heard);
        if now.going && !(was.going && was.turn == now.turn) {
            // Окно может спать свёрнутым, а ответа «играет» уже ждут.
            self.bell.ring();
        }
    }
}

/// Ползунок громкости для уха: половина ползунка звучит вдвое тише, а не чуть тише.
fn loudness(at: f32) -> f32 {
    at.clamp(0.0, 1.0).powf(1.8)
}
