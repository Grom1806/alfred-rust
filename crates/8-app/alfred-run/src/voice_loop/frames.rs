//! Кадры звука и события слуха: разбор, тишина, частичные фразы, спекуляция, уведомления.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
#[cfg(feature = "brain")]
use alfred_domain::BrainDownCode;
use alfred_domain::{Origin, TurnEvent};
use alfred_ear::{EarEvent, Recognizer};
use alfred_turn::{Clock, CloseEnd, IntentLog, PartialKind, Probe};
#[cfg(feature = "brain")]
use alfred_turn::{Rest, TurnReply};
use alfred_voice::Tts;

use crate::{AudioFrame, LoopEvent};

#[cfg(feature = "brain")]
use super::brain_turn::{brain_unavailable, short_reason, with_talk};
use super::{COMMITTED_END_MS, SPEC_PAUSE_MS, VoiceLoop};

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Отдать банку фразы, чей срок подтверждения вышел (пусто — ничего не стоит).
    pub(super) fn confirm_notes(&mut self, all: bool) {
        if let Some(n) = self.notes.as_mut() {
            n.flush(Instant::now(), all);
        }
    }

    /// Выполнить долгую часть хода; кадры в это время слушает поток рядом (см. `listen.rs`).
    pub(super) fn beside<O>(
        &mut self,
        rx: &mut Receiver<AudioFrame>,
        work: impl FnOnce(&mut Self) -> O,
    ) -> O {
        let listener = self.front.listener();
        let out = crate::listen::beside(&listener, rx, || work(self));
        self.front.absorb();
        out
    }

    /// Разобрать накопленные события слуха по порядку.
    pub(super) fn process(&mut self, rx: &mut Receiver<AudioFrame>) {
        while !self.front.leaving.is_cancelled() {
            self.after_stop();
            let Some(event) = self.front.pending.pop_front() else {
                break;
            };
            match event {
                EarEvent::Partial { text, stable } => {
                    // Говорят с нами. Код отвечает сразу, и связи с голосом он ждать не должен.
                    self.front.prepare_speech();
                    if stable {
                        crate::hint::partial(&text);
                        self.on_stable_partial(&text, rx);
                    } else {
                        let now = (self.clock)();
                        self.hold.hypothesis(&text, now);
                    }
                }
                EarEvent::Final { text } => {
                    self.hold.clear();
                    let end = self.front.speech_end();
                    self.beside(rx, |s| s.on_final(&text));
                    #[cfg(feature = "brain")]
                    self.drop_midway();
                    self.note_first_deed(end);
                }
                // Новая фраза: исполненное по ходу прошлой больше не считается.
                EarEvent::SpeechStarted => {
                    (self.quick_close, self.by_code) = (false, false);
                    self.hold.clear();
                    #[cfg(feature = "brain")]
                    self.drop_midway();
                    self.engine.begin_utterance();
                }
                EarEvent::SpeechEnded => {}
            }
        }
    }

    /// Когда началось первое дело фразы, которая кончилась в `end`: для журнала.
    fn note_first_deed(&self, end: Option<Instant>) {
        let ago = self.engine.executor().first_deed_ago();
        if let (Some(ago), Some(end)) = (ago, end) {
            let since = end.elapsed();
            let ms = since.abs_diff(ago).as_millis();
            self.front.emit(LoopEvent::FirstDeed {
                early: ago > since,
                ms: u32::try_from(ms).unwrap_or(u32::MAX),
            });
        }
    }

    /// После «стоп»: ждущие вопросы сняты, заранее начатый ход мозга больше не нужен.
    pub(super) fn after_stop(&mut self) {
        let stop = std::mem::take(&mut self.front.stop_requested);
        if stop {
            self.hold.clear();
            self.pending_delete = None;
            self.engine.drop_consent();
            self.engine.begin_utterance();
        }
        #[cfg(feature = "brain")]
        if stop {
            self.drop_midway();
            self.drop_guesses();
        }
    }

    pub(super) fn forward(&self, events: &[TurnEvent]) {
        for e in events {
            self.front.emit(LoopEvent::Turn(e.clone()));
        }
    }

    /// Устойчивый кусок: законченные части фразы исполняются сразу, а последняя (ещё растущая)
    /// и спекуляция мозга становятся кандидатами и ждут, пока гипотеза постоит без изменений
    /// (см. [`VoiceLoop::tick`]).
    pub(super) fn on_stable_partial(&mut self, raw: &str, rx: &mut Receiver<AudioFrame>) {
        self.refresh_hearing();
        let fixed = self.fix_partial(raw);
        let text = fixed.as_str();
        self.quick_close = false;
        self.by_code = self.front.looks_asked(text).is_some();
        if self.by_code {
            // «Убери точки» говорят самому Альфреду: раньше срока руки за это не берутся.
            self.hold.clear();
            return;
        }
        let probe = self.engine.probe(text);
        self.by_code = matches!(probe, Probe::Known { .. })
            && self.engine.begun_rest(text).is_none_or(|r| r.fresh);
        // Договорил ли хозяин, видно по последней просьбе, а не по той, что уже исполнена.
        let last = self.engine.last_clause(text);
        let alone = last.len() == text.len();
        let ends = if alone {
            probe.clone()
        } else {
            self.engine.probe(last)
        };
        let fast = crate::fast_end::end_ms(last, &ends)
            .or_else(|| alone.then(|| self.close_end_ms(text, &probe)).flatten());
        self.front.set_fast_end(fast);
        #[cfg(feature = "brain")]
        if self.goes_on_midway(text) {
            self.hold.offer(raw, text, false);
            return;
        }
        // Один вызов: законченные части («открой блокнот» перед «и …») стартуют сразу, а последняя
        // часть движок только запоминает. Подтверждает её `tick` после выдержки гипотезы.
        // Если текст кончается связкой («открой блокнот и»), часть перед ней уже договорена.
        let joined = crate::fast_end::strip_joiner(raw).map(|b| self.fix_partial(b));
        let events = self.beside(rx, |s| match joined.as_deref() {
            Some(body) => s.engine.handle_partial_as(
                body,
                PartialKind::Final,
                Origin::OWNER_VOICE,
                &s.front.cancel,
            ),
            None => s
                .engine
                .handle_partial(text, Origin::OWNER_VOICE, &s.front.cancel),
        });
        self.forward(&events);
        let commit = joined.is_none() && crate::fast_end::commit_ok(last, &ends);
        self.hold.offer(raw, text, commit);
        // Посреди беседы непонятое кодом слышит собеседник: ни экран, ни догадки ему не нужны.
        if self.front.is_talking() {
            return;
        }
        #[cfg(feature = "brain")]
        if self.begin_midway(raw, text, rx) {
            return;
        }
        #[cfg(feature = "brain")]
        self.follow(text);
        // Похоже на просьбу мозгу: экран понадобится сразу после фразы, большое окно читается до
        // секунды. Чтение местное, мозгу до конца фразы отсюда ничего не уходит. Окно, которое
        // открылось по этой же фразе, ещё рисуется: его прочтут позже.
        if !self.by_code {
            self.engine.read_ahead(false);
        }
    }

    /// Короткий конец для «закрой X»: только закрытие программы с видимым окном (см. `close_end`).
    /// Консоли получают среднюю паузу, остальное остаётся на обычной.
    fn close_end_ms(&mut self, text: &str, probe: &Probe) -> Option<u32> {
        let Probe::Known {
            kind: Some(alfred_domain::ActionKind::CloseApp { .. }),
            ..
        } = probe
        else {
            return None;
        };
        if !crate::fast_end::closed_close_phrase(text) {
            return None;
        }
        match self.engine.close_end(text) {
            CloseEnd::Quick => {
                self.quick_close = true;
                Some(crate::fast_end::QUICK_END_MS)
            }
            CloseEnd::Console => Some(crate::fast_end::FAST_END_MS),
            CloseEnd::No => None,
        }
    }

    /// Экран понадобится мозгу сразу за последними словами, и читают его, пока слух их разбирает.
    /// Чужой разговор в комнате повод не даёт.
    fn looks_ahead(&self) -> bool {
        !self.by_code && !self.front.is_talking() && (!self.hold.is_idle() || self.front.in_talk())
    }

    /// Созревшее по времени: подтверждение раннего старта и спекуляция мозга. Зовётся на каждом
    /// кадре; пока кандидата нет, это одно сравнение.
    pub(super) fn tick(&mut self, rx: &mut Receiver<AudioFrame>) {
        let caught_up = self.front.caught_up();
        if caught_up == Some(false) && self.looks_ahead() {
            self.engine.read_ahead(true);
        }
        if self.hold.is_idle() {
            return;
        }
        let now = (self.clock)();
        // Слух дочитывает фразу: мозгу её начало ни к чему. Дочитал: в этой паузе она уже не
        // изменится. Мозг, прерванный на прошлой догадке, вот-вот освободится.
        let ready = caught_up != Some(false) && !self.letting_go();
        let settled = if caught_up == Some(true) {
            Duration::ZERO
        } else {
            self.spec_hold
        };
        let front = &self.front;
        let due = self.hold.due(now, self.commit_hold, settled, || {
            ready && front.pause_ms() >= SPEC_PAUSE_MS
        });
        if let Some(text) = due.commit {
            // Тот же текст второй раз: движок видит его подтверждённым и исполняет последнюю часть.
            let events = self.beside(rx, |s| {
                s.engine
                    .handle_partial(&text, Origin::OWNER_VOICE, &s.front.cancel)
            });
            let done = events.iter().any(|e| {
                matches!(
                    e,
                    TurnEvent::Outcome { outcome, .. } if outcome.is_success()
                )
            });
            self.forward(&events);
            if done {
                // Дело сделано: остаток тишины сокращается, слова позже станут новым ходом.
                self.front.set_fast_end(Some(COMMITTED_END_MS));
            }
        }
        #[cfg(feature = "brain")]
        if let Some(raw) = due.spec {
            let fixed = self.fix_partial(&raw);
            // «…и говори потише» мозгу не достанется и в конце.
            let text = self.asks_after(&fixed).0;
            if self.is_midway() {
                self.guess_rest(text);
            } else if let Some(rest) = self.for_brain(text) {
                self.speculate(self.asks_after(&raw).0, text, rest);
            }
        }
    }

    /// Что из фразы отдать мозгу раньше её конца: не то, что код уже понял, а от начатой им остаток.
    #[cfg(feature = "brain")]
    pub(super) fn for_brain<'a>(&mut self, text: &'a str) -> Option<Rest<'a>> {
        if matches!(self.engine.probe(text), Probe::Known { .. }) {
            self.engine.begun_rest(text)
        } else {
            Some(Rest { text, fresh: false })
        }
    }

    /// Мозгу наперёд это не отдают: идёт беседа, ждём «да», фразу уже знает выученный навык. `rest`: что
    /// из фразы `text` досталось бы ему.
    #[cfg(feature = "brain")]
    pub(super) fn waits_for_end(&mut self, text: &str, rest: &str) -> bool {
        let begun = rest.len() < text.len();
        self.front.is_talking()
            || self.pending_delete.is_some()
            || self.engine.awaiting_consent()
            // Поправка и ответ на вопрос кода уйдут мозгу вместе с прошлой просьбой, наперёд их не собрать.
            || self.engine.amends(text)
            || self.engine.has_last_word()
            || self.engine.skill_matches(text)
            || self.knows_own(text)
            // Последний ответ повторит код, и голос меняет он же.
            || self.front.said_again(text).is_some()
            || crate::manner::asked(text).is_some()
            || (begun && self.engine.skill_matches(rest))
            || self.engine.asks_front_pdf(rest)
            // «Открой блокнот и напиши…»: из одного слова ясно, что хозяин продолжит.
            || (begun && rest.split_whitespace().nth(1).is_none())
    }

    /// Спекуляция мозга по устоявшейся частичной фразе: `raw` как услышана, `text` с правками слуха,
    /// `rest`: что из неё делать мозгу.
    #[cfg(feature = "brain")]
    fn speculate(&mut self, raw: &str, text: &str, rest: Rest<'_>) {
        // «Найди рейсы на»: дальше точно будет ещё слово.
        if crate::fast_end::goes_on(text)
            || self.waits_for_end(text, rest.text)
            || self.tell_ahead(rest.text)
        {
            return;
        }
        let begun = rest.text.len() < text.len();
        let Self {
            front,
            engine,
            hearing,
            brain,
            brain_down,
            told,
            ..
        } = self;
        if let Some(b) = brain.as_mut() {
            // Ровно те слова, с которыми фраза придёт в конце: по ним догадку и узнают.
            let said = if begun {
                TurnReply::half_done(text, rest.text).into_owned()
            } else {
                hearing.said_so_far(raw, &mut |t| engine.probe(t))
            };
            let mut screen = || {
                let built = engine.screen_context_for(rest.text);
                rest.drawn(&built).then(|| with_talk(built, told, false))
            };
            match b.on_stable_partial_with(&said, Origin::OWNER_VOICE, &mut screen) {
                Ok(true) => front.emit(LoopEvent::Speculating),
                Ok(false) => {}
                Err(e) => {
                    brain_unavailable(front, brain_down, &short_reason(&e), BrainDownCode::Start);
                }
            }
        }
    }

    /// Незаконченная фраза с правками слуха. Опасное исполняется раньше срока только по словам,
    /// которые правда прозвучали.
    pub(super) fn fix_partial(&mut self, raw: &str) -> String {
        let Self {
            engine, hearing, ..
        } = self;
        hearing.fix_partial(raw, &mut |t| engine.probe(t))
    }

    /// Словарь слуха пересобирается, когда меняются программы или навыки.
    pub(super) fn refresh_hearing(&mut self) {
        let Self {
            engine, hearing, ..
        } = self;
        let epoch = engine.hot_epoch();
        hearing.refresh(epoch, |hot| engine.fill_hotwords(hot));
    }

    pub(super) fn report_hearing(&self, info: crate::hearing::Info) {
        if info.corrected {
            self.front.emit(LoopEvent::Corrected);
        }
        if let Some(agreed) = info.second {
            self.front.emit(LoopEvent::SecondOpinion { agreed });
        }
    }
}
