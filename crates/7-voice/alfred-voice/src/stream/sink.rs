//! Приёмник звука. Устройства вывода здесь нет: его подключит слой Windows.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::Manner;

/// Куда уходит звук синтезатора.
///
/// `play_pcm16` вызывается из потока сокета, поэтому обязан быть быстрым:
/// положить в кольцевой буфер устройства и вернуться, не ждать воспроизведения.
pub trait AudioSink: Send {
    /// Порция PCM 16 бит, little-endian, моно (16 кГц при `pcm_16000`).
    fn play_pcm16(&mut self, samples: &[u8]);
    /// Сбросить очередь воспроизведения немедленно. Идемпотентно.
    fn stop(&mut self);
    /// Звук ещё не доигран. `None` — приёмник этого не знает.
    fn is_playing(&self) -> Option<bool> {
        None
    }
    /// Динамика нет, говорить некуда.
    fn is_absent(&self) -> bool {
        false
    }
    /// Начинается новая реплика: потеря прошлой к ней не относится.
    fn fresh(&mut self) {}
    /// Последнее сказанное не доиграло: динамик пропал.
    fn is_lost(&self) -> bool {
        false
    }
}

/// Приёмник вместе с мигом, до которого он занят уже отданным звуком.
#[derive(Debug)]
pub(super) struct Line<S> {
    pub(super) sink: S,
    ends: Option<Instant>,
    manner: Manner,
    /// Половина отсчёта из прошлой порции.
    odd: Option<u8>,
}

/// Байт PCM в секунде: 16 кГц, 16 бит, моно.
const BYTES_PER_SEC: u64 = 32_000;

/// Сколько звучит столько байт.
pub(super) fn length(bytes: usize) -> Duration {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    Duration::from_micros(bytes.saturating_mul(1_000_000) / BYTES_PER_SEC)
}

impl<S: AudioSink> Line<S> {
    pub(super) const fn new(sink: S, manner: Manner) -> Self {
        Self {
            sink,
            ends: None,
            manner,
            odd: None,
        }
    }

    /// Отдать порцию звука; она зазвучит в возвращённый миг, когда кончится отданное раньше.
    pub(super) fn play(&mut self, pcm: &[u8]) -> Instant {
        let now = Instant::now();
        let begins = self.ends.map_or(now, |ends| ends.max(now));
        self.ends = Some(begins + length(pcm.len()));
        let softer = self.manner.soften(pcm, &mut self.odd);
        self.sink.play_pcm16(softer.as_deref().unwrap_or(pcm));
        begins
    }

    /// Начинается новая реплика.
    pub(super) fn fresh(&mut self) {
        self.odd = None;
        self.sink.fresh();
    }

    pub(super) fn stop(&mut self) {
        self.ends = None;
        self.odd = None;
        self.sink.stop();
    }
}

/// Выбрасывает звук.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullSink;

impl AudioSink for NullSink {
    fn play_pcm16(&mut self, _samples: &[u8]) {}
    fn stop(&mut self) {}
    fn is_playing(&self) -> Option<bool> {
        Some(false)
    }
}

#[derive(Debug, Default)]
struct VecInner {
    data: Vec<u8>,
    frames: usize,
    stops: usize,
}

/// Копит звук в памяти; клоны делят одно хранилище (для тестов).
#[derive(Debug, Default, Clone)]
pub struct VecSink(Arc<Mutex<VecInner>>);

impl VecSink {
    fn inner(&self) -> std::sync::MutexGuard<'_, VecInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Все принятые байты по порядку.
    pub fn data(&self) -> Vec<u8> {
        self.inner().data.clone()
    }
    /// Сколько порций принято.
    pub fn frames(&self) -> usize {
        self.inner().frames
    }
    /// Сколько раз вызвали `stop`.
    pub fn stops(&self) -> usize {
        self.inner().stops
    }
}

impl AudioSink for VecSink {
    fn play_pcm16(&mut self, samples: &[u8]) {
        let mut g = self.inner();
        g.data.extend_from_slice(samples);
        g.frames += 1;
    }
    fn stop(&mut self) {
        self.inner().stops += 1;
    }
}
