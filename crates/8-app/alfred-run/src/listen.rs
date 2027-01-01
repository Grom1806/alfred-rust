//! Слух рядом с действием: пока ход занят (открывает программу, ждёт мозг, проверяет себя),
//! кадры слушает отдельный поток. «Стоп» отменяет ход и глушит речь сразу, всё остальное ждёт
//! своей очереди. Вне хода этого потока нет: покой ничего не стоит.
//!
//! В беседе хозяин думает вслух и делает паузы. Пока собеседник ещё ничего не сказал, начало речи
//! отменяет его ответ; как только он заговорил, перебивают, как обычно, имя и «стоп».

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_ear::{Ear, EarEvent, Pending, Recognizer};
use alfred_turn::CancelToken;
#[cfg(feature = "brain")]
use alfred_turn::Phrase;
use alfred_voice::{Silencer, SoundProbe};

use crate::ring::{RingEar, Sifted};
use crate::{AudioFrame, is_stop_phrase};

/// Действие короче этого кончится раньше, чем слово «стоп» успеет прозвучать: слушать рядом
/// с ним незачем.
const HEAD_START: Duration = Duration::from_millis(30);
/// Ожидание кадра, пока идёт действие: по его концу поток уходит не позже этого шага (join в `beside` ждёт его, поэтому шаг мал).
const STEP: Duration = Duration::from_millis(2);

/// Услышанное: событие и всё, что к нему надо забрать у слуха сразу, до следующей фразы.
pub(crate) enum Heard {
    /// Распознаватель дал сбой, фраза потеряна.
    Failed,
    /// Фраза была о звонке будильника: он смолк, и больше в ней ничего нет.
    HushedRing,
    Event {
        event: EarEvent,
        at: Instant,
        /// Позиция в звуке (отсчётов от начала): время правила обращения.
        pos: u64,
        /// Когда последний раз звучал наш голос.
        voice: OwnVoice,
        /// Этим началом речи отменён ответ собеседника.
        yielded: bool,
        /// Сколько мс тишины ждали перед концом фразы.
        end_ms: u32,
        /// Худшее отставание слуха от живого звука за эту фразу, мс.
        lag_ms: u32,
        /// Второе мнение (только у финала).
        alt: Option<Pending>,
        /// Звук фразы для банка голоса (только у финала).
        audio: Option<Vec<i16>>,
    },
}

/// Хвост нашего голоса после конца звука: задержка колонок и эхо комнаты, отсчётов (300 мс).
const ECHO_TAIL: u64 = 300 * 16;

/// Наш собственный голос по данным синтезатора и плеера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnVoice {
    /// Синтезатор не умеет сказать: остаётся оценка по длине текста.
    Unknown,
    /// Звучит или только что смолк.
    Sounding,
    /// Тихо; `ended` — позиция, где он смолк (0, если ещё не говорил).
    Quiet { ended: u64 },
}

/// Отставание слуха: микрофон даёт секунду звука за секунду, и всё, что сверх лучшего
/// виденного разрыва между часами и звуком, ждало в очереди.
#[derive(Debug, Default)]
struct Lag {
    /// Самый поздний возможный миг начала звука: раньше него этот звук ещё не прозвучал.
    start: Option<Instant>,
    worst: Duration,
}

impl Lag {
    fn note(&mut self, now: Instant, samples: u64) {
        let heard = Duration::from_micros(samples * 1000 / 16);
        let Some(began) = now.checked_sub(heard) else {
            return;
        };
        let start = self.start.map_or(began, |s| s.min(began));
        self.start = Some(start);
        self.worst = self.worst.max(began - start);
    }
}

/// Слово «стоп» услышано твёрдо.
pub(crate) fn is_stop(event: &EarEvent) -> bool {
    match event {
        EarEvent::Partial { text, stable: true } | EarEvent::Final { text } => is_stop_phrase(text),
        _ => false,
    }
}

/// Запомнить сказанное поверх напоминания: итог фразы, а «стоп» и раньше, пока её не договорили.
fn note_words(over: &mut Vec<Box<str>>, event: &EarEvent) {
    match event {
        EarEvent::Final { text } => over.push(text.clone()),
        EarEvent::Partial { text, .. } if is_stop(event) => over.push(text.clone()),
        _ => {}
    }
}

/// Слух и очередь услышанного, общие для цикла и потока рядом с действием.
pub(crate) struct Ears<R: Recognizer> {
    pub(crate) ear: Ear<R>,
    scratch: Vec<EarEvent>,
    /// Сколько отсчётов звука слух уже получил.
    pub(crate) samples: u64,
    /// Звучит ли наш голос (подключается вместе с правилом «кому сказано»).
    pub(crate) probe: Option<SoundProbe>,
    voice: OwnVoice,
    /// Позиция, где голос звучал последний раз.
    sounded: Option<u64>,
    /// Ответ собеседника, пока тот думает. Лежит под одним замком со слухом: либо хозяин заговорил
    /// раньше первого слова и ответа не будет, либо слово прозвучит и ответ уже не отменить.
    pub(crate) yields: Option<CancelToken>,
    /// Начало идущей фразы, которое уже делает мозг.
    #[cfg(feature = "brain")]
    pub(crate) begun: Option<Begun>,
    lag: Lag,
    /// Звонок будильника и таймера (если подключён).
    pub(crate) ring: Option<RingEar>,
    /// Что услышано, пока звучит напоминание: нам это сказано или нет, хозяин мог говорить поверх.
    /// Пусто, когда никто не спрашивал.
    pub(crate) over: Option<Vec<Box<str>>>,
}

/// Законченное начало фразы, за которое мозг взялся, не дожидаясь её конца.
#[cfg(feature = "brain")]
pub(crate) struct Begun {
    /// Как оно услышано.
    pub(crate) part: String,
    /// Токен начатого.
    pub(crate) cancel: CancelToken,
    /// Когда хозяин договорит, начатому можно и то, что меняет или удаляет.
    pub(crate) phrase: Phrase,
}

#[cfg(feature = "brain")]
impl Begun {
    /// Хозяин передумал, назвал срок или слышно теперь другое: начатое бросают сразу, не дожидаясь
    /// хода. `true`: фраза дослушана, следить больше не за чем.
    fn follow(&self, event: &EarEvent) -> bool {
        match event {
            EarEvent::Partial { text, stable: true } => {
                if !alfred_intent::still_meant(text, &self.part) {
                    self.cancel.cancel();
                }
                false
            }
            EarEvent::Final { text } => {
                // Начатое оказалось не всей просьбой: «открой смету и отчёт». Ждавшее конца фразы
                // решается по ней целиком.
                if alfred_intent::rest_after(text, &self.part).is_some() {
                    self.phrase.end();
                } else {
                    self.cancel.cancel();
                }
                true
            }
            _ => false,
        }
    }
}

/// Очередь услышанного. Отдельно от слуха: забрать её можно, пока слух занят распознаванием.
pub(crate) type Queue = Arc<Mutex<VecDeque<Heard>>>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<R: Recognizer> Ears<R> {
    pub(crate) fn new(ear: Ear<R>) -> Self {
        Self {
            ear,
            scratch: Vec::with_capacity(8),
            samples: 0,
            probe: None,
            voice: OwnVoice::Unknown,
            sounded: None,
            yields: None,
            #[cfg(feature = "brain")]
            begun: None,
            lag: Lag::default(),
            ring: None,
            over: None,
        }
    }

    /// Спросить плеер в тот же миг, когда услышан кадр: после долгого хода уже не узнать.
    fn note_own_voice(&mut self) {
        let Some(sounding) = self.probe.as_ref().and_then(|p| p()) else {
            self.voice = OwnVoice::Unknown;
            return;
        };
        if sounding {
            self.sounded = Some(self.samples);
        }
        self.voice = match self.sounded {
            Some(at) if self.samples < at + ECHO_TAIL => OwnVoice::Sounding,
            at => OwnVoice::Quiet {
                ended: at.unwrap_or(0),
            },
        };
    }

    /// Подать кадр слуху; услышанное встаёт в очередь. Истина, если ход пора бросить: среди
    /// услышанного «стоп» или начало речи, которому уступил собеседник.
    pub(crate) fn hear(&mut self, pcm: &[i16], queue: &Queue) -> bool {
        self.samples += pcm.len() as u64;
        self.note_own_voice();
        self.lag.note(Instant::now(), self.samples);
        self.scratch.clear();
        let pcm = match self.ring.as_mut() {
            Some(ring) => ring.clean(pcm, self.samples),
            None => pcm,
        };
        let failed = self.ear.push(pcm, &mut self.scratch).is_err();
        if let Some(ring) = &self.ring {
            ring.owner_speaks(self.ear.is_speaking());
        }
        if !failed && self.scratch.is_empty() {
            return false;
        }
        let at = Instant::now();
        let mut stop = false;
        let mut out = lock(queue);
        if failed {
            out.push_back(Heard::Failed);
        }
        for event in self.scratch.drain(..) {
            if let Some(over) = &mut self.over {
                note_words(over, &event);
            }
            let last = matches!(event, EarEvent::Final { .. });
            let sounding = self.voice == OwnVoice::Sounding;
            let sifted = match self.ring.as_mut() {
                Some(ring) => ring.sift(event, self.samples, sounding),
                None => Sifted::Pass(event),
            };
            let mut alt = last.then(|| self.ear.take_pending()).flatten();
            let mut audio = last.then(|| self.ear.take_audio()).flatten();
            let event = match sifted {
                Sifted::Pass(event) => event,
                Sifted::Rest(event) => {
                    (alt, audio) = (None, None);
                    event
                }
                Sifted::Taken => {
                    if last {
                        #[cfg(feature = "brain")]
                        if let Some(begun) = self.begun.take() {
                            begun.cancel.cancel();
                        }
                        out.push_back(Heard::HushedRing);
                    }
                    continue;
                }
            };
            let mut yielded = false;
            if matches!(event, EarEvent::SpeechStarted) {
                self.lag.worst = Duration::ZERO;
                // Хвост прежних слов в колонках это не хозяин.
                if !sounding && let Some(answer) = self.yields.take() {
                    answer.cancel();
                    yielded = true;
                }
            }
            stop |= yielded || is_stop(&event);
            #[cfg(feature = "brain")]
            self.begun.take_if(|b| b.follow(&event));
            out.push_back(Heard::Event {
                event,
                at,
                pos: self.samples,
                voice: self.voice,
                yielded,
                end_ms: self.ear.last_end_ms(),
                lag_ms: u32::try_from(self.lag.worst.as_millis()).unwrap_or(u32::MAX),
                alt,
                audio,
            });
        }
        stop
    }
}

/// Всё, что нужно потоку рядом с действием.
pub(crate) struct Listener<R: Recognizer> {
    pub(crate) ears: Arc<Mutex<Ears<R>>>,
    pub(crate) queue: Queue,
    /// Токен идущего хода.
    pub(crate) cancel: CancelToken,
    /// Альфред закрывается: ход бросается, как от «стоп».
    pub(crate) leaving: CancelToken,
    /// Заглушить речь, не трогая сам синтезатор: им занят ход.
    pub(crate) silence: Option<Silencer>,
}

impl<R: Recognizer> Listener<R> {
    /// Бросить ход и замолчать.
    fn drop_turn(&self) {
        self.cancel.cancel();
        if let Some(silence) = &self.silence {
            silence();
        }
    }

    fn run(&self, rx: &Receiver<AudioFrame>, over: &Receiver<()>) {
        if over.recv_timeout(HEAD_START) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        loop {
            if self.leaving.is_cancelled() {
                self.drop_turn();
                return;
            }
            match rx.recv_timeout(STEP) {
                Ok(frame) => {
                    if lock(&self.ears).hear(&frame, &self.queue) {
                        self.drop_turn();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                // Слушать больше некого, но выхода ещё ждём.
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(STEP),
            }
            if over.try_recv() != Err(TryRecvError::Empty) {
                return;
            }
        }
    }
}

/// Выполнить `work` на этом потоке, слушая кадры рядом. Поток не создался: работа идёт как
/// раньше, а кадры ждут её конца в канале.
pub(crate) fn beside<R: Recognizer, O>(
    listener: &Listener<R>,
    rx: &mut Receiver<AudioFrame>,
    work: impl FnOnce() -> O,
) -> O {
    let (busy, over) = channel::<()>();
    std::thread::scope(|s| {
        let _ = std::thread::Builder::new()
            .name("alfred-listen".into())
            .spawn_scoped(s, move || listener.run(rx, &over));
        let out = work();
        // Закрытый канал отпускает поток слуха.
        drop(busy);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lag_is_the_sound_that_waited_in_the_queue() {
        let t0 = Instant::now() + Duration::from_secs(100);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut lag = Lag::default();
        // Три кадра по 20 мс приходят вовремя, четвёртый ждал 400 мс.
        for n in 1..=3 {
            lag.note(ms(20 * n), 320 * n);
        }
        assert_eq!(lag.worst, Duration::ZERO);
        lag.note(ms(480), 320 * 4);
        assert_eq!(lag.worst, Duration::from_millis(400));
    }
}
