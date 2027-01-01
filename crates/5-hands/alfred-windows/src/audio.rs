//! Микрофон и динамик через WASAPI: безопасный API.
//!
//! Вся работа с COM и `unsafe` — в `sys/wasapi.rs`; здесь чистая логика (конвейер
//! микрофона, очередь и подача динамика), которая тестируется на любой ОС.
//! На других ОС [`MicStream`] и [`PcmPlayer`] отдают [`AudioError::Unavailable`].

// Конвейер и подача нужны только потокам Windows; на других ОС их проверяют лишь тесты.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::echo::Echo;
use crate::level::{MicLevel, VoiceLevel};
use crate::resample::{DeviceFormat, Resampler, f32_to_i16, from_mono_f32, to_mono_f32};

/// Частота, в которую приводится микрофон, Гц.
pub const MIC_RATE: u32 = 16_000;
/// Длина кадра микрофона: 20 мс при 16 кГц.
pub const MIC_FRAME: usize = 320;
/// Предел очереди динамика, секунд звука (лишнее отбрасывается). Синтезатор присылает звук быстрее,
/// чем он звучит, поэтому предел это длина ответа: при 30 секундах длинный ответ обрывался. Память
/// занимает только то, что ждёт: десять минут это 19 МБ.
const MAX_QUEUE_SECS: usize = 600;

/// Ошибка звукового слоя.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// Звук недоступен на этой ОС.
    #[error("звук недоступен на этой ОС")]
    Unavailable,
    /// Нет устройства по умолчанию.
    #[error("нет устройства звука по умолчанию")]
    NoDevice,
    /// Формат устройства не поддержан.
    #[error("формат устройства не поддержан")]
    Format,
    /// Windows не пускает к звуку (у микрофона это Параметры, Конфиденциальность).
    #[error("Windows не даёт доступ")]
    Denied,
    /// Отказ системного вызова.
    #[error("отказ звука на шаге {stage}: 0x{code:08X}")]
    Os {
        /// Шаг, на котором случился отказ.
        stage: &'static str,
        /// Код `HRESULT`.
        code: u32,
    },
}

/// Настройки микрофона.
#[derive(Debug, Clone, Copy, Default)]
pub struct MicConfig {
    /// Открывать как «связь» (роль и категория Communications). Windows может применить
    /// эхо- и шумоподавление драйвера, но на всё время приглушает видео, игры и прочий звук, а
    /// микрофон Альфреда открыт всегда. Поэтому обычно выключено.
    pub communications: bool,
}

/// Настройки динамика.
#[derive(Debug, Clone, Copy)]
pub struct PlayerConfig {
    /// Частота входа, Гц (16 000, 22 050 или 24 000; подойдёт любая).
    pub src_rate: u32,
    /// Открывать как «связь» (чтобы эхоподавление микрофона видело этот поток).
    pub communications: bool,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            src_rate: 16_000,
            communications: false,
        }
    }
}

/// Конвейер микрофона: пакеты устройства → моно 16 кГц `i16` → кадры по 20 мс в канал.
/// Выделение — только на сам кадр (`Box<[i16]>`), остальные буферы переиспользуются.
pub(crate) struct MicPipeline {
    fmt: DeviceFormat,
    rs: Resampler,
    mono: Vec<f32>,
    res: Vec<f32>,
    pending: Vec<i16>,
    tx: SyncSender<Box<[i16]>>,
    drops: Arc<AtomicU64>,
    level: MicLevel,
    echo: Option<Echo>,
    /// Сколько отсчётов в `pending` уже очищено от звука динамиков.
    clean: usize,
}

impl MicPipeline {
    pub(crate) fn new(
        fmt: DeviceFormat,
        tx: SyncSender<Box<[i16]>>,
        drops: Arc<AtomicU64>,
    ) -> Self {
        Self {
            fmt,
            rs: Resampler::new(fmt.rate, MIC_RATE),
            mono: Vec::with_capacity(4096),
            res: Vec::with_capacity(2048),
            pending: Vec::with_capacity(MIC_FRAME * 4),
            tx,
            drops,
            level: MicLevel::new(MIC_RATE),
            echo: None,
            clean: 0,
        }
    }

    /// Вычитать звук динамиков; `None` оставляет микрофон как есть.
    pub(crate) fn set_echo(&mut self, echo: Option<Echo>) {
        self.echo = echo;
    }

    /// Куда складывать звук динамиков.
    pub(crate) fn echo(&mut self) -> Option<&mut Echo> {
        self.echo.as_mut()
    }

    /// Принять пакет. `silent` — устройство пометило пакет тишиной (байты не читаем).
    /// Возвращает `false`, когда получатель закрыт и работать дальше незачем.
    pub(crate) fn push(&mut self, bytes: &[u8], frames: usize, silent: bool) -> bool {
        self.mono.clear();
        if silent {
            self.mono.resize(frames, 0.0);
        } else {
            to_mono_f32(self.fmt.sample, self.fmt.channels, bytes, &mut self.mono);
        }
        self.res.clear();
        self.rs.process(&self.mono, &mut self.res);
        self.pending.extend(self.res.iter().map(|&x| f32_to_i16(x)));
        match &mut self.echo {
            Some(echo) => self.clean += echo.clean(&mut self.pending[self.clean..]),
            None => self.clean = self.pending.len(),
        }
        while self.clean >= MIC_FRAME {
            let frame: Box<[i16]> = self.pending[..MIC_FRAME].into();
            self.pending.drain(..MIC_FRAME);
            self.clean -= MIC_FRAME;
            self.level.push(&frame);
            match self.tx.try_send(frame) {
                Ok(()) => {}
                // Очередь полна: выбросить самый старый нельзя, роняем новый и считаем.
                Err(TrySendError::Full(_)) => {
                    self.drops.fetch_add(1, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => return false,
            }
        }
        true
    }
}

/// Очередь выборок динамика (в частоте входа) и сигнал сброса.
pub(crate) struct PlayQueue {
    samples: Mutex<VecDeque<i16>>,
    flush: AtomicBool,
    /// Звук ещё не доигран (в очереди или в буфере устройства).
    sounding: AtomicBool,
    /// Динамика в системе нет.
    absent: AtomicBool,
    /// Сказанное не доиграло: динамик пропал или замер.
    lost: AtomicBool,
    /// Когда устройство в последний раз взяло звук (или звук появился после тишины).
    fed: Mutex<Instant>,
    /// Сколько ждать замершее устройство: дольше оно уже не звучит.
    stall: Duration,
    cap: usize,
}

/// Устройство берёт звук много раз в секунду; за это время успевает и открыться новое.
const STALL: Duration = Duration::from_secs(10);

impl PlayQueue {
    pub(crate) fn new(src_rate: u32) -> Self {
        Self {
            samples: Mutex::new(VecDeque::new()),
            flush: AtomicBool::new(false),
            sounding: AtomicBool::new(false),
            absent: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            fed: Mutex::new(Instant::now()),
            stall: STALL,
            cap: src_rate as usize * MAX_QUEUE_SECS,
        }
    }

    /// Дописать PCM16 little-endian; `carry` хранит непарный байт между вызовами.
    pub(crate) fn push_bytes(&self, carry: &mut Option<u8>, bytes: &[u8]) {
        let mut q = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        self.drop_stalled(&mut q);
        if self.lost.load(Ordering::Acquire) {
            // Начало пропало: хвост без него не нужен, реплику повторят целиком.
            return;
        }
        let mut rest = bytes;
        if let (Some(lo), Some((&hi, tail))) = (carry.take(), rest.split_first()) {
            q.push_back(i16::from_le_bytes([lo, hi]));
            rest = tail;
        } else if let Some(lo) = carry.take() {
            *carry = Some(lo);
        }
        let (pairs, tail) = rest.as_chunks::<2>();
        if let [b] = tail {
            *carry = Some(*b);
        }
        let room = self.cap.saturating_sub(q.len());
        q.extend(pairs.iter().take(room).map(|&p| i16::from_le_bytes(p)));
        if !q.is_empty() && !self.sounding.load(Ordering::Acquire) {
            self.touch();
            self.sounding.store(true, Ordering::Release);
        }
    }

    fn touch(&self) {
        *self.fed.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    /// Динамика нет: сказанное сейчас не должно прозвучать, когда он появится.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn discard(&self) {
        self.absent.store(true, Ordering::Release);
        // Динамик ищут каждую секунду: следующая попытка потерю не отменяет.
        let lost = self.sounding.load(Ordering::Acquire) || self.lost.load(Ordering::Acquire);
        self.clear();
        if lost {
            self.lost.store(true, Ordering::Release);
        }
    }

    /// Начинается новая реплика: потеря прошлой к ней не относится.
    pub(crate) fn fresh(&self) {
        let mut q = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        self.drop_stalled(&mut q);
        self.lost.store(false, Ordering::Release);
    }

    /// Динамик открыт.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn found(&self) {
        self.absent.store(false, Ordering::Release);
    }

    pub(crate) fn is_absent(&self) -> bool {
        self.absent.load(Ordering::Acquire)
    }

    /// Последнее сказанное не доиграло. Пока звучит, ещё неизвестно.
    pub(crate) fn is_lost(&self) -> bool {
        !self.is_sounding() && self.lost.load(Ordering::Acquire)
    }

    /// Очистить очередь и потребовать сброс у потока вывода.
    pub(crate) fn clear(&self) {
        self.samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.sounding.store(false, Ordering::Release);
        self.lost.store(false, Ordering::Release);
        self.flush.store(true, Ordering::Release);
    }

    /// Устройство доиграло своё: если и очередь пуста, звука больше нет. Проверка под тем же
    /// замком, что и запись: порция, пришедшая в этот миг, не потеряется.
    pub(crate) fn settle(&self) {
        let q = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        if q.is_empty() {
            self.sounding.store(false, Ordering::Release);
        }
    }

    /// Звучит ли ещё что-то. Замершее устройство не звучит, и недосказанное выбрасывается: его
    /// повторят, а ожившее устройство сыграло бы и остаток, и повтор.
    pub(crate) fn is_sounding(&self) -> bool {
        let mut q = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        self.drop_stalled(&mut q);
        self.sounding.load(Ordering::Acquire)
    }

    fn drop_stalled(&self, q: &mut VecDeque<i16>) {
        let fed = *self.fed.lock().unwrap_or_else(PoisonError::into_inner);
        if self.sounding.load(Ordering::Acquire) && fed.elapsed() >= self.stall {
            q.clear();
            self.sounding.store(false, Ordering::Release);
            self.lost.store(true, Ordering::Release);
            self.flush.store(true, Ordering::Release);
        }
    }

    /// Ждёт ли поток вывода сброса.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn wants_flush(&self) -> bool {
        self.flush.load(Ordering::Acquire)
    }

    /// Забрать флаг сброса.
    pub(crate) fn take_flush(&self) -> bool {
        self.flush.swap(false, Ordering::AcqRel)
    }

    fn pop_into(&self, dst: &mut Vec<i16>, max: usize) {
        let mut q = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        let n = q.len().min(max);
        dst.extend(q.drain(..n));
        if n > 0 {
            self.touch();
        }
    }

    fn is_empty(&self) -> bool {
        self.samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
}

/// Подача динамика: очередь → ресэмплер → кадры формата устройства.
pub(crate) struct RenderFeeder {
    fmt: DeviceFormat,
    queue: Arc<PlayQueue>,
    rs: Resampler,
    chunk: Vec<i16>,
    src: Vec<f32>,
    fifo: VecDeque<f32>,
    tmp: Vec<f32>,
    tmp_out: Vec<f32>,
    level: VoiceLevel,
}

/// Сколько входных выборок брать за раз.
const FEED_CHUNK: usize = 512;

impl RenderFeeder {
    pub(crate) fn new(fmt: DeviceFormat, src_rate: u32, queue: Arc<PlayQueue>) -> Self {
        Self {
            fmt,
            queue,
            rs: Resampler::new(src_rate, fmt.rate),
            chunk: Vec::with_capacity(FEED_CHUNK),
            src: Vec::with_capacity(FEED_CHUNK),
            fifo: VecDeque::with_capacity(4096),
            tmp: Vec::with_capacity(4096),
            tmp_out: Vec::with_capacity(4096),
            level: VoiceLevel::new(src_rate),
        }
    }

    /// Устройство доиграло: отметить тишину, если и очередь пуста.
    pub(crate) fn settle(&mut self) {
        self.queue.settle();
        self.level.silence();
    }

    /// Есть ли что играть (очередь или готовый остаток).
    pub(crate) fn has_pending(&self) -> bool {
        !self.fifo.is_empty() || !self.queue.is_empty()
    }

    /// Забрать флаг сброса очереди (поставлен `PcmPlayer::stop`).
    pub(crate) fn take_flush(&self) -> bool {
        self.queue.take_flush()
    }

    /// Отбросить всё накопленное (после `stop`).
    pub(crate) fn clear(&mut self) {
        self.fifo.clear();
        self.rs.reset();
        self.level.silence();
    }

    /// Записать до `dst.len() / frame_bytes` кадров; возвращает число записанных.
    /// Остальное место остаётся нетронутым (вызывающий решает, чем его заполнить).
    pub(crate) fn fill(&mut self, dst: &mut [u8]) -> usize {
        let want = dst.len() / self.fmt.frame_bytes();
        while self.fifo.len() < want {
            self.chunk.clear();
            self.queue.pop_into(&mut self.chunk, FEED_CHUNK);
            let drained = self.chunk.is_empty();
            self.level.push(&self.chunk);
            self.src.clear();
            self.src
                .extend(self.chunk.iter().map(|&s| f32::from(s) / 32768.0));
            self.tmp_out.clear();
            self.rs.process(&self.src, &mut self.tmp_out);
            if drained {
                // Очередь пуста: выталкиваем хвост фильтра, дальше всё равно пауза.
                self.rs.flush(&mut self.tmp_out);
            }
            self.fifo.extend(self.tmp_out.iter().copied());
            if drained {
                break;
            }
        }
        let n = want.min(self.fifo.len());
        self.tmp.clear();
        self.tmp.extend(self.fifo.drain(..n));
        from_mono_f32(self.fmt.sample, self.fmt.channels, &self.tmp, dst)
    }
}

#[cfg(windows)]
use crate::sys::wasapi::Worker;

/// Захват микрофона: 16 кГц моно, кадры по 20 мс (320 выборок) в канал.
///
/// Поток события WASAPI спит, пока устройство не отдаст пакет; остановка — по событию,
/// меньше 50 мс.
pub struct MicStream {
    #[cfg(windows)]
    worker: Option<Worker>,
    drops: Arc<AtomicU64>,
}

impl MicStream {
    /// Открыть микрофон по умолчанию и начать слать кадры в `tx`. Канал ограничен:
    /// при переполнении новые кадры отбрасываются и учитываются в [`MicStream::drops`].
    ///
    /// # Errors
    /// [`AudioError`], если устройства нет, формат не поддержан или система отказала.
    #[cfg_attr(not(windows), allow(clippy::needless_pass_by_value))]
    pub fn start(tx: SyncSender<Box<[i16]>>, cfg: MicConfig) -> Result<Self, AudioError> {
        let drops = Arc::new(AtomicU64::new(0));
        #[cfg(windows)]
        {
            let d = Arc::clone(&drops);
            let worker = crate::sys::wasapi::start_capture(cfg.communications, move |fmt| {
                MicPipeline::new(fmt, tx, d)
            })?;
            Ok(Self {
                worker: Some(worker),
                drops,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (tx, cfg, drops);
            Err(AudioError::Unavailable)
        }
    }

    /// Сколько кадров отброшено из-за переполнения канала.
    #[must_use]
    pub fn drops(&self) -> u64 {
        self.drops.load(Ordering::Relaxed)
    }

    /// Работает ли поток захвата (после отключения устройства — нет).
    #[must_use]
    pub fn is_running(&self) -> bool {
        #[cfg(windows)]
        {
            self.worker.as_ref().is_some_and(Worker::is_running)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Остановить захват и дождаться потока. Идемпотентно.
    pub fn stop(&mut self) {
        #[cfg(windows)]
        if let Some(mut w) = self.worker.take() {
            w.quit();
        }
    }
}

impl Drop for MicStream {
    fn drop(&mut self) {
        self.stop();
    }
}

impl std::fmt::Debug for MicStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MicStream")
            .field("drops", &self.drops())
            .finish_non_exhaustive()
    }
}

/// Воспроизведение PCM16 моно на динамик по умолчанию. Сигнатуры совпадают с
/// `alfred_voice::AudioSink` (крейт от него не зависит; слой выше оборачивает).
pub struct PcmPlayer {
    #[cfg(windows)]
    worker: Option<Worker>,
    queue: Arc<PlayQueue>,
    carry: Option<u8>,
}

impl PcmPlayer {
    /// Открыть динамик по умолчанию.
    ///
    /// # Errors
    /// [`AudioError`], если устройства нет, формат не поддержан или система отказала.
    pub fn open(cfg: PlayerConfig) -> Result<Self, AudioError> {
        let queue = Arc::new(PlayQueue::new(cfg.src_rate));
        #[cfg(windows)]
        {
            let worker = crate::sys::wasapi::start_render(
                cfg.communications,
                cfg.src_rate,
                Arc::clone(&queue),
            )?;
            Ok(Self {
                worker: Some(worker),
                queue,
                carry: None,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (cfg, queue);
            Err(AudioError::Unavailable)
        }
    }

    /// Поставить порцию PCM16 little-endian в очередь. Не блокирует (короткий мьютекс).
    pub fn play_pcm16(&mut self, bytes: &[u8]) {
        self.queue.push_bytes(&mut self.carry, bytes);
        #[cfg(windows)]
        if let Some(w) = &self.worker {
            w.wake();
        }
    }

    /// Звук ещё не доигран: есть в очереди или в буфере устройства.
    pub fn is_playing(&self) -> bool {
        let sounding = self.queue.is_sounding();
        #[cfg(windows)]
        if let Some(w) = self.worker.as_ref().filter(|_| self.queue.wants_flush()) {
            w.wake();
        }
        sounding
    }

    /// Динамика в системе нет: говорить некуда.
    pub fn is_absent(&self) -> bool {
        self.queue.is_absent()
    }

    /// Начинается новая реплика: потеря прошлой к ней не относится.
    pub fn fresh(&mut self) {
        if self.queue.is_lost() {
            self.carry = None;
        }
        self.queue.fresh();
    }

    /// Последнее сказанное не доиграло: динамик пропал или замер.
    pub fn is_lost(&self) -> bool {
        self.queue.is_lost()
    }

    /// Сбросить очередь немедленно и заглушить устройство (≈ один период, <30 мс).
    /// Идемпотентно.
    pub fn stop(&mut self) {
        self.carry = None;
        self.queue.clear();
        #[cfg(windows)]
        if let Some(w) = &self.worker {
            w.wake();
        }
    }
}

impl Drop for PcmPlayer {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(mut w) = self.worker.take() {
            w.quit();
        }
    }
}

impl std::fmt::Debug for PcmPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcmPlayer").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::expect_used
)]
mod tests;
