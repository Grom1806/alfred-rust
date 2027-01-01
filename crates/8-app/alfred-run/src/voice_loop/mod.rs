//! Цикл: кадры звука → слух → события → ход → речь.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_ear::{Ear, Recognizer};
use alfred_memory::HeardStore;
use alfred_turn::{CancelToken, Clock, IntentLog, TurnEngine};
use alfred_voice::{Speaker, Tts};
use alfred_voice_records::Bank;

mod brain_turn;
mod code_pane;
mod commands;
mod final_text;
mod frames;
#[cfg(feature = "brain")]
mod midway;
mod notices;
#[cfg(feature = "brain")]
mod own;
#[cfg(feature = "brain")]
mod story;
#[cfg(feature = "brain")]
mod talk;

pub use code_pane::{CodeOf, CodePane};
pub use notices::Notice;

#[cfg(feature = "brain")]
use crate::Brain;
use crate::front::Front;
use crate::hearing::Hearing;
use crate::hold::Hold;
use crate::notes::Notes;
#[cfg(feature = "brain")]
use crate::own_words::OwnWords;
#[cfg(feature = "brain")]
use crate::shelf::Shelf;
#[cfg(feature = "brain")]
use crate::teller::{Talk, Teller};
use crate::{AudioFrame, AudioIn, LoopEvent};

/// Ожидание кадра в покое: поток спит на канале, просыпаясь два раза в секунду.
const IDLE_WAIT: Duration = Duration::from_millis(500);
/// Сколько ждать «да» на удаление записей голоса.
const DELETE_CONFIRM_TTL: Duration = Duration::from_secs(30);
/// Сколько гипотеза слуха должна стоять без изменений, чтобы исполнить знакомую обратимую
/// команду, не дожидаясь конца речи.
const COMMIT_HOLD: Duration = Duration::from_millis(150);
/// Сколько она должна стоять, чтобы отдать её мозгу заранее: вероятно, фраза уже договорена,
/// и спекуляция не уйдёт в мусор на полуслове.
const SPEC_HOLD: Duration = Duration::from_millis(150);
/// Тишина внутри фразы, после которой гипотеза считается договорённой и идёт мозгу, мс.
const SPEC_PAUSE_MS: u32 = 200;
/// Тишина до конца фразы после удачного раннего исполнения, мс: действие уже сделано, ждать
/// остальные слова дольше незачем. Слова позже этого срока станут новым ходом.
const COMMITTED_END_MS: u32 = crate::fast_end::QUICK_END_MS;

/// Живой голосовой цикл. Слышит только хозяина: все действия идут с `Origin::OWNER_VOICE`,
/// чужого источника в цикле нет вообще.
pub struct VoiceLoop<R: Recognizer, T: Tts, D, C, L> {
    front: Front<R, T>,
    engine: TurnEngine<D, C, L>,
    #[cfg(feature = "brain")]
    brain: Option<Brain>,
    /// Причина недоступности мозга, уже сказанная хозяину: одна и та же не повторяется.
    #[cfg(feature = "brain")]
    brain_down: Option<Box<str>>,
    /// Почему просьба не вышла у кода. Хозяин этого ещё не слышал: скажет мозг, а если не ответит и
    /// он, то сам цикл.
    #[cfg(feature = "brain")]
    untold: String,
    /// Второй мозг: рассказывает с живой картиной.
    #[cfg(feature = "brain")]
    teller: Option<Teller>,
    /// Рассказанное, о котором обычный мозг ещё не знает.
    #[cfg(feature = "brain")]
    told: Talk,
    /// Готовые рассказы: тот же вопрос играет без мозга.
    #[cfg(feature = "brain")]
    shelf: Option<Shelf>,
    /// Третий мозг, без рук: с ним хозяин беседует.
    #[cfg(feature = "brain")]
    talker: Option<talk::Talker>,
    /// Умение, которое мозг узнал в словах хозяина.
    #[cfg(feature = "brain")]
    own: own::OwnTurn,
    /// Слова, в которых мозг узнал умение раньше.
    #[cfg(feature = "brain")]
    words: Option<OwnWords>,
    /// Браться ли за законченное начало фразы, пока хозяин говорит дальше.
    #[cfg(feature = "brain")]
    follows: bool,
    /// Начало идущей фразы, которое мозг уже сделал.
    #[cfg(feature = "brain")]
    midway: Option<midway::Midway>,
    /// Уведомления фоновых дел (напоминания): произносятся между ходами.
    notices: Option<notices::Notices>,
    /// Занят ли хозяин: просьбы по расписанию ждут его.
    busy: Option<notices::Busy>,
    /// Слова, исправления слуха и второе мнение: всё между слухом и ходом.
    hearing: Hearing,
    /// Банк голоса: подписи к записям (если подключён).
    notes: Option<Notes>,
    /// Записи первого знакомства: «удали мои записи голоса» стирает и их.
    first: Option<alfred_voice_records::FirstPhrases>,
    /// Что сказать после хода (итог дообучения): зовётся после каждого хода, возвращает фразу раз.
    announcer: Option<Phrases>,
    /// Фразы с кнопок своих окон.
    presses: Option<Phrases>,
    /// Окно вопроса о коде из почты.
    code_window: Option<code_pane::CodeWindow>,
    /// Заданный вопрос об удалении записей голоса: когда задан.
    pending_delete: Option<Instant>,
    /// Конец фразы сокращён до короткого для «закрой X» с видимым окном: итог перепроверяется.
    quick_close: bool,
    /// Сказанное до сих пор код понял сам: экран для мозга не нужен.
    by_code: bool,
    /// Слежение за устойчивостью гипотезы: ранний старт и спекуляция ждут её.
    hold: Hold,
    commit_hold: Duration,
    spec_hold: Duration,
    /// Часы цикла (в замере идут по звуку, а не по стенам).
    clock: Now,
}

/// Источник текущего момента.
type Now = Box<dyn Fn() -> Instant + Send>;

/// Источник фраз, который не ждёт: `None`, пока их нет.
type Phrases = Box<dyn FnMut() -> Option<String> + Send>;

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Цикл над слухом, движком хода и синтезатором. `events` — необязательный приёмник
    /// событий для журнала и интерфейса.
    pub fn new(
        ear: Ear<R>,
        engine: TurnEngine<D, C, L>,
        tts: T,
        events: Option<Sender<LoopEvent>>,
    ) -> Self {
        Self {
            front: Front::new(ear, tts, events),
            engine,
            #[cfg(feature = "brain")]
            brain: None,
            #[cfg(feature = "brain")]
            brain_down: None,
            #[cfg(feature = "brain")]
            untold: String::new(),
            #[cfg(feature = "brain")]
            teller: None,
            #[cfg(feature = "brain")]
            told: Talk::default(),
            #[cfg(feature = "brain")]
            shelf: None,
            #[cfg(feature = "brain")]
            talker: None,
            #[cfg(feature = "brain")]
            own: own::OwnTurn::None,
            #[cfg(feature = "brain")]
            words: None,
            #[cfg(feature = "brain")]
            follows: false,
            #[cfg(feature = "brain")]
            midway: None,
            notices: None,
            busy: None,
            hearing: Hearing::new(),
            notes: None,
            first: None,
            announcer: None,
            presses: None,
            code_window: None,
            pending_delete: None,
            quick_close: false,
            by_code: false,
            hold: Hold::new(),
            commit_hold: COMMIT_HOLD,
            spec_hold: SPEC_HOLD,
            clock: Box::new(Instant::now),
        }
    }

    /// Другие часы цикла: замер без микрофона гонит звук быстрее реального времени и ведёт
    /// свои часы по звуку.
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> Instant + Send + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    /// Сколько гипотеза должна стоять без изменений до раннего исполнения и до спекуляции.
    #[must_use]
    pub const fn with_holds(mut self, commit: Duration, spec: Duration) -> Self {
        self.commit_hold = commit;
        self.spec_hold = spec;
        self
    }

    /// Включить правило «кому сказано»: команда принимается с именем «Альфред» или в окне
    /// разговора после ответа; «не слушай» усыпляет; чужая речь ответ не перебивает.
    /// «Стоп» работает всегда. Без вызова слух берёт всё.
    #[must_use]
    pub fn with_addressing(mut self, cfg: crate::AddressingConfig) -> Self {
        self.front.set_addressing(cfg);
        self
    }

    /// Подключить клавишу вызова: сообщение в канале значит то же, что имя «Альфред».
    #[must_use]
    pub fn with_calls(mut self, calls: Receiver<()>) -> Self {
        self.front.set_calls(calls);
        self
    }

    /// Подключить звонок будильника и таймера: слух не примет его тон за речь, а «стоп» и «хватит»
    /// гасят его без имени и не трогают начатого дела.
    #[must_use]
    pub fn with_ring(self, ring: crate::Ring) -> Self {
        self.front.ears().ring = Some(crate::ring::RingEar::new(ring));
        self
    }

    /// Скорость и громкость голоса, которыми хозяин правит словами: та же ручка, что у синтезатора.
    #[must_use]
    pub fn with_manner(mut self, manner: alfred_voice::Manner) -> Self {
        self.front.manner = manner;
        self
    }

    /// Говорить фразы кода каждый раз другими словами, пока хозяин не попросит отвечать одинаково.
    #[must_use]
    pub fn with_lively(mut self, lively: crate::Lively) -> Self {
        self.front.lively = Some(lively);
        self
    }

    /// Назвать записи первого знакомства, чтобы хозяин мог сосчитать и стереть их голосом.
    #[must_use]
    pub fn with_first_phrases(mut self, first: alfred_voice_records::FirstPhrases) -> Self {
        self.first = Some(first);
        self
    }

    /// Подключить банк голоса: каждая фраза сохраняется звуком с подписью, которой можно верить
    /// (или как неразмеченная). Звук копится в слухе, запись идёт в фоновом потоке банка.
    #[must_use]
    pub fn with_voicebank(mut self, bank: Arc<Bank>) -> Self {
        self.front.capture_audio(!bank.is_paused());
        self.notes = Some(Notes::new(bank));
        self
    }

    /// Подключить источник короткой фразы после хода: итог дообучения хозяину говорится
    /// в следующий раз, когда он заговорит.
    #[must_use]
    pub fn with_announcer(mut self, f: impl FnMut() -> Option<String> + Send + 'static) -> Self {
        self.announcer = Some(Box::new(f));
        self
    }

    /// Подключить кнопки своих окон: `next` отдаёт фразу нажатой. Спрашивают его на каждом кадре,
    /// пока хозяин молчит, поэтому ждать в нём нельзя.
    #[must_use]
    pub fn with_presses(mut self, next: impl FnMut() -> Option<String> + Send + 'static) -> Self {
        self.presses = Some(Box::new(next));
        self
    }

    /// Подключить окно вопроса о коде из почты.
    #[must_use]
    pub fn with_code_pane(mut self, pane: impl CodePane + 'static) -> Self {
        self.code_window = Some(code_pane::CodeWindow::new(pane));
        self
    }

    /// Подключить хранилище выученных исправлений слуха (`heard.jsonl`).
    #[must_use]
    pub fn with_heard_store(mut self, store: HeardStore) -> Self {
        self.hearing.set_store(store);
        self
    }

    /// Имена и названия из памяти хозяина для словаря горячих слов слуха.
    #[must_use]
    pub fn with_hot_names<S: AsRef<str>>(mut self, names: &[S]) -> Self {
        self.hearing.set_names(names);
        self
    }

    /// Слух (для проверок).
    pub fn hearing(&self) -> &Hearing {
        &self.hearing
    }

    /// Слух с настройками (предел ожидания второго мнения и т. п.).
    pub fn hearing_mut(&mut self) -> &mut Hearing {
        &mut self.hearing
    }

    /// Подключить канал уведомлений: каждая строка произносится как отдельная реплика,
    /// когда цикл свободен (напоминание не перебивает ход и говорит через обычную речь).
    #[must_use]
    pub fn with_notices(mut self, rx: Receiver<Notice>) -> Self {
        self.notices = Some(notices::Notices::new(rx));
        self
    }

    /// Чем узнавать, занят ли хозяин (игра, звонок, его нет за компьютером): просьбы по расписанию
    /// тогда ждут.
    #[must_use]
    pub fn with_busy(mut self, busy: impl Fn() -> bool + Send + 'static) -> Self {
        self.busy = Some(Box::new(busy));
        self
    }

    /// Подключить тёплый мозг (фразы, которых код не понял, и спекуляция).
    #[cfg(feature = "brain")]
    #[must_use]
    pub fn with_brain(mut self, brain: Brain) -> Self {
        self.brain = Some(brain);
        self
    }

    /// Подключить рассказчика: на вопросы отвечает второй мозг, голосом и живой картиной. `make`
    /// собирает его, когда он понадобится, и снова, если он успел уйти.
    #[cfg(feature = "brain")]
    #[must_use]
    pub fn with_teller(mut self, make: impl FnMut() -> Brain + Send + 'static) -> Self {
        self.teller = Some(Teller::new(Box::new(make)));
        self
    }

    /// Подключить полку рассказов в папке `dir`: удачный рассказ повторяется без мозга.
    #[cfg(feature = "brain")]
    #[must_use]
    pub fn with_shelf(mut self, dir: std::path::PathBuf) -> Self {
        self.shelf = Some(Shelf::new(dir));
        self
    }

    /// Подключить файл `path` со словами, в которых мозг уже узнал умение Альфреда: во второй раз их
    /// исполняет код.
    #[cfg(feature = "brain")]
    #[must_use]
    pub fn with_own_words(mut self, path: std::path::PathBuf) -> Self {
        self.words = Some(OwnWords::open(path));
        self
    }

    /// Делать, пока хозяин говорит: договорил просьбу и говорит следующую, и мозг берётся за первую. Что
    /// меняет или удаляет, всё равно ждёт конца фразы.
    #[cfg(feature = "brain")]
    #[must_use]
    pub const fn with_follow(mut self, on: bool) -> Self {
        self.follows = on;
        self.engine.follow(on);
        self
    }

    /// Подключить собеседника: на «хочу поговорить» Альфред садится слушать, а отвечает третий мозг,
    /// у которого нет рук. `make` собирает его на одну беседу, после неё он уходит.
    #[cfg(feature = "brain")]
    #[must_use]
    pub fn with_talker(mut self, make: impl FnMut() -> Brain + Send + 'static) -> Self {
        self.talker = Some(talk::Talker::new(Box::new(make)));
        self
    }

    /// Ведущий речи (для проверок).
    pub fn speaker(&self) -> &Speaker<T> {
        &self.front.speaker
    }

    /// Движок хода (для проверок).
    pub fn engine(&self) -> &TurnEngine<D, C, L> {
        &self.engine
    }

    /// Поднять процесс мозга одним пустым ходом, ответ выбросить. Нужно замеру: в живом голосе
    /// процесс тёплый со второй фразы, и холодный старт не должен попадать в каждый файл.
    #[cfg(feature = "brain")]
    pub fn warm_brain(&mut self) {
        if let Some(b) = self.brain.as_mut()
            && b.prepare("ответь: say да").is_ok()
        {
            let cancel = self.front.cancel.clone();
            let mut chunks = b.chunks(&cancel, Vec::new());
            while chunks.next().is_some() {}
        }
    }

    /// Ручка выхода: отменённая, она бросает идущий ход, как «стоп», и цикл возвращается. Просто
    /// закрытый канал звука ход не бросает: замер ждёт его до конца.
    pub fn leaving(&self) -> CancelToken {
        self.front.leaving.clone()
    }

    /// Крутить цикл на текущем потоке, пока канал звука не закроется.
    pub fn run<A: AudioIn>(&mut self, audio: A) {
        let mut rx = audio.into_receiver();
        #[cfg(feature = "brain")]
        if let Some(b) = self.brain.as_mut() {
            b.wake((self.clock)());
        }
        while !self.front.leaving.is_cancelled() {
            match rx.recv_timeout(IDLE_WAIT) {
                Ok(frame) => {
                    self.push(&frame);
                    self.pump(&mut rx);
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.hear_presses(&mut rx);
                    self.speak_notices();
                    self.grant_wish();
                    self.confirm_notes(false);
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.process(&mut rx);
        self.confirm_notes(true);
    }

    /// Подать один кадр звука слуху. События слуха копятся; разбирает их [`VoiceLoop::pump`].
    /// Пара `push` и `pump` — то же, что один оборот [`VoiceLoop::run`]; нужна замеру, которому
    /// между ними надо снять отметки времени.
    pub fn push(&mut self, frame: &[i16]) {
        self.front
            .expect_answer(self.engine.awaiting_consent() || self.pending_delete.is_some());
        self.front.push_audio(frame);
    }

    /// Разобрать накопленные события слуха, исполнить созревшее и подтвердить банку фразы.
    /// `rx` — кадры, пришедшие за время хода (перебивание голосом).
    pub fn pump(&mut self, rx: &mut Receiver<AudioFrame>) {
        self.settle_notice();
        #[cfg(feature = "brain")]
        self.tend_brains();
        self.process(rx);
        self.front.speak_gate_ack();
        #[cfg(feature = "brain")]
        self.converse(rx);
        self.tick(rx);
        self.confirm_notes(false);
        // Живой микрофон шлёт кадры и в тишине, поэтому ожидание кадра не истекает никогда:
        // напоминания говорятся здесь, как только хозяин молчит.
        if !self.front.is_hearing_speech() && self.front.pending.is_empty() {
            self.hear_presses(rx);
            self.speak_notices();
            self.grant_wish();
        }
    }

    /// Мозг и рассказчик занимают память, только пока с Альфредом говорят. Мозг поднимается с
    /// первым словом к Альфреду, поэтому просьба застаёт его готовым.
    #[cfg(feature = "brain")]
    fn tend_brains(&mut self) {
        let now = (self.clock)();
        let talk = self.front.in_talk();
        if let Some(b) = self.brain.as_mut() {
            if talk { b.wake(now) } else { b.rest(now) }
        }
        if let Some(t) = self.teller.as_mut() {
            t.rest();
        }
    }

    /// Запустить цикл на своём потоке; по закрытии звука поток возвращает цикл целиком.
    pub fn spawn<A>(mut self, audio: A) -> JoinHandle<Self>
    where
        A: AudioIn + 'static,
        Self: Send + 'static,
    {
        std::thread::spawn(move || {
            self.run(audio);
            self
        })
    }
}
