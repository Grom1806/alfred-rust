//! Рассказ с живой картиной: кто отвечает первым и как два мозга передают друг другу слово.

use std::borrow::Cow;

use alfred_desktop::Desktop;
use alfred_domain::Origin;
use alfred_ear::Recognizer;
use alfred_turn::{BrainOutcome, CancelToken, Clock, IntentLog, ShowLine, ShowReader, ShowTask};
use alfred_voice::Tts;

use super::VoiceLoop;
use super::brain_turn::{brain_done, wind_up};
use crate::shelf::{Question, Tale, question};
use crate::talk::TalkHeard;
use crate::teller::{Handed, Teller};
use crate::{Brain, LoopEvent, Prepared};

/// Рассказчик пропал посреди рассказа.
const UNFINISHED: &str = "Мозг перестал отвечать, рассказ не закончен.";

/// Обычный мозг попросил рассказать, а рассказчик не смог.
const NO_STORY: &str = "Не получилось рассказать, спросите ещё раз.";

/// Приписка к просьбе, которую обычный мозг уже исполнил.
const HANDED: &str =
    "\n(Everything else is done. Now tell; what to tell about and the facts are in the data.)";

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Фраза без ответа кода. `said` — что услышано (возможно, несколько вариантов), `text` — по
    /// какой фразе учить навык. Вопрос сразу идёт рассказчику, остальное мозгу с руками, и каждый
    /// может отдать слово другому.
    pub(super) fn ask_brain(&mut self, said: &str, text: &str, cancel: &CancelToken) {
        // Начало фразы уже сделал код: рассказчику нужен только остаток.
        let ask = if said.contains(alfred_turn::HALF_DONE) {
            text
        } else {
            said
        };
        // Несколько вариантов услышанного: какой вопрос прозвучал, неизвестно.
        if self.tells(text)
            && (ask == text && self.play_found(text, cancel) || self.tell(ask, text, None, cancel))
        {
            self.untold.clear();
            return;
        }
        if let Some(t) = self.teller.as_mut() {
            t.dismiss();
        }
        let Some(handed) = self.ask_doer(said, text, cancel) else {
            return;
        };
        if !cancel.is_cancelled() && !self.tell(ask, text, Some(&handed), cancel) {
            self.front.say(NO_STORY, cancel);
        }
    }

    /// Начинать ли с рассказчика.
    pub(super) fn tells(&mut self, text: &str) -> bool {
        self.teller.is_some()
            && !self.engine.awaiting_consent()
            // «Почему?» сразу после отказа кода: о нём рассказчик не знает.
            && !self.engine.has_last_word()
            && alfred_turn::may_explain(text, self.front.is_drawn())
            && !self.engine.amends(text)
            && !self.engine.carries_on(text)
    }

    /// Вопрос, на который может найтись готовый рассказ.
    fn found(&self, text: &str) -> Option<(Question, Tale)> {
        let question = question(text, self.front.is_drawn())?;
        let tale = self.shelf.as_ref()?.find(text, &question)?;
        Some((question, tale))
    }

    /// Ответ на фразу уже есть, рассказчика будить незачем.
    pub(super) fn ready(&self, text: &str) -> bool {
        let drawn = self.front.is_drawn();
        let again = |s: &crate::shelf::Shelf| s.asked_again(text, drawn, (self.clock)()).is_some();
        self.shelf.as_ref().is_some_and(again) || self.found(text).is_some()
    }

    /// Ответить с полки. `false`: там этого нет.
    fn play_found(&mut self, text: &str, cancel: &CancelToken) -> bool {
        let Some((question, tale)) = self.found(text) else {
            return false;
        };
        if let Some(shelf) = self.shelf.as_ref() {
            shelf.touch(&question);
        }
        self.retell(&tale, cancel);
        true
    }

    /// «Покажи ещё раз» сразу после рассказа. `true`: фраза исполнена. Спрашивают раньше движка:
    /// это про рассказ, а не про прошлое дело.
    pub(super) fn again(&mut self, run: &str, heard: &str) -> bool {
        // Ждём «да» или «нет»: это ответ, а не просьба повторить.
        if self.engine.awaiting_consent() {
            return false;
        }
        let drawn = self.front.is_drawn();
        let now = (self.clock)();
        let Some(tale) = (self.shelf.as_mut()).and_then(|s| s.again(run, drawn, now)) else {
            return false;
        };
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.retell(&tale, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
        self.hearing.after_turn(heard, true);
        true
    }

    /// Сыграть готовый рассказ тем же путём, что и живой, не будя мозг.
    fn retell(&mut self, tale: &Tale, cancel: &CancelToken) {
        self.drop_guesses();
        self.front.prepare_show();
        self.front.emit(LoopEvent::Retold);
        let mut reader = ShowReader::new(&tale.asked);
        let mut said = String::new();
        for line in &tale.lines {
            // «Стоп» и перебивание действуют между строками, как в живом рассказе.
            self.front.absorb();
            if cancel.is_cancelled() {
                break;
            }
            match reader.line(line) {
                Some(line @ ShowLine::Say(text)) => {
                    if !said.is_empty() {
                        said.push(' ');
                    }
                    said.push_str(text);
                    self.front.tell(line, cancel);
                }
                Some(line) => self.front.tell(line, cancel),
                None => {}
            }
        }
        self.front.told(cancel);
        let finished = !cancel.is_cancelled();
        self.front.emit(LoopEvent::BrainDone { finished });
        if let Some(doer) = self.brain.as_mut() {
            doer.note(&tale.asked, None);
        }
        let said = if tale.own { said.as_str() } else { "" };
        self.told.add(&tale.asked, said);
        if let Some(t) = self.teller.as_mut() {
            t.replayed(&tale.asked, said);
        }
        let now = (self.clock)();
        if let Some(shelf) = self.shelf.as_mut() {
            shelf.remember(tale.clone(), now);
        }
    }

    /// Дать слово рассказчику. `handed`: рассказать просит обычный мозг, остальное он уже сделал.
    /// `false`: это не рассказ или его не вышло, хозяин ещё ничего не услышал.
    fn tell(
        &mut self,
        ask: &str,
        text: &str,
        handed: Option<&Handed>,
        cancel: &CancelToken,
    ) -> bool {
        let Self {
            front,
            engine,
            brain,
            brain_down,
            teller,
            told,
            shelf,
            clock,
            ..
        } = self;
        let Some(teller) = teller.as_mut() else {
            return false;
        };
        // На полку идёт только ответ на сами эти слова, начатый с чистого листа.
        let drawn = front.is_drawn();
        let fits = handed.is_none() && ask == text && !teller.continues(text, drawn);
        let question = fits.then(|| question(text, drawn)).flatten();
        let ask = match handed {
            Some(_) => Cow::Owned(format!("{ask}{HANDED}")),
            None => Cow::Borrowed(ask),
        };
        let (b, mut facts) = teller.brief(handed, front.is_drawn());
        let buffered = match b.prepare_with(&ask, &mut || facts.take()) {
            Ok(Prepared::Reused(buf)) => Some(buf),
            Ok(Prepared::Sent) => None,
            Err(_) => return false,
        };
        // Догадка обычного мозга о той же фразе не пригодится.
        if let Some(doer) = brain.as_mut() {
            doer.dismiss();
        }
        front.prepare_show();
        front.emit(LoopEvent::Telling {
            reused: buffered.is_some(),
        });
        let task = ShowTask {
            asked: text,
            handed: handed.is_some(),
        };
        let mut lines = Vec::new();
        let (outcome, reply) =
            crate::turn::stream_show(engine, front, b, buffered, task, &mut lines, cancel);
        if !reply.act {
            if outcome.is_cut() {
                front.tell(ShowLine::Say(UNFINISHED), cancel);
            }
            front.told(cancel);
        }
        wind_up(b, &outcome, front, brain_down);
        let finished = !reply.act && !outcome.is_cut() && outcome != BrainOutcome::Cancelled;
        let done = brain_done(&reply.events, finished);
        for e in reply.events {
            front.emit(LoopEvent::Turn(e));
        }
        if reply.act {
            return false;
        }
        front.emit(LoopEvent::Turn(done));
        front.emit(LoopEvent::BrainDone { finished });
        // О просьбе, которую отдал он сам, обычный мозг уже записал.
        if let Some(doer) = brain.as_mut().filter(|_| handed.is_none()) {
            doer.note(text, None);
        }
        // Пересказ чужого мозг с руками принял бы за слова хозяина и свои: ему только вопрос.
        let own = teller.told();
        told.add(text, if own { &reply.text } else { "" });
        if let Some(shelf) = shelf.as_mut() {
            let whole = !cancel.is_cancelled()
                && match &outcome {
                    BrainOutcome::Finished(s) => !s.is_error,
                    BrainOutcome::Ended => true,
                    _ => false,
                };
            if let Some(question) = question.filter(|_| whole && own && !teller.knows_owner()) {
                shelf.put(&question, &lines);
            }
            let asked = text.into();
            shelf.remember(Tale { asked, lines, own }, clock());
        }
        true
    }

    /// «Забудь»: сказанное уходит и из живых разговоров всех мозгов.
    pub(super) fn forget_talk(&mut self) {
        self.told.clear();
        if let Some(b) = self.brain.as_mut() {
            b.forget_talk();
        }
        if let Some(t) = self.teller.as_mut() {
            t.forget_talk();
        }
        if let Some(t) = self.talker.as_mut() {
            t.forget();
            // Сказанное, пока шло дело, до него ещё не дошло.
            let words = |h: &TalkHeard| matches!(h, TalkHeard::Said { .. });
            self.front.talk_heard.retain(|h| !words(h));
        }
    }

    /// Хозяин ещё говорит: догадки по началу фразы больше не нужны, а рассказчику, если слышен
    /// вопрос, пора просыпаться.
    pub(super) fn follow(&mut self, text: &str) {
        if let Some(b) = self.brain.as_mut() {
            b.outgrown(text);
        }
        let drawn = self.front.is_drawn();
        // Ответ уже лежит на полке: будить рассказчика незачем.
        let ready = self.ready(text);
        if let Some(t) = self.teller.as_mut() {
            if ready {
                t.dismiss();
            } else {
                t.follow(text, drawn);
            }
        }
    }

    /// Прерванную догадку кто-то из мозгов ещё не отпустил.
    pub(super) fn letting_go(&mut self) -> bool {
        self.brain.as_mut().is_some_and(Brain::letting_go)
            || self.teller.as_mut().is_some_and(Teller::letting_go)
    }

    /// Ответ не понадобится: бросить начатое по неоконченной фразе.
    pub(super) fn drop_guesses(&mut self) {
        if let Some(b) = self.brain.as_mut() {
            b.drop_speculation();
        }
        if let Some(t) = self.teller.as_mut() {
            t.dismiss();
        }
    }

    /// Начать рассказ по неоконченной фразе. `false`: первым отвечает не рассказчик.
    pub(super) fn tell_ahead(&mut self, text: &str) -> bool {
        if !self.tells(text) {
            return false;
        }
        if self.ready(text) {
            if let Some(t) = self.teller.as_mut() {
                t.dismiss();
            }
            return true;
        }
        let drawn = self.front.is_drawn();
        if let Some(t) = self.teller.as_mut() {
            let (b, mut facts) = t.brief(None, drawn);
            let begun = b.on_stable_partial_with(text, Origin::OWNER_VOICE, &mut || facts.take());
            // О недоступном мозге скажет ответ на саму фразу.
            if matches!(begun, Ok(true)) {
                self.front.emit(LoopEvent::Speculating);
            }
        }
        true
    }
}
