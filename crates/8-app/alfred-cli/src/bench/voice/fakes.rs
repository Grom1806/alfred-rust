//! Поддельные слух и речь для замера: распознаватель по имени файла и синтезатор с кэшем.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use alfred_ear::{EarError, FRAME, Recognizer, VadConfig};
use alfred_voice::{PhraseCache, Tts, VoiceError, is_stock};

/// Звук-заглушка для кэша: 100 мс тишины.
const STUB_PCM: [u8; 3200] = [0; 3200];

/// Отставание живого слуха от звука: слово появляется в гипотезе не сразу после его конца.
const HEARING_LAG: usize = 16 * 240;

/// Распознаватель, «слышащий» имя файла: слова раскрываются по ходу принятого звука с отставанием
/// [`HEARING_LAG`] (240 мс), как у потокового слуха.
pub(super) struct NameRec {
    words: Vec<String>,
    /// Сколько звука нужно принять, чтобы раскрыть все слова.
    total: usize,
    accepted: usize,
    cur: String,
}

impl NameRec {
    pub(super) fn new(name: &str, pcm: &[i16]) -> Self {
        let loud = |f: &[i16]| {
            let energy: f64 = f.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
            energy / f64::from(u32::try_from(FRAME).unwrap_or(1))
                > f64::from(VadConfig::default().min_energy)
        };
        let frames: Vec<bool> = pcm.chunks(FRAME).map(loud).collect();
        let first = frames.iter().position(|v| *v).unwrap_or(0);
        let last = frames.iter().rposition(|v| *v).unwrap_or(0);
        Self {
            words: name.split_whitespace().map(str::to_owned).collect(),
            total: (last + 1 - first) * FRAME + alfred_ear::PREROLL,
            accepted: 0,
            cur: String::new(),
        }
    }

    fn reveal(&mut self) {
        let n = self.words.len();
        let heard = self.accepted.saturating_sub(HEARING_LAG);
        let k = (n * heard).div_ceil(self.total.max(1)).min(n);
        self.cur = self.words[..k].join(" ");
    }
}

impl Recognizer for NameRec {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        self.accepted += pcm.len();
        self.reveal();
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        (!self.cur.is_empty()).then_some(self.cur.as_str())
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        let text = self.words.join(" ");
        self.reset();
        Ok((!text.is_empty()).then(|| text.into()))
    }
    fn reset(&mut self) {
        self.accepted = 0;
        self.cur.clear();
    }
}

/// Счётчики кэша звука за весь замер.
#[derive(Default)]
pub(super) struct CacheStats {
    pub(super) hits: AtomicUsize,
    pub(super) misses: AtomicUsize,
}

/// Синтезатор без сети и звука: настоящий кэш фраз во временной папке. Попадание отдаёт звук
/// сразу (замеряется настоящее чтение файла), промах «синтезирует» заглушку и кладёт её в кэш.
pub(super) struct BenchTts {
    cache: PhraseCache,
    stats: Arc<CacheStats>,
    stock: Option<String>,
    hit: Option<Duration>,
    armed: Option<String>,
    chunks: usize,
}

impl BenchTts {
    pub(super) fn new(cache: PhraseCache, stats: Arc<CacheStats>) -> Self {
        Self {
            cache,
            stats,
            stock: None,
            hit: None,
            armed: None,
            chunks: 0,
        }
    }

    fn stock_key(&self, text: &str) -> Option<String> {
        let t = text.trim();
        (self.stock.as_deref() == Some(t) && is_stock(t))
            .then(|| PhraseCache::key(t, "bench", "bench"))
    }
}

impl Tts for BenchTts {
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.hit = None;
        self.armed = None;
        self.chunks = 0;
        Ok(())
    }
    fn begin_for(&mut self, first_chunk: &str) -> Result<(), VoiceError> {
        self.begin()?;
        if let Some(key) = self.stock_key(first_chunk) {
            let t0 = Instant::now();
            if self.cache.get(&key).is_some() {
                self.hit = Some(t0.elapsed());
                self.stats.hits.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }
    fn set_stock(&mut self, text: Option<&str>) {
        self.stock = text.map(|t| t.trim().to_owned());
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.chunks += 1;
        if self.chunks == 1 && self.hit.is_none() {
            self.armed = self.stock_key(text);
            if self.armed.is_some() {
                self.stats.misses.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            self.armed = None;
        }
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        if let (Some(key), 1) = (self.armed.take(), self.chunks) {
            let _ = self.cache.put(&key, &STUB_PCM);
        }
        self.stock = None;
        Ok(())
    }
    fn stop(&mut self) {
        self.armed = None;
        self.stock = None;
    }
    fn first_audio_after(&self) -> Option<Duration> {
        self.hit
    }
}
