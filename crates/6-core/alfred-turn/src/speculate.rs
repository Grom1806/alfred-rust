//! Мозг заранее: отправить устойчивый частичный текст, пока хозяин договаривает.
//!
//! Ответ мозга только копится в буфере: ни исполнения, ни речи до финальной фразы.
//! Совпала финальная фраза — буфер уходит в `run_plan` (`BrainChunks::with_buffered`);
//! не совпала — ход прерывается и фраза идёт обычным путём. Чужой текст не спекулируется.

use std::time::{Duration, Instant};

use alfred_claude::{BrainError, BrainEvent, CliSession, TurnStats};
use alfred_domain::Origin;
use alfred_intent::Parser;

use crate::TurnConfig;

/// Наименьшее число слов в частичной фразе для спекуляции.
const MIN_WORDS: usize = 3;
/// Сколько попыток нужно, чтобы судить о доле лишних.
const MIN_ATTEMPTS: u32 = 10;
/// Предел ожидания конца прерванного хода.
const INTERRUPT_WAIT: Duration = Duration::from_secs(2);
/// Шаг ожидания события при дочитывании.
const DRAIN_STEP: Duration = Duration::from_millis(50);

/// Что делать с финальной фразой.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Фраза совпала: отдать эти события в `BrainChunks::with_buffered`, дальше читать живые.
    Reuse(Vec<BrainEvent>),
    /// Спекуляция не подошла (или её не было): отправить финальный текст как обычно.
    Fresh,
}

/// Счётчики для правила токенов хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpecStats {
    /// Сколько спекуляций начато.
    pub total: u32,
    /// Сколько из них выброшено зря.
    pub wasted: u32,
    /// Выключена ли спекуляция на сессию.
    pub disabled: bool,
}

#[derive(Debug)]
enum State {
    Idle,
    Running {
        prefix: Box<str>,
        buf: Vec<BrainEvent>,
        /// Ход уже закончен (`Done` или закрытие): прерывать нечего.
        ended: bool,
    },
}

/// Автомат спекулятивного хода; принадлежит вызывающему вместе с `CliSession`.
pub struct Speculator {
    parser: Parser,
    state: State,
    stats: SpecStats,
    /// Итог последней выброшенной спекуляции: токены потрачены зря.
    wasted: Option<TurnStats>,
}

use alfred_fuzzy::tidy as normalize;

impl Speculator {
    /// Новый автомат; при `cfg.speculate == false` он сразу выключен.
    #[must_use]
    pub fn new(cfg: &TurnConfig) -> Self {
        Self {
            parser: Parser::default(),
            state: State::Idle,
            stats: SpecStats {
                disabled: !cfg.speculate,
                ..SpecStats::default()
            },
            wasted: None,
        }
    }

    /// Счётчики спекуляций.
    #[must_use]
    pub const fn stats(&self) -> SpecStats {
        self.stats
    }

    /// Забрать итог выброшенной спекуляции (один раз): нужен учёту токенов.
    pub const fn take_wasted(&mut self) -> Option<TurnStats> {
        self.wasted.take()
    }

    /// Идёт ли сейчас спекулятивный ход.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    /// Устойчивая частичная фраза. Возвращает `true`, если мозгу отправлена спекуляция.
    ///
    /// Условия: голос хозяина, код фразу не разбирает, ≥ 3 слов, другой спекуляции нет.
    pub fn on_stable_partial(
        &mut self,
        text: &str,
        origin: Origin,
        session: &mut CliSession,
    ) -> Result<bool, BrainError> {
        if self.stats.disabled
            || self.is_running()
            || !matches!(origin, Origin::Owner { .. })
            || text.split_whitespace().count() < MIN_WORDS
            || self.parser.parse(text).is_some()
        {
            return Ok(false);
        }
        session.send(text)?;
        self.stats.total += 1;
        self.state = State::Running {
            prefix: text.into(),
            buf: Vec::new(),
            ended: false,
        };
        Ok(true)
    }

    /// Забрать пришедшие события спекулятивного хода, не ожидая.
    pub fn poll(&mut self, session: &mut CliSession) {
        let State::Running { buf, ended, .. } = &mut self.state else {
            return;
        };
        while !*ended {
            match session.recv_timeout(Duration::ZERO) {
                Ok(ev) => {
                    *ended = matches!(ev, BrainEvent::Done(_) | BrainEvent::Closed);
                    buf.push(ev);
                }
                Err(BrainError::Timeout) => break,
                Err(_) => *ended = true,
            }
        }
    }

    /// Финальная фраза: переиспользовать спекуляцию или прервать её.
    pub fn on_final(&mut self, final_text: &str, session: &mut CliSession) -> Decision {
        self.poll(session);
        let State::Running { prefix, buf, ended } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return Decision::Fresh;
        };
        let failed = buf
            .iter()
            .any(|e| matches!(e, BrainEvent::Done(s) if s.is_error));
        if !failed && normalize(&prefix) == normalize(final_text) {
            return Decision::Reuse(buf);
        }
        self.stats.wasted += 1;
        self.wasted = buf.iter().rev().find_map(|e| match e {
            BrainEvent::Done(s) => Some(*s),
            _ => None,
        });
        if self.stats.total >= MIN_ATTEMPTS && self.stats.wasted * 10 > self.stats.total * 3 {
            self.stats.disabled = true;
        }
        if !ended && session.interrupt().is_ok() {
            let tail = Self::drain(session);
            self.wasted = tail.or(self.wasted);
        }
        Decision::Fresh
    }

    /// Дочитать прерванный ход до `Done`/закрытия или предела ожидания; вернуть итог, если он пришёл.
    fn drain(session: &mut CliSession) -> Option<TurnStats> {
        let started = Instant::now();
        while started.elapsed() < INTERRUPT_WAIT {
            match session.recv_timeout(DRAIN_STEP) {
                Ok(BrainEvent::Done(s)) => return Some(s),
                Ok(BrainEvent::Closed) => return None,
                Ok(_) | Err(BrainError::Timeout) => {}
                Err(_) => return None,
            }
        }
        None
    }
}
