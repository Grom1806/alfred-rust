//! Финальная фраза: решение слуха, быстрый код, банк голоса, отказ мозга, итог для журнала.

use std::sync::mpsc::Receiver;
use std::time::Instant;

use alfred_desktop::Desktop;
use alfred_domain::Origin;
use alfred_ear::Recognizer;
use alfred_turn::{CancelToken, Clock, CloseEnd, IntentLog, QUESTION_STALE, TurnInput, TurnReply};
use alfred_voice::Tts;
use alfred_voice_records::Source;

use crate::front::MemoryTurn;
use crate::hearing::Decision;
use crate::notes::Turn;
use crate::{AudioFrame, LoopEvent};

use super::VoiceLoop;
use super::brain_turn::code_succeeded;

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Финальная фраза: поправить слова, выбрать вариант, исполнить целый ход.
    pub(super) fn on_final(&mut self, text: &str) {
        let quick = std::mem::take(&mut self.quick_close);
        #[cfg(feature = "brain")]
        self.doubt_own(text);
        let alt = self.front.alts.pop_front().flatten();
        let audio = self.front.audios.pop_front().flatten();
        let Some(text) = self.beyond_voice(text) else {
            return;
        };
        if let Some(asked) = self.pending_delete.take()
            && self.answer_delete(asked, text)
        {
            return;
        }
        self.refresh_hearing();
        // Ответ на вопрос движка («да» / «нет») слухом не правится и не переспрашивается.
        let answer = self.engine.answers_question(text);
        let decision = if answer {
            Decision::Run {
                text: text.to_owned(),
                said: text.to_owned(),
                lessons: Vec::new(),
                info: crate::hearing::Info::default(),
                own_words: false,
                corrects: false,
            }
        } else {
            let Self {
                engine, hearing, ..
            } = self;
            hearing.decide(text, alt.as_ref(), &mut |t| engine.probe(t))
        };
        let (run, said, lessons, info, own_words, corrects) = match decision {
            Decision::Run {
                text: run,
                said,
                lessons,
                info,
                own_words,
                corrects,
            } => (run, said, lessons, info, own_words, corrects),
            Decision::Ask { question, info } => {
                self.engine.drop_consent();
                self.report_hearing(info);
                // Посреди беседы это могли быть слова собеседнику: на диск они не идут.
                if !self.front.is_talking()
                    && let Some(n) = self.notes.as_mut()
                {
                    n.raw(Instant::now(), audio, text);
                }
                self.front.emit(LoopEvent::Clarify);
                self.front.begin_turn();
                let cancel = self.front.cancel.clone();
                self.front.say(&question, &cancel);
                self.front.finish_speech(&cancel);
                self.front.end_turn();
                // Вопрос не итог хода: прошлую фразу «исправлением» не считаем.
                self.hearing.after_turn(text, true);
                return;
            }
        };
        // Слух срезает «нет, не то» с начала; движку эти слова нужны: они отменяют сделанное.
        let (run, said) = if !answer && !self.is_midway() && self.engine.amends(text) {
            let cut = crate::hearing::correction_start(text);
            (format!("{cut}{run}"), format!("{cut}{said}"))
        } else {
            (run, said)
        };
        self.report_hearing(info);
        if self.refuse_stale_close(quick, &run, text) || self.again(&run, text) {
            return;
        }
        if self.refuse_report(&run, text) {
            self.engine.drop_consent();
            return;
        }
        if let Some(cmd) = alfred_voice_records::parse_command(&run) {
            self.engine.drop_consent();
            self.bank_command(cmd, text);
            return;
        }
        let (by_code, by_skill) = self.deed_and_wish((text, &said, &run));
        if self.took_talk() {
            // Слова беседы не остаются ни в банке голоса, ни в уроках слуха.
            self.hearing.after_turn("", true);
            self.private_turn(corrects);
            return;
        }
        self.hearing.after_turn(text, by_code);
        if !self.private_turn(corrects) {
            let how = Turn {
                executed: match (by_code, by_skill) {
                    (true, _) => Some(Source::Code),
                    (false, true) => Some(Source::Skill),
                    (false, false) => None,
                },
                own_words,
                corrects,
                undo: alfred_voice_records::is_undo_phrase(&run),
            };
            if let Some(n) = self.notes.as_mut() {
                n.turn(Instant::now(), audio, &run, how);
            }
        }
        self.commit_lessons(by_code, &lessons);
        self.announce();
    }

    /// Целый ход; просьба о голосе или о виде в конце фразы исполняется после дела.
    fn deed_and_wish(&mut self, (heard, said, run): (&str, &str, &str)) -> (bool, bool) {
        let (deed, wish) = self.asks_after(run);
        let said = wish.map_or(said, |_| self.asks_after(said).0);
        let done = self.whole_turn((heard, said, deed));
        if let Some(wish) = wish.filter(|_| !self.front.cancel.is_cancelled())
            && let Some(rest) = self.beyond_voice(wish)
        {
            self.whole_turn((rest, rest, rest));
        }
        done
    }

    /// Нажатые кнопки своих окон. Это такая же просьба хозяина, как сказанная вслух, только слуху
    /// поправлять в ней нечего.
    pub(super) fn hear_presses(&mut self, rx: &mut Receiver<AudioFrame>) {
        self.hear_code(rx);
        while let Some(phrase) = self.presses.as_mut().and_then(|next| next()) {
            let ring = self.front.ears().ring.as_ref().map(|r| r.ring().clone());
            if ring.is_some_and(|r| r.takes(&phrase)) {
                continue;
            }
            self.front.pressed();
            // Слова на кнопке придумал мозг, а «да» на вопрос Альфреда говорит только сам хозяин.
            self.pending_delete = None;
            self.engine.drop_consent();
            // Нажатое это новая просьба, а не конец той, что он не договорил.
            #[cfg(feature = "brain")]
            self.drop_midway();
            self.engine.begin_utterance();
            self.beside(rx, |s| {
                if let Some(text) = s.beyond_voice(&phrase) {
                    s.whole_turn((text, text, text));
                }
            });
        }
    }

    /// Просьбы о самом ответе, о голосе и о виде исполняются здесь: «повтори», «говори медленнее»,
    /// «не показывай это».
    /// Остальным фразам: слова, с которыми идти дальше.
    pub(super) fn beyond_voice<'a>(&mut self, text: &'a str) -> Option<&'a str> {
        if self.say_again(text) || self.looks_otherwise(text) || self.answers_otherwise(text) {
            return None;
        }
        match crate::manner::asked(text) {
            Some(asked) if self.speaks_otherwise(asked, text) => None,
            // Свой голос уже громче некуда: дальше помогает только громкость Windows.
            Some(_) => Some("громче"),
            None => Some(text),
        }
    }

    /// «Повтори», «не расслышал»: последний ответ слово в слово. Вопрос, который ждёт «да», звучит
    /// снова и ждёт дальше. `true`: фраза исполнена.
    fn say_again(&mut self, heard: &str) -> bool {
        let Some(last) = self.front.said_again(heard) else {
            return false;
        };
        #[cfg(feature = "brain")]
        {
            // Только что был рассказ: его повторят вместе с картиной.
            if self.ready(heard) {
                return false;
            }
            self.drop_guesses();
        }
        self.sound(&last, heard);
        true
    }

    /// Сказать `text` целым ходом мимо движка; вопрос, который ждёт «да», ждёт дальше.
    pub(super) fn sound(&mut self, text: &str, heard: &str) {
        let waits = self.engine.repeat_question(text);
        let text = if waits { text } else { QUESTION_STALE };
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.front.say(text, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
        self.hearing.after_turn(heard, true);
    }

    /// Касался ли ход памяти хозяина: тогда его слов банк голоса не получает.
    pub(super) fn private_turn(&mut self, corrects: bool) -> bool {
        let Some(turn) = self.memory_turn() else {
            return false;
        };
        if let Some(n) = self.notes.as_mut() {
            n.private(Instant::now(), corrects, turn);
        }
        true
    }

    /// Целый ход: разбор, дело и ответ вслух. Кто исполнил фразу: код, навык.
    pub(super) fn whole_turn(&mut self, (heard, said, run): (&str, &str, &str)) -> (bool, bool) {
        #[cfg(feature = "brain")]
        if self.finish_midway(said, run) {
            return (false, false);
        }
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        let input = TurnInput {
            text: run,
            origin: Origin::OWNER_VOICE,
        };
        let reply = self.engine.handle(input, &cancel);
        self.forward(&reply.events);
        self.tend_code();
        let by_code = !reply.needs_brain && code_succeeded(&reply.events);
        if by_code {
            self.front.understood();
        }
        let by_skill = self.answer(&reply, (heard, said, run), by_code, &cancel);
        self.finish_reply(&cancel);
        self.front.end_turn();
        #[cfg(feature = "brain")]
        self.run_own();
        (by_code, by_skill)
    }

    /// Договорить ответ. Записан первый факт о здоровье: хозяин узнаёт, куда он идёт и как это
    /// выключить; прерванный ход откладывает это до следующего.
    pub(super) fn finish_reply(&mut self, cancel: &CancelToken) {
        #[cfg(feature = "brain")]
        if !cancel.is_cancelled()
            && let Some(news) = self.brain.as_mut().and_then(crate::Brain::take_notice)
        {
            self.front.say(news, cancel);
        }
        self.front.finish_speech(cancel);
    }

    /// Была ли это просьба к памяти; «забудь» доходит и до живого разговора мозга.
    fn memory_turn(&mut self) -> Option<MemoryTurn> {
        let turn = self.front.take_memory_turn();
        #[cfg(feature = "brain")]
        if turn == Some(MemoryTurn::Forget) {
            self.forget_talk();
        }
        turn
    }

    /// Ответить на разобранную фразу: словами кода, навыком или мозгом. `true`, если её исполнил
    /// навык. `heard`: сами слова хозяина, `said`: они же для мозга, `run`: что исполнялось.
    fn answer(
        &mut self,
        reply: &TurnReply,
        (heard, said, run): (&str, &str, &str),
        by_code: bool,
        cancel: &CancelToken,
    ) -> bool {
        // После «да» остаток относится ко всей прежней просьбе, а не к этому слову.
        let whole = self.engine.whole(run);
        #[cfg(feature = "brain")]
        let entire = whole == run;
        let run = whole.as_str();
        if reply.needs_brain {
            if self.try_skill(run, cancel) {
                return true;
            }
            #[cfg(feature = "brain")]
            if entire && self.known_own(run) {
                return true;
            }
            if !self.talker_takes(heard, run) {
                self.ask_brain(said, run, cancel);
            }
        } else if by_code {
            #[cfg(feature = "brain")]
            if let Some(b) = self.brain.as_mut() {
                b.done_without(run, &reply.events);
            }
            self.say_answer(reply, run, cancel);
            // «открой Excel и сделай таблицу»: вторую половину разбор не понял.
            self.go_on(reply, (said, run), cancel);
        } else if let Some(by_skill) = self.go_on(reply, (said, run), cancel) {
            return by_skill;
        } else {
            if reply.pending_consent.is_none() {
                self.front.say_stock(&reply.text, cancel);
            } else {
                self.front.say(&reply.text, cancel);
            }
            // Имена отправителей в вопросе о коде хозяин слышит, а в историю они не идут.
            if let Some(read) = reply.aloud() {
                self.front.say(&read, cancel);
            }
        }
        false
    }

    /// Остаток просьбы, до которого код не дошёл или с которым не справился: знакомый доделает навык
    /// (кнопку с таким именем мозг мог уже найти в прошлый раз), новый мозг. `Some(true)`: взялся
    /// навык. `None`: остатка нет или отдать его некому.
    pub(super) fn go_on(
        &mut self,
        reply: &TurnReply,
        (said, run): (&str, &str),
        cancel: &CancelToken,
    ) -> Option<bool> {
        let rest = reply.for_brain(run)?;
        if self.try_skill_rest((run, rest), reply, cancel) {
            return Some(true);
        }
        if !self.has_brain() {
            return None;
        }
        #[cfg(feature = "brain")]
        if !code_succeeded(&reply.events) {
            self.untold.clone_from(&reply.text);
        }
        if rest == run {
            self.ask_brain(said, run, cancel);
        } else {
            self.ask_brain(&TurnReply::half_done(run, rest), rest, cancel);
        }
        Some(false)
    }

    /// Сказать ответ кода; если у него есть картина, она встаёт на экране вместе с фразой.
    fn say_answer(&mut self, reply: &TurnReply, run: &str, cancel: &CancelToken) {
        #[cfg(feature = "brain")]
        {
            let picture = self.engine.take_picture();
            // Остаток фразы ждёт мозга: экран достанется его делу.
            let more = reply.for_brain(run).is_some() && self.has_brain();
            if !picture.is_empty() && !more {
                self.front.show(reply, &picture, cancel);
                return;
            }
        }
        #[cfg(not(feature = "brain"))]
        let _ = run;
        // Ответ собран шаблоном кода: его звук берётся из кэша и копится в него.
        self.front.say_stock(&reply.text, cancel);
        if let Some(read) = reply.aloud() {
            self.front.say(&read, cancel);
        }
    }

    /// После удачного хода кодом запомнить выученные поправки слуха.
    fn commit_lessons(&mut self, by_code: bool, lessons: &[(String, String)]) {
        if by_code && !lessons.is_empty() {
            let pairs = self.hearing.commit(lessons);
            if pairs > 0 {
                self.front.emit(LoopEvent::Learned { pairs });
            }
        }
    }

    /// Пауза была сокращена ради «закрой X» с окном. Если итог уже не такое закрытие (окно ушло,
    /// появилось продолжение, имя не уверенное), закрытие не исполняем: переспрашиваем.
    fn refuse_stale_close(&mut self, quick: bool, run: &str, heard: &str) -> bool {
        let stale = quick
            && matches!(
                self.engine.probe(run),
                alfred_turn::Probe::Known {
                    kind: Some(alfred_domain::ActionKind::CloseApp { .. }),
                    ..
                }
            )
            && self.engine.close_end(run) != CloseEnd::Quick;
        if stale {
            self.front.emit(LoopEvent::NotUnderstood);
            self.front.begin_turn();
            let cancel = self.front.cancel.clone();
            self.front
                .say("Не уверен, что закрывать. Повторите.", &cancel);
            self.front.finish_speech(&cancel);
            self.front.end_turn();
            self.hearing.after_turn(heard, false);
        }
        stale
    }

    /// Короткая фраза после хода: итог дообучения, если он есть.
    pub(super) fn announce(&mut self) {
        let Some(phrase) = self.announcer.as_mut().and_then(|f| f()) else {
            return;
        };
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.front.say(&phrase, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
    }
}
