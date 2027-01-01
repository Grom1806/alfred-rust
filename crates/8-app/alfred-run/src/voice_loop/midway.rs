//! Делать, пока хозяин говорит.
//!
//! «Найди рейсы в Казань и покажи самый дешёвый»: первую просьбу он договорил и говорит вторую, а мозг
//! уже берётся за первую. Цикл слушает дальше: передумал, назвал срок или кончил другим, и начатое
//! бросается. Что меняет или удаляет, ждёт конца фразы ([`Phrase`]), слова мозга тоже: хозяина он не
//! перебивает. Дослушав, мозг получает остаток вместе со списком сделанного.

use std::sync::mpsc::Receiver;

use alfred_desktop::Desktop;
use alfred_domain::{BrainDownCode, Origin, TurnEvent};
use alfred_ear::{EarEvent, Recognizer};
use alfred_fuzzy::tidy;
use alfred_intent::{finished, rest_after, still_meant};
use alfred_turn::{CancelToken, Clock, HeadStart, IntentLog, Phrase, PlanReply, Rounds, TurnReply};
use alfred_voice::Tts;

use super::VoiceLoop;
use super::brain_turn::{
    brain_unavailable, do_rounds, is_whole, rounds_with, short_reason, wind_up, with_talk,
};
use crate::listen::Begun;
use crate::{AudioFrame, LoopEvent, Prepared};

/// Начало фразы, за которое мозг взялся раньше её конца.
pub(super) struct Midway {
    /// Законченная просьба, с правками слуха.
    part: String,
    head: HeadStart,
    plan: PlanReply,
    /// Что мозг сказал: прозвучит, когда фраза дослушана.
    words: String,
    /// Хозяин договорил раньше, чем начало было сделано: ход уже идёт.
    over: bool,
    /// Он успел попросить другое: остаток этой фразы не нужен.
    barged: bool,
}

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    pub(super) const fn is_midway(&self) -> bool {
        self.midway.is_some()
    }

    /// Начало фразы уже делали: остальное хозяин договорит, раньше срока за неё не берётся и код.
    pub(super) fn goes_on_midway(&mut self, text: &str) -> bool {
        if let (true, Some(b)) = (self.midway.is_some(), self.brain.as_mut()) {
            b.outgrown(text);
        }
        self.midway.is_some()
    }

    /// Хозяин договорил просьбу и говорит следующую: сделать первую. `raw`: фраза как услышана, `text`:
    /// с правками слуха. Возвращается, когда мозг кончил; слушает всё это время поток рядом.
    pub(super) fn begin_midway(
        &mut self,
        raw: &str,
        text: &str,
        rx: &mut Receiver<AudioFrame>,
    ) -> bool {
        if !self.follows || self.midway.is_some() || self.brain.is_none() {
            return false;
        }
        let (Some(heard), Some(done)) = (finished(raw), finished(text)) else {
            return false;
        };
        // Пока код делал своё, хозяин мог договорить или поправиться.
        let still = |e: &EarEvent| matches!(e, EarEvent::Partial { text, .. } if still_meant(text, heard.part));
        if !done.shows
            || !self.front.pending.iter().all(still)
            || tidy(&self.fix_partial(heard.part)) != tidy(done.part)
        {
            return false;
        }
        let Some(rest) = self.for_brain(done.part) else {
            return false;
        };
        if self.waits_for_end(done.part, rest.text)
            || self.tells(rest.text)
            || self.engine.skill_begins(done.part)
        {
            return false;
        }
        // Окно, открытое этой же фразой, ещё пустое: со следующими словами попробуем снова.
        if rest.fresh && !rest.drawn(&self.engine.screen_context_for(rest.text)) {
            return false;
        }
        let said = if rest.text.len() < done.part.len() {
            TurnReply::half_done(done.part, rest.text).into_owned()
        } else {
            let Self {
                engine, hearing, ..
            } = self;
            // Догадка, начатая в паузе после этих слов, подойдёт целиком.
            hearing.said_so_far(heard.part, &mut |t| engine.probe(t))
        };
        // Сам код последнюю просьбу раньше срока уже не начнёт.
        self.hold.offer(raw, text, false);
        let (cancel, phrase) = (self.front.cancel.clone(), Phrase::default());
        self.front.hold_words(Begun {
            part: heard.part.to_owned(),
            cancel: cancel.clone(),
            phrase: phrase.clone(),
        });
        self.front.emit(LoopEvent::Speculating);
        let made = self.beside(rx, |s| {
            s.make_head((done.part, &said, rest.text), &phrase, &cancel)
        });
        let (words, over) = self.front.take_held();
        let dropped = self.front.cancel.is_cancelled();
        if dropped {
            // Начатое бросил слух, а у самой фразы своя судьба.
            self.front.cancel = CancelToken::new();
        }
        self.midway = made.map(|(head, plan)| Midway {
            part: done.part.to_owned(),
            head,
            plan,
            words,
            over,
            barged: cancel.is_cancelled() && !dropped,
        });
        true
    }

    /// Мозг делает `part`; `said`: она же для мозга, `rest`: что в ней осталось после кода.
    fn make_head(
        &mut self,
        (part, said, rest): (&str, &str, &str),
        phrase: &Phrase,
        cancel: &CancelToken,
    ) -> Option<(HeadStart, PlanReply)> {
        let Self {
            front,
            engine,
            brain,
            brain_down,
            told,
            own,
            ..
        } = self;
        let b = brain.as_mut()?;
        engine.head_begins(part, phrase, cancel);
        engine.think_ahead(rest);
        let mut screen = || Some(with_talk(engine.screen_context_for(rest), told, false));
        let buffered = match b.prepare_with(said, &mut screen) {
            Ok(Prepared::Reused(buf)) => Some(buf),
            Ok(Prepared::Sent) => None,
            Err(e) => {
                brain_unavailable(front, brain_down, &short_reason(&e), BrainDownCode::Start);
                let none = PlanReply::default();
                let head = engine.head_ends(&Rounds::default(), &none, false);
                return Some((head, none));
            }
        };
        engine.draft_ahead();
        told.clear();
        *brain_down = None;
        let mut rounds = rounds_with(false, own.is_open());
        let (outcome, mut plan, left) = do_rounds(
            engine,
            front,
            b,
            buffered,
            &mut rounds,
            (said, rest),
            cancel,
        );
        let finished = !left && is_whole(&outcome) && !cancel.is_cancelled();
        let head = engine.head_ends(&rounds, &plan, finished);
        b.head_over(&plan);
        wind_up(b, &outcome, front, brain_down);
        // Время в журнале считается от конца фразы, а он ещё впереди.
        let timing = |e: &TurnEvent| matches!(e, TurnEvent::Mark { .. } | TurnEvent::Round { .. });
        plan.events.retain(|e| !timing(e));
        Some((head, plan))
    }

    /// Начало фразы сделано, а хозяин замолчал: мозг берётся за остальное, не дожидаясь её конца.
    pub(super) fn guess_rest(&mut self, text: &str) {
        let Self {
            front,
            engine,
            brain,
            brain_down,
            told,
            midway,
            ..
        } = self;
        let (Some(b), Some(m)) = (brain.as_mut(), midway.as_ref()) else {
            return;
        };
        let rest = rest_after(text, &m.part).filter(|_| m.head.is_whole());
        // Из одного слова ясно, что хозяин продолжит.
        let Some(rest) = rest.filter(|r| r.split_whitespace().nth(1).is_some()) else {
            return;
        };
        let said = TurnReply::half_done(text, rest);
        let mut screen = || {
            let built = engine.head_screen(text, rest, &m.head);
            Some(with_talk(built, told, false))
        };
        match b.on_stable_partial_with(&said, Origin::OWNER_VOICE, &mut screen) {
            Ok(true) => front.emit(LoopEvent::Speculating),
            Ok(false) => {}
            Err(e) => brain_unavailable(front, brain_down, &short_reason(&e), BrainDownCode::Start),
        }
    }

    /// Фраза дослушана. `true`: её начало уже сделано, и остальное тоже; `false`: ничего не сделано, и
    /// она идёт обычным путём. `said`: слова для мозга, `run`: просьба.
    pub(super) fn finish_midway(&mut self, said: &str, run: &str) -> bool {
        let Some(m) = self.midway.take_if(|m| !m.barged) else {
            let barged = self.midway.is_some();
            self.drop_midway();
            return barged;
        };
        let rest = rest_after(run, &m.part).filter(|_| m.head.is_whole());
        if rest.is_none() && !m.head.began() {
            self.forward(&m.plan.events);
            if let Some(b) = self.brain.as_mut() {
                b.spec.goes_on = false;
            }
            return false;
        }
        if !m.over {
            self.front.begin_turn();
        }
        self.forward(&m.plan.events);
        let cancel = self.front.cancel.clone();
        if rest.is_some() {
            for line in m.words.lines() {
                self.front.say(line, &cancel);
            }
        }
        match rest {
            Some("") => {
                self.engine.head_is_all(run, &cancel);
                if let Some(b) = self.brain.as_mut() {
                    b.note(run, Some(&m.plan));
                }
            }
            Some(rest) => {
                let said = TurnReply::half_done(run, rest);
                self.engine
                    .head_goes_on((run, &said), Some(rest), &m.head, &cancel);
                self.ask_brain(&said, run, &cancel);
            }
            None => {
                self.engine
                    .head_goes_on((run, said), None, &m.head, &cancel);
                self.ask_brain(said, run, &cancel);
            }
        }
        self.finish_reply(&cancel);
        self.front.end_turn();
        self.run_own();
        true
    }

    /// Фраза брошена: «стоп», она не нам или началась другая.
    pub(super) fn drop_midway(&mut self) {
        let Some(m) = self.midway.take() else {
            return;
        };
        self.forward(&m.plan.events);
        self.front.end_turn();
        if let Some(b) = self.brain.as_mut() {
            b.note(&m.part, None);
        }
    }
}
