//! Звонок будильника и таймера: звук, который повторяется, пока хозяин не скажет «стоп» или не
//! нажмёт в окне. Обычная реплика звучит один раз, и её легко пропустить.
//!
//! Звук крейт не играет сам: удары уходят в [`Horn`]. Поток живёт, только пока звенит. Окно
//! подписывается через [`Ring::said`], а кнопка в нём зовёт [`Ring::hush`].

mod ear;
mod tone;
mod words;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_voice::{Manner, SoundProbe};

pub(crate) use ear::{RingEar, Sifted};
pub(crate) use words::{got_it, is_echo};

/// Удар раз в столько.
const PERIOD: Duration = Duration::from_secs(2);
/// Столько ударов без ответа, около двух минут, и хозяина, видимо, нет.
const STRIKES: u32 = 60;
/// Удары, которые ждали чужого голоса, звонок бесконечным не делают.
const LONGEST: Duration = Duration::from_mins(4);
/// Удар ждёт, пока хозяин договорит, но не дольше: телевизор говорит без конца.
const OWNER_WAIT: Duration = Duration::from_secs(4);
/// Столько же самое большее ждёт он и голоса Альфреда.
const VOICE_WAIT: Duration = Duration::from_secs(20);
/// Громкость первого удара и предел, в долях размаха; каждый следующий удар громче.
const QUIET: f32 = 0.12;
const LOUD: f32 = 0.5;
const GROWS: f32 = 1.12;
/// Как часто поток звонка смотрит, не заговорили ли. «Стоп» будит его сразу.
const TICK: Duration = Duration::from_millis(50);

/// Динамик звонка.
pub trait Horn: Send {
    /// Поставить звук в очередь, не дожидаясь его конца: PCM 16 бит, моно, 16 кГц.
    fn play(&mut self, pcm: &[i16]);
    /// Оборвать звук сразу.
    fn stop(&mut self);
}

/// Что звенит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingWhat {
    /// Будильник.
    Alarm,
    /// Таймер.
    Timer,
}

/// Что со звонком.
#[derive(Clone, PartialEq, Eq)]
pub enum RingNews {
    /// Зазвенел. Пока звенит, может прийти и второй раз: сработало следующее.
    Started {
        /// Что звенит.
        what: RingWhat,
        /// Текст: «Таймер сработал.», «Пора вставать».
        text: Box<str>,
    },
    /// Хозяин его погасил: словом или в окне.
    Hushed,
    /// Звенел до предела, и никто не отозвался.
    Missed,
}

/// Текст написал хозяин: в журнал он не идёт.
impl std::fmt::Debug for RingNews {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Started { what, .. } => write!(f, "Started({what:?})"),
            Self::Hushed => f.write_str("Hushed"),
            Self::Missed => f.write_str("Missed"),
        }
    }
}

/// Что звонок знает о комнате.
pub struct Around {
    /// Громкость голоса: «говори тише» относится и к звонку.
    pub manner: Manner,
    /// Звучит ли голос Альфреда: удары его ждут.
    pub voice: Option<SoundProbe>,
    /// Занят ли хозяин игрой или звонком: тогда удары остаются тихими.
    pub busy: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Открыть динамик. `None`: сейчас не вышло, следующий удар попробует снова.
type Open = Box<dyn Fn() -> Option<Box<dyn Horn>> + Send + Sync>;
type Hears = Arc<dyn Fn(&RingNews) + Send + Sync>;
type Now = Box<dyn Fn() -> Instant + Send + Sync>;

/// Звонок. Копии это один и тот же звонок.
#[derive(Clone)]
pub struct Ring(Arc<Inner>);

struct Inner {
    open: Open,
    around: Around,
    state: Mutex<State>,
    wake: Condvar,
    hears: Mutex<Vec<Hears>>,
    /// Говорит ли сейчас хозяин.
    owner: AtomicBool,
    clock: Now,
    tick: Duration,
}

#[derive(Default)]
struct State {
    /// Номер звонка: поток прежнего по нему узнаёт, что его сменили.
    run: u64,
    on: Option<(RingWhat, Box<str>)>,
}

impl std::fmt::Debug for Ring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ring")
            .field("on", &self.is_on())
            .finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ring {
    /// Звонок, который пока молчит. Динамик `open` открывается, когда он зазвенит.
    pub fn new(
        around: Around,
        open: impl Fn() -> Option<Box<dyn Horn>> + Send + Sync + 'static,
    ) -> Self {
        Self::with_time(around, Box::new(open), Box::new(Instant::now), TICK)
    }

    fn with_time(around: Around, open: Open, clock: Now, tick: Duration) -> Self {
        Self(Arc::new(Inner {
            open,
            around,
            state: Mutex::default(),
            wake: Condvar::new(),
            hears: Mutex::default(),
            owner: AtomicBool::new(false),
            clock,
            tick,
        }))
    }

    /// Рассказывать о звонке: так окно узнаёт, что показать. Зовут с чужого потока, ждать в `hears`
    /// нельзя, а гасить звонок можно.
    pub fn said(&self, hears: impl Fn(&RingNews) + Send + Sync + 'static) {
        lock(&self.0.hears).push(Arc::new(hears));
    }

    /// Зазвенеть. Уже звенит: дальше звенит новое, с начала.
    pub fn start(&self, what: RingWhat, text: &str) {
        let run = {
            let mut s = lock(&self.0.state);
            s.run += 1;
            s.on = Some((what, text.into()));
            s.run
        };
        self.0.wake.notify_all();
        self.0.tell(&RingNews::Started {
            what,
            text: text.into(),
        });
        let inner = Arc::clone(&self.0);
        let spawned = std::thread::Builder::new()
            .name("alfred-ring".into())
            .spawn(move || inner.toll(run));
        if spawned.is_err() {
            self.0.missed(run);
        }
    }

    /// Смолкнуть сразу. `false`: и так было тихо.
    pub fn hush(&self) -> bool {
        self.quiet().is_some()
    }

    /// Смолкнуть и сказать, что звенело.
    pub fn quiet(&self) -> Option<(RingWhat, Box<str>)> {
        let was = lock(&self.0.state).on.take()?;
        self.0.wake.notify_all();
        self.0.tell(&RingNews::Hushed);
        Some(was)
    }

    /// Звенит ли.
    #[must_use]
    pub fn is_on(&self) -> bool {
        lock(&self.0.state).on.is_some()
    }

    /// Напечатанная фраза или фраза с кнопки, если она о звонке: он смолкает. `true`: больше в ней
    /// ничего нет.
    pub(crate) fn takes(&self, phrase: &str) -> bool {
        let is_off = matches!(words::off(phrase), words::Off::Whole | words::Off::Heard);
        self.is_on() && is_off && self.hush()
    }

    /// Говорит ли сейчас хозяин: удары его ждут.
    fn owner_speaks(&self, on: bool) {
        self.0.owner.store(on, Ordering::Relaxed);
    }
}

impl Inner {
    fn tell(&self, news: &RingNews) {
        // Список отпускается до вызова: из него могут позвать сам звонок.
        let hears = lock(&self.hears).clone();
        for hear in hears {
            hear(news);
        }
    }

    fn is_mine(&self, run: u64) -> bool {
        let s = lock(&self.state);
        s.run == run && s.on.is_some()
    }

    /// Никто не отозвался. Погасили в последний миг: значит, отозвались.
    fn missed(&self, run: u64) {
        let gave_up = {
            let mut s = lock(&self.state);
            s.run == run && s.on.take().is_some()
        };
        if gave_up {
            self.tell(&RingNews::Missed);
        }
    }

    /// Звенеть, пока это звонок номер `run`.
    fn toll(&self, run: u64) {
        let mut horn = (self.open)();
        let mut strikes = Strikes::new((self.clock)());
        let mut talked = false;
        while self.is_mine(run) {
            let voice = self.around.voice.as_ref().and_then(|p| p()) == Some(true);
            let owner = self.owner.load(Ordering::Relaxed);
            let talks = voice || owner;
            // Заговорили посреди удара: он обрывается, и слово слышно чисто.
            if talks
                && !talked
                && let Some(horn) = &mut horn
            {
                horn.stop();
            }
            talked = talks;
            match strikes.next((self.clock)(), voice, owner) {
                Act::Wait => {}
                Act::Enough => {
                    self.missed(run);
                    break;
                }
                Act::Strike => {
                    let level = strikes.level((self.around.busy)());
                    let loud = f32::from(self.around.manner.loud()) / 100.0;
                    horn = horn.or_else(|| (self.open)());
                    if let Some(horn) = &mut horn {
                        horn.play(&tone::strike(level * loud));
                    }
                }
            }
            let s = lock(&self.state);
            let mine = |s: &mut State| s.run == run && s.on.is_some();
            // Ждём шага или отбоя: он будит сразу.
            drop(self.wake.wait_timeout_while(s, self.tick, mine));
        }
        if let Some(horn) = &mut horn {
            horn.stop();
        }
    }
}

/// Что делать в этот миг.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Wait,
    Strike,
    Enough,
}

/// Когда бить и как громко.
#[derive(Debug)]
struct Strikes {
    began: Instant,
    due: Instant,
    count: u32,
    level: f32,
    owner: Option<Instant>,
    voice: Option<Instant>,
}

impl Strikes {
    const fn new(now: Instant) -> Self {
        Self {
            began: now,
            due: now,
            count: 0,
            level: QUIET,
            owner: None,
            voice: None,
        }
    }

    /// `voice`: звучит голос Альфреда; `owner`: говорит хозяин.
    fn next(&mut self, now: Instant, voice: bool, owner: bool) -> Act {
        self.voice = voice.then(|| self.voice.unwrap_or(now));
        self.owner = owner.then(|| self.owner.unwrap_or(now));
        let lasts = |since: Option<Instant>, most| since.is_some_and(|s| now - s < most);
        if now < self.due {
            return Act::Wait;
        }
        if self.count >= STRIKES || now - self.began >= LONGEST {
            return Act::Enough;
        }
        if lasts(self.voice, VOICE_WAIT) || lasts(self.owner, OWNER_WAIT) {
            return Act::Wait;
        }
        self.count += 1;
        self.due = now + PERIOD;
        Act::Strike
    }

    /// Громкость этого удара. Пока хозяин занят, она не растёт.
    fn level(&mut self, busy: bool) -> f32 {
        if busy {
            return QUIET;
        }
        let now = self.level;
        self.level = (now * GROWS).min(LOUD);
        now
    }
}

#[cfg(test)]
mod tests;
