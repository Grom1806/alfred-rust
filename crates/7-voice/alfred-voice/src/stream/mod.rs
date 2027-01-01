//! Потоковый синтез речи по WebSocket как реализация [`Tts`]: текст уходит кусками, звук приходит,
//! пока текст ещё пишется. Голосов несколько: не ответил старший, ту же реплику говорит следующий, а
//! не ответил никто, сам компьютер ([`LocalVoice`]).
//!
//! Чем сервисы отличаются на проводе, знают части [`wire`]. Тесты живых запросов не делают: только
//! местный сервер.

#![allow(clippy::doc_markdown)] // имена сервисов не код

mod config;
mod local;
mod moments;
mod sink;
mod soon;
mod speed;
mod voices;
mod wire;
mod worker;

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use config::{Secret, Service, VoiceConfig};
pub use local::LocalVoice;
pub use sink::{AudioSink, NullSink, VecSink};
pub use speed::{Speed, measure};

use crate::{
    Manner, PhraseCache, Silencer, SoundProbe, Sounds, Tongue, Tts, VoiceError, aloud, is_stock,
};
use sink::Line;
use soon::{SOON_FRESH, SOON_TTL, Soon};
use voices::Voices;
use worker::{Cmd, How, Reply, Shared, Socket, Tee};

/// Что делает соединение сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Соединения нет.
    Idle,
    /// Открыто и проинициализировано, текста ещё не было.
    Warm,
    /// Текст идёт.
    Streaming,
    /// Конец ввода отправлен.
    Ended,
    /// Реплика началась из кэша: звук ждёт первого куска, соединения нет.
    Cached,
    /// Звук из кэша ушёл в приёмник; соединения нет.
    Played,
}

struct Conn {
    tx: Sender<Cmd>,
    talk: Arc<Talk>,
    handle: JoinHandle<()>,
}

/// Сколько реплик сейчас синтезируется: от первого текста до конца потока звука.
type Talking = Arc<AtomicIsize>;

/// Вклад одной реплики в счёт [`Talking`]. Конец окончателен: текст в мёртвое соединение
/// счёта не поднимет.
struct Talk {
    count: Talking,
    /// 0 — текста не было, 1 — синтез идёт, 2 — поток кончился.
    state: AtomicU8,
}

impl Talk {
    fn begin(&self) {
        if self
            .state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.count.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn finish(&self) {
        if self.state.swap(2, Ordering::AcqRel) == 1 {
            self.count.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// Снимает реплику со счёта, как бы ни кончился её поток, в том числе паникой.
struct TalkEnd(Arc<Talk>);

impl Drop for TalkEnd {
    fn drop(&mut self) {
        self.0.finish();
    }
}

/// Синтезатор поверх приёмника звука `S`.
pub struct StreamTts<S: AudioSink + 'static> {
    voices: Arc<Voices>,
    manner: Manner,
    sink: Arc<Mutex<Line<S>>>,
    shared: Arc<Shared>,
    stop_flag: Arc<AtomicBool>,
    /// Тот же флаг для заглушки с другого потока: она действует и на реплики, открытые позже.
    live_flag: Arc<Mutex<Arc<AtomicBool>>>,
    /// Реплики, чей звук ещё приходит из сети.
    talking: Talking,
    /// Сколько потоков открывают сейчас запасной голос.
    switching: Arc<AtomicUsize>,
    conn: Option<Conn>,
    /// Соединение для ближайшей реплики, открываемое в фоне.
    soon: Option<Soon>,
    /// Эта реплика показ: нужны времена букв.
    timed: bool,
    /// Скорость речи открытого соединения: хозяин мог её сменить.
    pace: u8,
    /// Чьим голосом говорит открытое соединение. `None`: говорит сам компьютер.
    voice: Option<usize>,
    phase: Phase,
    /// Кэш готовых стандартных фраз (если включён).
    cache: Option<PhraseCache>,
    /// Какая фраза помечена стандартной (из шаблона ответа кода).
    stock: Option<Box<str>>,
    /// Язык прошлого куска: им читается кусок из одних цифр.
    tongue: Tongue,
    /// Звук из кэша, ждущий первого куска текста.
    hit: Option<(Box<str>, Vec<u8>)>,
}

impl<S: AudioSink + 'static> std::fmt::Debug for StreamTts<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamTts")
            .field("voices", &self.voices)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl<S: AudioSink + 'static> StreamTts<S> {
    /// Синтезатор; соединение откроется в `begin`. Первый голос старший.
    pub fn new(voices: Vec<VoiceConfig>, manner: Manner, sink: S) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        Self {
            pace: manner.pace(),
            voices: Arc::new(Voices::new(voices, None)),
            sink: Arc::new(Mutex::new(Line::new(sink, manner.clone()))),
            manner,
            shared: Arc::new(Shared::default()),
            live_flag: Arc::new(Mutex::new(Arc::clone(&stop_flag))),
            stop_flag,
            talking: Talking::default(),
            switching: Arc::default(),
            conn: None,
            soon: None,
            timed: false,
            voice: None,
            phase: Phase::Idle,
            cache: None,
            stock: None,
            tongue: Tongue::default(),
            hit: None,
        }
    }

    /// Подключить кэш готовых стандартных фраз: известная фраза звучит сразу, без сети, а
    /// неизвестная копируется в кэш по ходу обычной озвучки (лишних платных запросов нет).
    #[must_use]
    pub fn with_cache(mut self, cache: Option<PhraseCache>) -> Self {
        self.cache = cache;
        self
    }

    /// Дать голос компьютера: он говорит, когда ни один сервис не ответил или ключей нет.
    #[must_use]
    pub fn with_local(mut self, computer: Option<Arc<dyn LocalVoice>>) -> Self {
        // Соединений ещё не было: голоса держит только сам синтезатор.
        if let Some(voices) = Arc::get_mut(&mut self.voices) {
            voices.computer = computer;
        }
        self
    }

    /// Говорить другими голосами, с ближайшей реплики. Звучащая договаривает прежним.
    pub fn set_voices(&mut self, voices: Vec<VoiceConfig>) {
        self.voices = Arc::new(Voices::new(voices, self.voices.computer.clone()));
        self.soon = None;
        if self.phase == Phase::Warm {
            self.teardown();
        }
    }

    /// Есть ли кому говорить.
    #[must_use]
    pub fn has_voices(&self) -> bool {
        self.voices.get(0).is_some() || self.voices.local().is_some()
    }

    /// Звук фразы из кэша: только для фразы, помеченной стандартной.
    fn cached(&self, text: &str) -> Option<Vec<u8>> {
        let t = text.trim();
        if self.stock.as_deref() != Some(t) || !is_stock(t) {
            return None;
        }
        let voice = self.voices.usual()?;
        self.cache.as_ref()?.get(&self.key_of(t, voice)?)
    }

    fn key_of(&self, text: &str, voice: usize) -> Option<String> {
        let VoiceConfig { voice, model, .. } = self.voices.get(voice)?;
        // Обычная скорость оставляет прежние имена: накопленный звук не пропадает.
        Some(match self.manner.pace() {
            100 => PhraseCache::key(text, voice, model),
            pace => PhraseCache::key(text, &format!("{voice}@{pace}"), model),
        })
    }

    /// Копить звук первого куска в кэш, если это стандартная фраза; иначе снять копилку.
    fn arm_tee(&self, text: &str, first: bool) {
        let t = text.trim();
        let is_kept = first && self.stock.as_deref() == Some(t) && is_stock(t);
        let kept = self.cache.as_ref().filter(|_| is_kept);
        self.shared.set_tee(kept.and_then(|cache| {
            Some(Tee {
                cache: cache.clone(),
                key: self.key_of(t, self.voice?)?,
                pcm: Vec::new(),
            })
        }));
    }

    /// Время от первого `speak_chunk` до первого кадра звука (для отметок времени).
    pub fn first_audio_after(&self) -> Option<Duration> {
        *self
            .shared
            .first_audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Почему реплика не прозвучала. Второй раз ответа нет.
    pub fn take_error(&self) -> Option<VoiceError> {
        self.shared.take_error()
    }

    /// Доступ к приёмнику звука (для проверок и настройки).
    pub fn with_sink<R>(&self, f: impl FnOnce(&mut S) -> R) -> R {
        f(&mut self
            .sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sink)
    }

    fn how(&self) -> How {
        How {
            pace: self.manner.pace(),
            timed: self.timed,
        }
    }

    /// Соединение живо и пригодно для новой реплики.
    fn warm(&self) -> bool {
        self.phase == Phase::Warm
            && self.pace == self.manner.pace()
            && self.conn.as_ref().is_some_and(|c| !c.handle.is_finished())
            && !self.stop_flag.load(Ordering::Acquire)
    }

    /// Сервис закрыл уже звучавшую реплику: между её фразами шло долгое действие. Без звука это
    /// отказ (ключ, квота), и заново его не спрашивают.
    fn dropped(&self) -> bool {
        self.conn.as_ref().is_some_and(|c| c.handle.is_finished())
            && !self.stop_flag.load(Ordering::Acquire)
            && self.first_audio_after().is_some()
    }

    fn sink_says(&self, ask: impl FnOnce(&S) -> bool) -> bool {
        ask(&self
            .sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sink)
    }

    fn send(&mut self, cmd: Cmd) -> Result<(), VoiceError> {
        if let Some(e) = self.shared.take_error() {
            return Err(e);
        }
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| VoiceError::Transport("соединение не открыто".into()))?;
        conn.tx
            .send(cmd)
            .map_err(|_| VoiceError::Transport("соединение закрыто".into()))
    }

    /// Открытое заранее соединение, если оно ещё живо; иначе новое.
    fn socket(&mut self) -> Result<Socket, VoiceError> {
        let how = self.how();
        self.pace = how.pace;
        if let Some(soon) = self.soon.take().filter(|soon| soon.how == how) {
            match soon.wait(&self.voices) {
                Ok((mut socket, opened)) => {
                    if opened.elapsed() < SOON_TTL && socket.waits(&self.voices) {
                        return Ok(socket);
                    }
                }
                // Скажет и сам компьютер: того же отказа второй раз не ждут.
                Err(e) if self.voices.local().is_some() => return Err(e),
                Err(_) => {}
            }
        }
        Soon::now(&self.voices, &[], how)
    }

    /// Открыть новое соединение. Оборванная реплика закрывается, а законченная договаривает:
    /// новая звучит после неё, и «стоп» глушит обе.
    fn open(&mut self, resumed: bool) -> Result<(), VoiceError> {
        let before = if self.phase == Phase::Ended && !self.stop_flag.load(Ordering::Acquire) {
            self.conn.take()
        } else {
            self.teardown();
            self.stop_flag = Arc::new(AtomicBool::new(false));
            *self
                .live_flag
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Arc::clone(&self.stop_flag);
            None
        };
        self.shared = Arc::new(Shared::new(resumed));
        let socket = match self.socket() {
            Ok(socket) => Some(socket),
            Err(_) if self.voices.local().is_some() => None,
            Err(e) => {
                // Новая реплика не открылась: прошлая всё равно договаривает.
                self.conn = before;
                return Err(e);
            }
        };
        let (tx, rx) = channel();
        let talk = Arc::new(Talk {
            count: Arc::clone(&self.talking),
            state: AtomicU8::new(0),
        });
        self.voice = socket.as_ref().map(|s| s.voice);
        let reply = Reply {
            voices: Arc::clone(&self.voices),
            how: self.how(),
            rx,
            shared: Arc::clone(&self.shared),
            sink: Arc::clone(&self.sink),
            stop: Arc::clone(&self.stop_flag),
            switching: Arc::clone(&self.switching),
        };
        let handle = worker::spawn(socket, reply, before, TalkEnd(Arc::clone(&talk)))?;
        self.conn = Some(Conn { tx, talk, handle });
        self.phase = Phase::Warm;
        Ok(())
    }

    /// Кусок текста голосу; `sounds` узнает, когда он зазвучит.
    fn speak(&mut self, text: &str, sounds: Option<Sounds>) -> Result<(), VoiceError> {
        // Звук из кэша уходит в приёмник сразу: ни сети, ни ожидания.
        let mut first = matches!(self.phase, Phase::Warm);
        if self.phase == Phase::Cached {
            match self.hit.take() {
                Some((phrase, pcm)) if *phrase == *text.trim() => {
                    let t0 = Instant::now();
                    let mut line = self.sink.lock().unwrap_or_else(PoisonError::into_inner);
                    line.fresh();
                    line.play(&pcm);
                    drop(line);
                    *self
                        .shared
                        .first_audio
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(t0.elapsed());
                    self.phase = Phase::Played;
                    return Ok(());
                }
                // Первый кусок оказался другим: обычный путь через сеть.
                _ => {
                    self.open(false)?;
                    first = true;
                }
            }
        } else if self.phase == Phase::Played {
            // К кэшированной фразе добавился ещё текст: дальше говорит сеть, кэш не пишем.
            self.open(true)?;
        }
        if !matches!(self.phase, Phase::Warm | Phase::Streaming) {
            return Err(VoiceError::Transport("реплика не начата".into()));
        }
        if self.phase == Phase::Streaming && self.dropped() {
            self.open(true)?;
        }
        {
            let mut at = self
                .shared
                .first_text
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            at.get_or_insert_with(Instant::now);
        }
        // Копилка кэша живёт, пока вся реплика — одна стандартная фраза.
        self.arm_tee(text, first);
        self.phase = Phase::Streaming;
        if let Some(c) = &self.conn {
            c.talk.begin();
        }
        let (said, tongue) = aloud(text, self.tongue);
        self.tongue = tongue;
        // Документация просит заканчивать кусок пробелом.
        let mut msg = String::with_capacity(said.len() + 1);
        msg.push_str(&said);
        if !msg.ends_with(' ') {
            msg.push(' ');
        }
        self.send(Cmd::Text(msg, sounds))
    }

    fn teardown(&mut self) {
        // Порядок общий с потоком сокета: либо он увидит «стоп», либо здесь видно, что он занят.
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(conn) = self.conn.take() {
            drop(conn.tx);
            if self.switching.load(Ordering::SeqCst) == 0 {
                let _ = conn.handle.join();
            } else {
                // Открывает запасной голос: «стоп» его не ждёт, поток кончится сам и молча.
                conn.talk.finish();
            }
        }
        self.phase = Phase::Idle;
    }
}

impl<S: AudioSink + 'static> Tts for StreamTts<S> {
    fn first_audio_after(&self) -> Option<Duration> {
        Self::first_audio_after(self)
    }

    fn failed(&self) -> bool {
        // Пока идёт синтез, прошлая потеря к этой реплике не относится.
        self.shared.failed()
            || (self.talking.load(Ordering::Acquire) == 0 && self.sink_says(AudioSink::is_lost))
    }

    fn begin(&mut self) -> Result<(), VoiceError> {
        self.tongue = Tongue::default();
        // Синтез в пустоту тратил бы знаки хозяина, а сказанное считалось бы услышанным.
        if self.sink_says(AudioSink::is_absent) {
            return Err(VoiceError::Transport("динамика нет".into()));
        }
        if self.warm() {
            return Ok(());
        }
        self.open(false)
    }

    fn prepare(&mut self) {
        let how = self.how();
        // Начатую реплику договорит её же соединение, если сервис его не закрыл.
        let is_going = self.phase == Phase::Streaming && !self.dropped();
        let is_fresh = |soon: &Soon| soon.how == how && soon.since.elapsed() < SOON_FRESH;
        let is_ready = is_going || self.warm() || self.soon.as_ref().is_some_and(is_fresh);
        if is_ready || self.voices.get(0).is_none() {
            return;
        }
        // Поток не создался — не беда: соединение откроется при первой фразе, как раньше.
        self.soon = Soon::start(&self.voices, &[], how);
    }

    fn prepare_show(&mut self) {
        self.timed = true;
        self.prepare();
    }

    fn begin_for(&mut self, first_chunk: &str) -> Result<(), VoiceError> {
        if let Some(pcm) = self.cached(first_chunk) {
            // Без соединения: звук уже на диске.
            self.shared = Arc::new(Shared::default());
            self.hit = Some((first_chunk.trim().into(), pcm));
            self.phase = Phase::Cached;
            return Ok(());
        }
        self.begin()
    }

    fn set_stock(&mut self, text: Option<&str>) {
        // Пометки снимает начало нового хода.
        self.timed &= text.is_some();
        self.stock = text.map(|t| t.trim().into());
    }

    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.speak(text, None)
    }

    fn speak_timed(&mut self, text: &str, sounds: Sounds) -> Result<(), VoiceError> {
        self.speak(text, Some(sounds))
    }

    fn end(&mut self) -> Result<(), VoiceError> {
        self.stock = None;
        self.hit = None;
        if matches!(self.phase, Phase::Cached | Phase::Played) {
            self.phase = Phase::Idle;
            return Ok(());
        }
        if !matches!(self.phase, Phase::Warm | Phase::Streaming) {
            return Ok(());
        }
        self.phase = Phase::Ended;
        self.send(Cmd::End)
    }

    fn silencer(&self) -> Option<Silencer> {
        let (flag, sink) = (Arc::clone(&self.live_flag), Arc::clone(&self.sink));
        Some(Box::new(move || {
            flag.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .store(true, Ordering::Release);
            sink.lock().unwrap_or_else(PoisonError::into_inner).stop();
        }))
    }

    fn sound_probe(&self) -> Option<SoundProbe> {
        let (talking, sink) = (Arc::clone(&self.talking), Arc::clone(&self.sink));
        Some(Box::new(move || {
            // Сначала синтез, потом приёмник: последняя порция звука не проскочит между ними.
            if talking.load(Ordering::Acquire) > 0 {
                return Some(true);
            }
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sink
                .is_playing()
        }))
    }

    fn stop(&mut self) {
        self.stock = None;
        self.hit = None;
        self.soon = None;
        self.stop_flag.store(true, Ordering::Release);
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stop();
        self.teardown();
    }
}

impl<S: AudioSink + 'static> Drop for StreamTts<S> {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests;
