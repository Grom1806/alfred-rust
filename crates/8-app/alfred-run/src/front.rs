//! Передняя часть цикла: слух, речь и токен отмены. Всё, что должно реагировать на голос
//! хозяина мгновенно, даже когда ход ещё идёт.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use alfred_domain::{ActionKind, TurnEvent};
use alfred_ear::{Ear, EarEvent, Pending, Recognizer};
use alfred_turn::CancelToken;
#[cfg(feature = "brain")]
use alfred_turn::{ShowLine, TurnReply};
use alfred_voice::{Manner, Speaker, Tts, VoiceError};

use crate::LoopEvent;
use crate::addressing::{ANSWER_AGAIN, AddressingConfig, Check, Gate, Listen, listen_command};
use crate::listen::{Ears, Heard, Listener, OwnVoice, Queue, is_stop, lock};
use crate::lively::Lively;
use crate::looks::{Looks, Stands};
use crate::repeat::Said;
use crate::talk::{TalkHeard, farewell};

#[cfg(feature = "brain")]
mod held;
mod talk;

#[cfg(feature = "brain")]
use held::Held;

/// Чем ход касался памяти хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemoryTurn {
    /// «Запомни» и «вспомни».
    Facts,
    /// «Забудь».
    Forget,
}

/// Что делает Альфред.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Покой.
    Idle,
    /// Ход идёт, звука ещё не было.
    Thinking,
    /// Говорим (или только что говорили: звук мог не доиграть).
    Speaking,
}

pub(crate) struct Front<R: Recognizer, T: Tts> {
    /// Слух: общий с потоком, который слушает рядом с действием.
    ears: Arc<Mutex<Ears<R>>>,
    /// Услышанное, ещё не разобранное циклом.
    heard: Queue,
    /// События слуха, ждущие обработки ходом (перебивание и «стоп» уже исполнены).
    pub(crate) pending: VecDeque<EarEvent>,
    /// Второе мнение к каждому финалу из `pending` (по одному на финал, в том же порядке).
    pub(crate) alts: VecDeque<Option<Pending>>,
    /// Звук каждого финала из `pending` (пусто, пока банк голоса не подключён).
    pub(crate) audios: VecDeque<Option<Vec<i16>>>,
    /// Услышанное в беседе, отдельно от `pending`: ходу с руками эти слова не достаются.
    pub(crate) talk_heard: VecDeque<TalkHeard>,
    /// Начало идущей реплики, слышное до нашего голоса.
    talk_draft: Box<str>,
    pub(crate) speaker: Speaker<T>,
    /// Токен текущего хода; после отмены сразу заменяется свежим.
    pub(crate) cancel: CancelToken,
    /// Альфред закрывается: см. [`crate::VoiceLoop::leaving`].
    pub(crate) leaving: CancelToken,
    /// Чем заняты мы: любая речь хозяина вне покоя — перебивание.
    phase: Phase,
    /// Подана просьба прервать спекуляцию мозга (делает верхний уровень).
    pub(crate) stop_requested: bool,
    tx: Option<Sender<LoopEvent>>,
    /// Ход касался памяти хозяина.
    memory: Cell<Option<MemoryTurn>>,
    speech_end: Option<Instant>,
    first_reported: bool,
    /// Речь этого хода сорвалась: слова не прозвучали.
    speech_broke: bool,
    /// Последнее сообщённое время до первого буфера звука (чтобы не повторять одно и то же).
    last_pcm: Option<u64>,
    /// Правило «кому сказано» (выключено, пока не включено).
    gate: Gate,
    /// Чем переспросить: «да» пришлось на наш голос.
    answer_again: Option<&'static str>,
    /// Нажатия клавиши вызова.
    calls: Option<Receiver<()>>,
    /// Что прозвучало: «повтори».
    said: Said,
    /// Скорость и громкость голоса: «говори медленнее».
    pub(crate) manner: Manner,
    /// Другие слова для фраз кода.
    pub(crate) lively: Option<Lively>,
    /// Начало фразы уже делается, а хозяин ещё говорит.
    #[cfg(feature = "brain")]
    held: Option<Held>,
}

impl<R: Recognizer, T: Tts> Front<R, T> {
    pub(crate) fn new(ear: Ear<R>, tts: T, tx: Option<Sender<LoopEvent>>) -> Self {
        Self {
            ears: Arc::new(Mutex::new(Ears::new(ear))),
            heard: Queue::default(),
            pending: VecDeque::new(),
            alts: VecDeque::new(),
            audios: VecDeque::new(),
            talk_heard: VecDeque::new(),
            talk_draft: Box::default(),
            speaker: Speaker::new(tts),
            cancel: CancelToken::new(),
            leaving: CancelToken::new(),
            phase: Phase::Idle,
            stop_requested: false,
            tx,
            memory: Cell::new(None),
            speech_end: None,
            first_reported: false,
            speech_broke: false,
            last_pcm: None,
            gate: Gate::off(),
            answer_again: None,
            calls: None,
            said: Said::default(),
            manner: Manner::default(),
            lively: None,
            #[cfg(feature = "brain")]
            held: None,
        }
    }

    /// Включить правило «кому сказано».
    pub(crate) fn set_addressing(&mut self, cfg: AddressingConfig) {
        self.gate.enable(cfg);
        lock(&self.ears).probe = self.speaker.tts().sound_probe();
    }

    /// Сам слух: звонок и слова поверх напоминания он отмечает по ходу.
    pub(crate) fn ears(&self) -> MutexGuard<'_, Ears<R>> {
        lock(&self.ears)
    }

    /// Подключить клавишу вызова.
    pub(crate) fn set_calls(&mut self, calls: Receiver<()>) {
        self.calls = Some(calls);
    }

    /// Клавишу нажали: замолчать и слушать, как если бы позвали по имени.
    fn answer_call(&mut self) {
        let Some(calls) = &self.calls else { return };
        if calls.try_iter().count() == 0 {
            return;
        }
        if self.phase != Phase::Idle {
            self.barge_in();
        }
        let now = self.samples();
        self.gate.call(now);
        self.emit(LoopEvent::Listening { on: true });
    }

    /// Альфред ждёт «да» или «нет»: такой ответ принимается без имени.
    pub(crate) fn expect_answer(&mut self, on: bool) {
        self.gate.expect_answer(on);
    }

    /// Код понял фразу: см. [`Gate::understood`].
    pub(crate) fn understood(&mut self) {
        self.gate.understood();
    }

    /// Слух усыплён хозяиным («не слушай»).
    #[allow(dead_code)]
    pub(crate) const fn is_asleep(&self) -> bool {
        self.gate.asleep()
    }

    /// Сказать «Молчу.» или «Слушаю.», если хозяин только что усыпил или разбудил слух, либо
    /// попросить назвать имя, если фраз без него набралось слишком много.
    pub(crate) fn speak_gate_ack(&mut self) {
        self.ask_again();
        if let Some(text) = self.gate.take_ack() {
            self.remark(text);
        }
    }

    /// Служебная реплика вне хода: повторить просят не её, а ответ до неё.
    fn remark(&mut self, text: &str) {
        let said = self.said.len();
        let cancel = self.cancel.clone();
        self.say_stock(text, &cancel);
        self.finish_speech(&cancel);
        self.said.cut(said);
    }

    /// Последнее, что прозвучало.
    pub(crate) fn last_said(&self) -> Option<String> {
        self.said.last().map(str::to_owned)
    }

    /// Что сказать ещё раз на «повтори» и «что ты сказал».
    pub(crate) fn said_again(&self, text: &str) -> Option<String> {
        self.said.again(text).map(str::to_owned)
    }

    /// Не о том ли фраза, что показывают точки: «не показывай это».
    pub(crate) fn looks_asked(&self, text: &str) -> Option<Looks> {
        let tts = self.speaker.tts();
        let stands = Stands {
            picture: tts.is_drawn(),
            figure: tts.has_shown(),
        };
        crate::looks::asked(text, stands)
    }

    /// «Да» пришлось на наш голос: переспросить, когда вопрос дозвучит. На вопрос уже ответили
    /// или хозяин говорит: молчим.
    fn ask_again(&mut self) {
        let Some(text) = self.answer_again else {
            return;
        };
        if !self.gate.has_question() {
            self.answer_again = None;
            return;
        }
        let sounding = self.speaker.tts().sound_probe().and_then(|p| p());
        let sounding = sounding.unwrap_or_else(|| self.gate.is_speaking(self.samples()));
        if sounding || self.is_hearing_speech() {
            return;
        }
        self.answer_again = None;
        self.remark(text);
    }

    /// Который час по звуку: сколько отсчётов слух уже получил.
    pub(crate) fn samples(&self) -> u64 {
        lock(&self.ears).samples
    }

    pub(crate) fn emit(&self, event: LoopEvent) {
        if let LoopEvent::Turn(TurnEvent::Intent { kind, .. }) = &event {
            if !kind.only_tells() {
                self.said.acted();
            }
            match kind {
                ActionKind::Forget { .. } => self.memory.set(Some(MemoryTurn::Forget)),
                ActionKind::Remember { .. } | ActionKind::Recall { .. } => {
                    self.memory
                        .set(self.memory.get().or(Some(MemoryTurn::Facts)));
                }
                _ => {}
            }
        }
        if let Some(tx) = &self.tx {
            // Слушатель мог уйти: журнал не должен ронять цикл.
            let _ = tx.send(event);
        }
    }

    /// Касался ли памяти законченный ход (кодом, навыком или мозгом); отметка снимается.
    pub(crate) const fn take_memory_turn(&self) -> Option<MemoryTurn> {
        self.memory.replace(None)
    }

    /// Сократить (или вернуть) ожидание конца текущей фразы. Фраза уже договорена, а слух
    /// ушёл вперёд: следующую не трогаем.
    pub(crate) fn set_fast_end(&mut self, ms: Option<u32>) {
        let over = |e: &EarEvent| matches!(e, EarEvent::Final { .. } | EarEvent::SpeechStarted);
        if !self.pending.iter().any(over) {
            lock(&self.ears).ear.set_fast_end(ms);
        }
    }

    /// Говорит ли хозяин.
    pub(crate) fn is_hearing_speech(&self) -> bool {
        lock(&self.ears).ear.is_speaking()
    }

    /// Идёт ли разговор с Альфредом: слова к нему ещё не разобраны, или он ждёт следующих без имени,
    /// после ответа и после клавиши вызова.
    pub(crate) fn in_talk(&self) -> bool {
        self.pending.iter().any(|e| *e != EarEvent::SpeechStarted)
            || self.gate.in_window(self.samples())
    }

    /// Когда кончилась последняя фраза.
    pub(crate) const fn speech_end(&self) -> Option<Instant> {
        self.speech_end
    }

    /// Пауза внутри незаконченной фразы, мс.
    pub(crate) fn pause_ms(&self) -> u32 {
        lock(&self.ears).ear.pause_ms()
    }

    /// Дочитал ли слух фразу в этой паузе (см. [`Ear::caught_up`]).
    pub(crate) fn caught_up(&self) -> Option<bool> {
        lock(&self.ears).ear.caught_up()
    }

    /// Слушатель для потока рядом с действием этого хода.
    pub(crate) fn listener(&self) -> Listener<R> {
        Listener {
            ears: Arc::clone(&self.ears),
            queue: Arc::clone(&self.heard),
            cancel: self.cancel.clone(),
            leaving: self.leaving.clone(),
            silence: self.speaker.tts().silencer(),
        }
    }

    /// Копить звук фраз для банка голоса.
    pub(crate) fn capture_audio(&mut self, on: bool) {
        lock(&self.ears).ear.set_audio_capture(on);
    }

    /// Звук в слух; события разбираются сразу: перебивание не ждёт хода.
    pub(crate) fn push_audio(&mut self, pcm: &[i16]) {
        lock(&self.ears).hear(pcm, &self.heard);
        self.absorb();
    }

    /// Разобрать услышанное, в том числе потоком рядом с действием.
    pub(crate) fn absorb(&mut self) {
        self.answer_call();
        loop {
            // Очередь отпускается до разбора: разбор может ждать синтезатор.
            let next = lock(&self.heard).pop_front();
            match next {
                Some(heard) => self.intake(heard),
                None => return,
            }
        }
    }

    fn intake(&mut self, heard: Heard) {
        if matches!(heard, Heard::HushedRing) {
            // Начатое по догадке забывается, как у всякой фразы не к делу.
            self.pending.push_back(EarEvent::SpeechStarted);
            self.emit(LoopEvent::Ignored);
            return;
        }
        let Heard::Event {
            event,
            at,
            pos,
            voice,
            yielded,
            end_ms,
            lag_ms,
            alt,
            audio,
        } = heard
        else {
            self.emit(LoopEvent::EarError);
            // Конца у потерянной фразы не будет: начатое по ней забывается, а беседа ждала бы его.
            self.pending.push_back(EarEvent::SpeechStarted);
            let at = self.samples();
            self.note_talk(TalkHeard::Ended { at });
            return;
        };
        if yielded {
            // Слух уже отменил ответ собеседника: дальше нужен живой токен.
            self.barge_in();
        }
        if is_stop(&event) {
            self.hard_stop();
            return;
        }
        if self.gate.on() && !self.screen(&event, pos, voice) {
            return;
        }
        match event {
            EarEvent::SpeechStarted => {
                self.emit(LoopEvent::SpeechStarted);
                // С правилом обращения чужая речь ответ не обрывает: перебивает имя или «стоп».
                if self.phase != Phase::Idle && !self.gate.on() {
                    self.barge_in();
                }
                if !self.gate.on() {
                    self.emit(LoopEvent::Addressed);
                }
            }
            EarEvent::SpeechEnded => {
                self.speech_end = Some(at);
                self.emit(LoopEvent::SpeechEnded);
                self.emit(LoopEvent::EndSilence { ms: end_ms });
                self.emit(LoopEvent::HearingLag { ms: lag_ms });
                return;
            }
            EarEvent::Final { .. } => {
                self.emit(LoopEvent::Recognized);
                self.alts.push_back(alt);
                self.audios.push_back(audio);
                #[cfg(feature = "brain")]
                self.owner_waits();
            }
            EarEvent::Partial { .. } => {}
        }
        self.pending.push_back(event);
    }

    /// Правило «кому сказано». Ложь: событие не нам или уже разобрано здесь.
    fn screen(&mut self, event: &EarEvent, pos: u64, voice: OwnVoice) -> bool {
        // Звучит ли наш голос, знает плеер; оценка по длине текста — запасная. После
        // ответа фаза остаётся «говорим», поэтому сама по себе она не признак.
        let own = match voice {
            OwnVoice::Sounding => true,
            OwnVoice::Quiet { .. } => false,
            OwnVoice::Unknown => self.gate.is_speaking(pos),
        };
        self.gate
            .hears_over(matches!(event, EarEvent::SpeechStarted), own);
        match event {
            EarEvent::SpeechStarted => {
                if let OwnVoice::Quiet { ended } = voice
                    && ended > 0
                {
                    self.gate.fell_silent(ended);
                }
                // Просьбу договаривают, а в беседе говорят и поверх раздумья: реплика подождёт.
                let thinks = self.phase == Phase::Thinking
                    && !self.gate.follows(pos)
                    && !self.gate.talking();
                if self.gate.start_phrase(pos, own || thinks) {
                    self.emit(LoopEvent::Addressed);
                }
                self.talk_draft = Box::default();
                self.note_talk(TalkHeard::Started);
                true
            }
            EarEvent::SpeechEnded => {
                self.note_talk(TalkHeard::Ended { at: pos });
                true
            }
            EarEvent::Partial { text, .. } | EarEvent::Final { text } => {
                let is_final = matches!(event, EarEvent::Final { .. });
                if is_final && self.gate.is_doubtful_yes(text) {
                    self.answer_again = Some(ANSWER_AGAIN);
                    self.emit(LoopEvent::Ignored);
                    return false;
                }
                if is_final && self.gate.is_answer(text, pos) {
                    if self.phase != Phase::Idle {
                        self.barge_in();
                    }
                    self.gate.extend(pos);
                    self.leaves_talk(pos);
                    return true;
                }
                if is_final && self.gate.lost_name(text) {
                    // Начатое по догадке с именем забывается, как с началом новой фразы.
                    self.pending.push_back(EarEvent::SpeechStarted);
                }
                let asked = || {
                    self.said
                        .last()
                        .is_some_and(|s| s.trim_end().ends_with('?'))
                };
                if is_final && self.gate.is_scrap(text) && !asked() {
                    // Начатое по догадке забывается, окно разговора обрывок не продлевает.
                    self.pending.push_back(EarEvent::SpeechStarted);
                    self.emit(LoopEvent::Ignored);
                    return false;
                }
                let ours = self.said.last().unwrap_or_default();
                let resumed = self.gate.resumed(text, ours);
                match resumed.unwrap_or_else(|| self.gate.check(text)) {
                    Check::Talk => {
                        self.reply(event, pos, voice);
                        false
                    }
                    Check::Rejected => {
                        if is_final {
                            self.gate.rejected_final();
                            self.emit(LoopEvent::Ignored);
                        }
                        false
                    }
                    Check::Newly => {
                        // Назвали по имени или поправили посреди нашей речи или хода: это перебивание.
                        if self.phase != Phase::Idle {
                            self.barge_in();
                        }
                        if !self.gate.asleep() {
                            self.emit(LoopEvent::Addressed);
                        }
                        self.screen_accepted(text, is_final, pos)
                    }
                    Check::GoesOn => {
                        self.emit(LoopEvent::Addressed);
                        self.screen_accepted(text, is_final, pos)
                    }
                    Check::Accepted => self.screen_accepted(text, is_final, pos),
                }
            }
        }
    }

    /// Фраза наша. Итог: разобрать «не слушай» и «слушай», продлить окно разговора.
    fn screen_accepted(&mut self, text: &str, is_final: bool, pos: u64) -> bool {
        if !is_final {
            return !self.gate.asleep();
        }
        let cmd = listen_command(text);
        match (cmd, self.gate.asleep()) {
            (Some(Listen::Sleep), _) => {
                self.fall_asleep();
                return false;
            }
            (Some(Listen::Wake), true) => {
                self.gate.set_asleep(false, Some("Слушаю."));
                self.gate.extend(pos);
                self.emit(LoopEvent::Listening { on: true });
                return false;
            }
            (_, true) => {
                // Позвали по имени с делом: просыпаемся и исполняем.
                self.gate.set_asleep(false, None);
                self.emit(LoopEvent::Listening { on: true });
            }
            _ => {}
        }
        self.gate.accepted_final(text);
        self.gate.extend(pos);
        if self.gate.talking()
            && let Some(bye) = farewell(text)
        {
            // «Альфред, пока»: это не дело, прощается с хозяином беседа.
            self.note_talk(TalkHeard::Bye(bye));
            return false;
        }
        self.gate.may_go_on(pos);
        self.leaves_talk(pos);
        true
    }

    fn fall_asleep(&mut self) {
        self.talk(false);
        self.gate.set_asleep(true, Some("Молчу."));
        self.emit(LoopEvent::Listening { on: false });
    }

    /// Отменить токен хода, заменить его свежим и остановить синтез (ровно один `stop`).
    fn cancel_all(&mut self) {
        let old = std::mem::take(&mut self.cancel);
        old.cancel();
        // `finish` при отменённом токене один раз зовёт `Tts::stop` и глушит ввод до `reset`.
        let _ = self.speaker.finish(&old);
        self.phase = Phase::Idle;
        self.gate.silenced();
    }

    /// Хозяин нажал кнопку: речь она перебивает так же, как его слово.
    pub(crate) fn pressed(&mut self) {
        if self.phase != Phase::Idle {
            self.barge_in();
        }
    }

    fn barge_in(&mut self) {
        self.cancel_all();
        self.emit(LoopEvent::BargeIn);
    }

    fn hard_stop(&mut self) {
        self.talk(false);
        self.cancel_all();
        self.stop_requested = true;
        // Всё накопленное по старой фразе не нужно.
        self.pending.clear();
        self.alts.clear();
        self.audios.clear();
        self.emit(LoopEvent::Stopped);
    }

    /// Начало нового хода: речь с чистого листа.
    pub(crate) fn begin_turn(&mut self) {
        self.yields(false);
        self.speaker.reset();
        self.said.next();
        self.phase = Phase::Thinking;
        self.first_reported = false;
        self.speech_broke = false;
    }

    /// Ход закончен. Если мы говорили, звук ещё может играть: перебивание остаётся возможным.
    pub(crate) fn end_turn(&mut self) {
        self.yields(false);
        if self.phase == Phase::Thinking {
            self.phase = Phase::Idle;
        }
    }

    /// Скоро отвечать: соединение голоса открывается заранее, пока хозяин договаривает или мозг думает.
    pub(crate) fn prepare_speech(&mut self) {
        self.speaker.prepare();
    }

    /// Код просьбу не понял, а мозга нет: молчание было бы похоже на глухоту. Но телевизору рядом
    /// не отвечаем: вслух, только если Альфреда позвали.
    pub(crate) fn say_no_brain(&mut self, cancel: &CancelToken) {
        if self.gate.surely_ours() {
            self.say("Этого я сам не понял, а мозг не подключён.", cancel);
        }
    }

    /// Дальше рассказ с картиной: ей нужен миг начала каждой фразы.
    #[cfg(feature = "brain")]
    pub(crate) fn prepare_show(&mut self) {
        self.speaker.prepare_show();
    }

    /// Строка рассказа: фраза звучит целиком, линия ложится на экран вместе с последней фразой.
    #[cfg(feature = "brain")]
    pub(crate) fn tell(&mut self, line: ShowLine<'_>, cancel: &CancelToken) {
        match line {
            ShowLine::Say(text) => self.voice(text, cancel, Said::add, |s| s.tell(text, cancel)),
            ShowLine::Draw(line) => self.speaker.draw(line, cancel),
            ShowLine::Act => {}
        }
    }

    /// Рассказ отдан целиком: картине больше ждать нечего.
    #[cfg(feature = "brain")]
    pub(crate) fn told(&mut self, cancel: &CancelToken) {
        self.speaker.draw("end", cancel);
    }

    /// Ответ кода с картиной: тот же текст звучит фразами показа, строки картины ложатся вместе
    /// с первой. Прочитанное следом тоже идёт показом: обычная фраза убрала бы картину.
    #[cfg(feature = "brain")]
    pub(crate) fn show(&mut self, reply: &TurnReply, picture: &[String], cancel: &CancelToken) {
        self.prepare_show();
        self.tell(ShowLine::Say(&reply.text), cancel);
        for line in picture {
            self.tell(ShowLine::Draw(line), cancel);
        }
        if let Some(read) = reply.aloud() {
            self.tell(ShowLine::Say(&read), cancel);
        }
        self.told(cancel);
    }

    /// Картина рассказа ещё на экране.
    #[cfg(feature = "brain")]
    pub(crate) fn is_drawn(&self) -> bool {
        self.speaker.tts().is_drawn()
    }

    /// Произнести фразу ответа сразу (каждая фраза — отдельная строка для нарезчика).
    pub(crate) fn say(&mut self, text: &str, cancel: &CancelToken) {
        self.voice(text, cancel, Said::add, |s| line(s, text, cancel));
    }

    /// Законченный кусок фразы, которую мозг ещё пишет. `begun`: её начало уже звучит.
    #[cfg(feature = "brain")]
    pub(crate) fn say_part(&mut self, text: &str, begun: bool, cancel: &CancelToken) {
        let keep = if begun { Said::join } else { Said::add };
        self.voice(text, cancel, keep, |s| s.feed(text, cancel));
    }

    /// Остаток такой фразы. Её строка кончается, даже если сказаны уже все слова.
    #[cfg(feature = "brain")]
    pub(crate) fn say_rest(&mut self, text: &str, cancel: &CancelToken) {
        let text = if text.is_empty() { "\n" } else { text };
        self.voice(text, cancel, Said::join, |s| line(s, text, cancel));
    }

    fn voice(
        &mut self,
        text: &str,
        cancel: &CancelToken,
        keep: fn(&mut Said, &str),
        how: impl FnOnce(&mut Speaker<T>) -> Result<(), VoiceError>,
    ) {
        if text.is_empty() || cancel.is_cancelled() {
            return;
        }
        #[cfg(feature = "brain")]
        if let Some(held) = self.held.as_mut() {
            keep(&mut held.said, text);
            return;
        }
        // Первое слово: дальше перебивают именем и «стоп». Хозяин мог успеть заговорить раньше него.
        let now = {
            let mut ears = lock(&self.ears);
            ears.yields = None;
            ears.samples
        };
        if cancel.is_cancelled() {
            return;
        }
        self.phase = Phase::Speaking;
        keep(&mut self.said, text);
        let chars = text.chars().count() * 100 / usize::from(self.manner.pace()).max(1);
        self.gate.speaks(now, chars);
        let fed = how(&mut self.speaker);
        // «Стоп» мог оборвать соединение посреди фразы: это не сбой речи.
        if fed.is_err() && !cancel.is_cancelled() {
            self.speech_broke = true;
            self.emit(LoopEvent::SpeechError);
        }
        self.report_first_chunk();
    }

    /// Произнести фразу из шаблона ответа кода, если есть, другими словами: её звук можно брать из
    /// кэша и класть в него.
    pub(crate) fn say_stock(&mut self, text: &str, cancel: &CancelToken) {
        let other = self.lively.as_ref().and_then(|l| l.say(text));
        let text = other.as_deref().unwrap_or(text);
        self.voice(text, cancel, Said::add, |s| {
            s.mark_stock(text);
            line(s, text, cancel)
        });
    }

    /// Дозвучать остаток и закрыть реплику.
    pub(crate) fn finish_speech(&mut self, cancel: &CancelToken) {
        if self.speaker.finish(cancel).is_err() && !cancel.is_cancelled() {
            self.speech_broke = true;
            self.emit(LoopEvent::SpeechError);
        }
        self.report_first_chunk();
    }

    /// Сорвалась ли последняя реплика, в том числе уже после того, как текст был отдан голосу.
    pub(crate) fn speech_lost(&mut self) -> bool {
        if !self.speech_broke && self.speaker.tts().failed() {
            self.speech_broke = true;
            self.emit(LoopEvent::SpeechError);
        }
        self.speech_broke
    }

    /// Звучит ли последняя реплика прямо сейчас.
    pub(crate) fn is_sounding(&self) -> bool {
        self.speaker.tts().sound_probe().and_then(|p| p()) == Some(true)
    }

    fn report_first_chunk(&mut self) {
        if !self.first_reported && self.speaker.first_chunk_at_delta().is_some() {
            self.first_reported = true;
            let us = self.speech_end.map_or(0, |t| {
                u64::try_from(t.elapsed().as_micros()).unwrap_or(u64::MAX)
            });
            self.emit(LoopEvent::FirstAudioChunk { after_us: us });
        }
        // Первый буфер звука приходит позже текста: сообщаем, как только он замерен.
        if let Some(d) = self.speaker.tts().first_audio_after() {
            let us = u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
            if self.last_pcm != Some(us) {
                self.last_pcm = Some(us);
                self.emit(LoopEvent::FirstPcm { after_us: us });
            }
        }
    }
}

/// Фраза и конец её строки.
fn line<T: Tts>(
    speaker: &mut Speaker<T>,
    text: &str,
    cancel: &CancelToken,
) -> Result<(), VoiceError> {
    speaker.feed(text, cancel)?;
    speaker.feed("\n", cancel)
}

#[cfg(test)]
mod tests;
