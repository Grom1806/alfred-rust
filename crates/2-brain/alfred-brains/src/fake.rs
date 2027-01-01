//! Поддельный мозг со сценарием по времени: для тестов обёрток и замера `--bench-brain`.
//!
//! Событие сценария выдаётся не раньше своего срока от начала хода, поэтому замеры стадий
//! похожи на настоящие, а деньги и сеть не нужны.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, TurnStats};

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::ModelError;

/// Сценарий хода: срок от начала хода и событие.
pub type Script = Vec<(Duration, BrainEvent)>;

/// Как подделка отвечает на запрос.
pub type Responder = Box<dyn FnMut(&BrainRequest) -> Script + Send>;

/// Общие счётчики подделки: их можно оставить в тесте и после того, как мозг уехал в обёртку.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// Сколько раз ход начинали.
    pub starts: Arc<AtomicUsize>,
    /// Сколько раз ход прерывали.
    pub interrupts: Arc<AtomicUsize>,
    /// Сколько раз ход отпускали (`release`).
    pub releases: Arc<AtomicUsize>,
    /// Сколько раз сказали, что дело кончено (`deed_over`).
    pub deeds: Arc<AtomicUsize>,
    /// Сколько раз велели подняться заранее (`warm`).
    pub warms: Arc<AtomicUsize>,
    /// Сколько раз отпустили процессы (`rest`).
    pub rests: Arc<AtomicUsize>,
    /// Запросы, как их увидела подделка.
    pub requests: Arc<Mutex<Vec<BrainRequest>>>,
}

impl Probe {
    /// Число начатых ходов.
    #[must_use]
    pub fn starts(&self) -> usize {
        self.starts.load(Ordering::SeqCst)
    }

    /// Число отпусканий хода.
    #[must_use]
    pub fn releases(&self) -> usize {
        self.releases.load(Ordering::SeqCst)
    }

    /// Сколько раз дело объявляли конченным.
    #[must_use]
    pub fn deeds(&self) -> usize {
        self.deeds.load(Ordering::SeqCst)
    }

    /// Сколько раз велели подняться заранее.
    #[must_use]
    pub fn warms(&self) -> usize {
        self.warms.load(Ordering::SeqCst)
    }

    /// Сколько раз отпустили процессы.
    #[must_use]
    pub fn rests(&self) -> usize {
        self.rests.load(Ordering::SeqCst)
    }

    /// Число прерываний.
    #[must_use]
    pub fn interrupts(&self) -> usize {
        self.interrupts.load(Ordering::SeqCst)
    }

    /// Копия принятых запросов.
    #[must_use]
    pub fn requests(&self) -> Vec<BrainRequest> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Мозг по сценарию.
pub struct ScriptedBrain {
    name: Box<str>,
    trust: Trust,
    responder: Responder,
    queue: VecDeque<(Instant, BrainEvent)>,
    probe: Probe,
    fail_start: bool,
}

impl ScriptedBrain {
    /// Мозг, отвечающий на любой запрос одним и тем же сценарием.
    #[must_use]
    pub fn fixed(name: &str, trust: Trust, script: Script) -> (Self, Probe) {
        Self::with(name, trust, Box::new(move |_| script.clone()))
    }

    /// Мозг с ответом, зависящим от запроса.
    #[must_use]
    pub fn with(name: &str, trust: Trust, responder: Responder) -> (Self, Probe) {
        let probe = Probe::default();
        let b = Self {
            name: name.into(),
            trust,
            responder,
            queue: VecDeque::new(),
            probe: probe.clone(),
            fail_start: false,
        };
        (b, probe)
    }

    /// Мозг, который не запускается.
    #[must_use]
    pub fn failing(mut self) -> Self {
        self.fail_start = true;
        self
    }
}

/// Сценарий: куски текста с задержками, затем успешное `Done` с расходом токенов.
#[must_use]
pub fn text_script(first: Duration, text: &str, tokens: (u64, u64)) -> Script {
    let mut v: Script = text
        .split_inclusive('\n')
        .enumerate()
        .map(|(i, l)| {
            (
                first + Duration::from_millis(8 * i as u64),
                BrainEvent::TextDelta(l.into()),
            )
        })
        .collect();
    let end = v.last().map_or(first, |(t, _)| *t) + Duration::from_millis(5);
    v.push((
        end,
        BrainEvent::Done(TurnStats {
            input_tokens: tokens.0,
            output_tokens: tokens.1,
            ..TurnStats::default()
        }),
    ));
    v
}

impl Brain for ScriptedBrain {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        self.probe.starts.fetch_add(1, Ordering::SeqCst);
        if self.fail_start {
            return Err(ModelError::NoProvider);
        }
        self.probe
            .requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(req.clone());
        let t0 = Instant::now();
        self.queue = (self.responder)(req)
            .into_iter()
            .map(|(d, e)| (t0 + d, e))
            .collect();
        Ok(())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let now = Instant::now();
        match self.queue.front() {
            None => {
                std::thread::sleep(timeout.min(Duration::from_millis(5)));
                None
            }
            Some((at, _)) if *at <= now => self.queue.pop_front().map(|(_, e)| e),
            Some((at, _)) => {
                let wait = *at - now;
                if wait <= timeout {
                    std::thread::sleep(wait);
                    self.queue.pop_front().map(|(_, e)| e)
                } else {
                    std::thread::sleep(timeout);
                    None
                }
            }
        }
    }

    fn release(&mut self) {
        // Хвост хода отпущен: подделка, как тёплая сессия, дочитает его в фоне.
        self.probe.releases.fetch_add(1, Ordering::SeqCst);
        self.queue.clear();
    }

    fn deed_over(&mut self) {
        self.probe.deeds.fetch_add(1, Ordering::SeqCst);
    }

    fn warm(&mut self, _: &str) {
        self.probe.warms.fetch_add(1, Ordering::SeqCst);
    }

    fn rest(&mut self) {
        self.probe.rests.fetch_add(1, Ordering::SeqCst);
    }

    fn recalls(&self) -> bool {
        !self.fail_start && self.probe.starts() > 0
    }

    fn interrupt(&mut self) {
        self.probe.interrupts.fetch_add(1, Ordering::SeqCst);
        // Настоящий мозг после прерывания закрывает ход: `Done` приходит сразу.
        self.queue.clear();
        self.queue.push_back((
            Instant::now(),
            BrainEvent::Done(TurnStats {
                is_error: true,
                ..TurnStats::default()
            }),
        ));
    }

    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: self.name.clone(),
            trust: self.trust,
            ctx_tokens: 1000,
        }
    }
}
