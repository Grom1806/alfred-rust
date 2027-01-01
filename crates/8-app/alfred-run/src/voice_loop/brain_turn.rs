//! Ход мозга: запрос, ответ, итог и недоступность мозга.

#[cfg(feature = "brain")]
use std::{cell::Cell, rc::Rc};

use alfred_desktop::Desktop;
#[cfg(feature = "brain")]
use alfred_domain::Stage;
use alfred_domain::{BrainDownCode, TurnEvent};
use alfred_ear::Recognizer;
#[cfg(feature = "brain")]
use alfred_turn::{BrainOutcome, PlanReply, Rounds, ScreenBuilt, TurnEngine};
use alfred_turn::{CancelToken, Clock, IntentLog};
use alfred_voice::Tts;

use crate::LoopEvent;
use crate::front::Front;
#[cfg(feature = "brain")]
use crate::teller::{Handed, Talk};
#[cfg(feature = "brain")]
use crate::{Brain, Prepared, screen_text};
#[cfg(feature = "brain")]
use alfred_brains::ScreenText;
#[cfg(feature = "brain")]
use alfred_claude::BrainEvent;

use super::VoiceLoop;
#[cfg(feature = "brain")]
use super::own::OwnTurn;

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn has_brain(&self) -> bool {
        false
    }

    #[cfg(feature = "brain")]
    pub(super) const fn has_brain(&self) -> bool {
        self.brain.is_some()
    }

    /// Без мозга рассказов не бывает, и повторять нечего.
    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn again(&mut self, _run: &str, _heard: &str) -> bool {
        false
    }

    /// Без мозга не бывает и беседы.
    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn talker_takes(&mut self, _heard: &str, _run: &str) -> bool {
        false
    }

    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn took_talk(&mut self) -> bool {
        false
    }

    /// Без мозга начинать фразу раньше её конца некому.
    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn is_midway(&self) -> bool {
        false
    }

    #[cfg(not(feature = "brain"))]
    #[allow(clippy::unused_self)]
    pub(super) const fn letting_go(&mut self) -> bool {
        false
    }

    #[cfg(not(feature = "brain"))]
    pub(super) fn ask_brain(&mut self, _said: &str, _text: &str, cancel: &CancelToken) {
        no_brain(&mut self.front, cancel);
    }

    /// Фраза мозгу с руками; ответ идёт в `run_plan_with`, каждая фраза уходит в речь сразу.
    /// Возвращает его просьбу рассказать.
    #[cfg(feature = "brain")]
    pub(super) fn ask_doer(
        &mut self,
        said: &str,
        text: &str,
        cancel: &CancelToken,
    ) -> Option<Handed> {
        let untold = std::mem::take(&mut self.untold);
        let Self {
            front,
            engine,
            brain,
            brain_down,
            teller,
            told,
            talker,
            own,
            ..
        } = self;
        let Some(b) = brain.as_mut() else {
            no_brain(front, cancel);
            return None;
        };
        // Остаток фразы понятен только вместе с её началом: навыком он станет под всей фразой.
        let part = said.contains(alfred_turn::HALF_DONE);
        // «Продолжи» и «нет, не так»: мозгу идёт прежняя просьба, сделанное лежит рядом с экраном.
        let resume = engine.checkpoint_resume(text);
        let (said, text) = resume
            .as_ref()
            .map_or((said, text), |r| (r.request.as_str(), r.words.as_str()));
        if resume.is_none() {
            engine.think_ahead(text);
        }
        let in_talk = front.is_talking();
        let mut screen = || {
            let built = match &resume {
                Some(r) => engine.screen_context_resume(r),
                None => engine.screen_context_for(text),
            };
            Some(with_talk(built, told, in_talk))
        };
        let buffered = match b.prepare_with(said, &mut screen) {
            Ok(Prepared::Reused(buf)) => Some(buf),
            Ok(Prepared::Sent) => None,
            Err(e) => {
                // Все провайдеры на отдыхе или не запустились: следующая фраза попробует снова.
                engine.forget_ahead();
                b.note(text, None);
                not_started(front, brain_down, (&untold, &e), cancel);
                return None;
            }
        };
        engine.draft_ahead();
        told.clear();
        *brain_down = None;
        front.prepare_speech();
        front.emit(LoopEvent::BrainSent {
            reused: buffered.is_some(),
        });
        let rounds = rounds_with(teller.is_some(), own.is_open()).within_talk(in_talk);
        let (mut rounds, sits) = may_talk(rounds, talker.is_some());
        let (outcome, mut plan, left) = do_rounds(
            engine,
            front,
            b,
            buffered,
            &mut rounds,
            (said, text),
            cancel,
        );
        engine.end_rounds();
        if sits.get() {
            self.begin_talk(text, (&outcome, plan), cancel);
            return None;
        }
        if !left && outcome.is_cut() {
            cut_short(front, (&mut rounds, &mut plan), &untold, cancel);
        }
        let finished = !left && is_whole(&outcome);
        engine.deed_waits((said, text), &rounds);
        engine.checkpoint_round(text, &rounds, &plan, finished);
        let about = rounds.take_show();
        let skills = asked_skills(&mut rounds, cancel);
        // Удачный план мозга запоминается навыком: в следующий раз без модели. План, за которым
        // следует рассказ, навыком не станет.
        if finished && about.is_none() && !rounds.named_own() {
            learns(engine, (resume.is_some(), part), text, &plan);
        }
        let stopped = matches!(
            outcome,
            BrainOutcome::Cancelled | BrainOutcome::DeadlineExceeded
        );
        if stopped {
            // Раньше `note`: она кончает дело, и дочитывать может стать некого.
            b.abort_turn();
        }
        b.note(text, finished.then_some(&plan));
        let page = b.read_page();
        // Слов о странице мозг не хранит и сам: другим достаётся только вопрос.
        let answer = if page { "" } else { &plan.text };
        if let (true, Some(t)) = (front.is_talking(), talker.as_mut()) {
            t.answered_beside(text, answer, front.samples());
        }
        if let (None, Some(t)) = (&about, teller.as_mut()) {
            t.missed.add(text, answer);
        }
        report(front, plan.events, finished);
        if !stopped {
            wind_up(b, &outcome, front, brain_down);
        }
        if !skills.is_empty() {
            self.own = OwnTurn::Asked(skills);
        }
        about.map(|about| Handed { about, page })
    }
}

/// Запомнить способ. Продолжение (`goes_on`) это только хвост дела, и само оно навыком не станет. Другое
/// дело, если начало мозг сделал, пока хозяин говорил: способ это оба куска вместе. `part`: начал код.
#[cfg(feature = "brain")]
fn learns<D: Desktop, C: Clock, L: IntentLog>(
    engine: &mut TurnEngine<D, C, L>,
    (goes_on, part): (bool, bool),
    text: &str,
    plan: &PlanReply,
) {
    if goes_on {
        engine.learn_whole(text, plan);
    } else {
        engine.learn_done(part, text, plan);
    }
}

/// Может ли мозг перейти в беседу. Признак станет истиной, когда он в неё перейдёт.
#[cfg(feature = "brain")]
fn may_talk(rounds: Rounds, listener: bool) -> (Rounds, Rc<Cell<bool>>) {
    let sits = Rc::new(Cell::new(false));
    let rounds = if listener {
        rounds.with_talk(Rc::clone(&sits))
    } else {
        rounds
    };
    (rounds, sits)
}

/// Умения кода, которые назвал мозг; прерванному ходу они не нужны.
#[cfg(feature = "brain")]
fn asked_skills(rounds: &mut Rounds, cancel: &CancelToken) -> Vec<Box<str>> {
    let skills = std::iter::from_fn(|| rounds.take_own());
    skills.take_while(|_| !cancel.is_cancelled()).collect()
}

/// Начало дела: может ли мозг отдать слово рассказчику и назвать умение кода.
#[cfg(feature = "brain")]
pub(super) fn rounds_with(tells: bool, names_skills: bool) -> Rounds {
    let rounds = if tells {
        Rounds::with_show()
    } else {
        Rounds::default()
    };
    if names_skills {
        rounds.with_own()
    } else {
        rounds
    }
}

/// Круги одного дела: мозг пишет шаги, смотрит на новый экран и пишет следующие. `said` это слова
/// для мозга, `text` просьба. Возвращает ещё и то, ушёл ли хозяин из окна дела.
#[cfg(feature = "brain")]
pub(super) fn do_rounds<R, T, D, C, L>(
    engine: &mut TurnEngine<D, C, L>,
    front: &mut Front<R, T>,
    b: &mut Brain,
    buffered: Option<Vec<BrainEvent>>,
    rounds: &mut Rounds,
    (said, text): (&str, &str),
    cancel: &CancelToken,
) -> (BrainOutcome, PlanReply, bool)
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    let (mut outcome, mut plan) =
        crate::turn::stream_plan(engine, front, b, (buffered, true), rounds, cancel);
    engine.checkpoint_round(text, rounds, &plan, false);
    while plan.more && !cancel.is_cancelled() {
        let Some(screen) = engine.screen_context_round(text, rounds) else {
            let left = plan.left_to_owner();
            say_untold(front, rounds, &mut plan, cancel);
            let words = rounds.last_words(&mut plan);
            front.say(words.as_deref().unwrap_or(left), cancel);
            return (outcome, plan, true);
        };
        if !b.next_round(said, screen) {
            return (BrainOutcome::Failed, plan, false);
        }
        // «Прочитай помедленнее»: голос меняется до ответа, и сам ответ это покажет.
        while let Some(asked) = rounds
            .take_own_if(|p| crate::manner::asked(p).is_some())
            .and_then(|p| crate::manner::asked(&p))
        {
            front.manner.step(asked.step);
        }
        // За долгое дело открытое в начале соединение устарело.
        front.prepare_speech();
        let (o, next) = crate::turn::stream_plan(engine, front, b, (None, false), rounds, cancel);
        outcome = o;
        plan.join(next);
        engine.checkpoint_round(text, rounds, &plan, false);
    }
    (outcome, plan, false)
}

/// Мозг не запустился. `untold`: почему просьба не вышла у кода, этого хозяин ещё не слышал.
#[cfg(feature = "brain")]
fn not_started<R: Recognizer, T: Tts>(
    front: &mut Front<R, T>,
    brain_down: &mut Option<Box<str>>,
    (untold, e): (&str, &alfred_brains::ModelError),
    cancel: &CancelToken,
) {
    front.say(untold, cancel);
    front.say(BRAIN_OFF, cancel);
    brain_unavailable(front, brain_down, &short_reason(e), BrainDownCode::Start);
}

/// Дело оборвалось, а найденное в файлах ещё не прозвучало.
#[cfg(feature = "brain")]
fn say_untold<R: Recognizer, T: Tts>(
    front: &mut Front<R, T>,
    rounds: &mut Rounds,
    plan: &mut PlanReply,
    cancel: &CancelToken,
) {
    let Some(words) = rounds.untold(plan) else {
        return;
    };
    front.say(&words, cancel);
    if let Some(names) = plan.aloud() {
        front.say(&names, cancel);
    }
}

/// Мозг не договорил (лимит, срок, обрыв): без этих слов хозяин принял бы начало за всё. Не сказал он
/// ничего: хозяин слышит и то, почему просьба не вышла у кода.
#[cfg(feature = "brain")]
fn cut_short<R: Recognizer, T: Tts>(
    front: &mut Front<R, T>,
    (rounds, plan): (&mut Rounds, &mut PlanReply),
    untold: &str,
    cancel: &CancelToken,
) {
    say_untold(front, rounds, plan, cancel);
    // Сорвался сам вопрос, всё ли сделано: итог уже есть, и звучит он.
    if let Some(words) = rounds.last_words(plan) {
        front.say(&words, cancel);
        return;
    }
    if plan.text.is_empty() {
        front.say(untold, cancel);
    }
    front.say(STUCK, cancel);
}

/// Мозга нет совсем: фразу исполнить некому.
fn no_brain<R: Recognizer, T: Tts>(front: &mut Front<R, T>, cancel: &CancelToken) {
    front.say_no_brain(cancel);
    front.emit(LoopEvent::NotUnderstood);
    front.emit(LoopEvent::Turn(TurnEvent::BrainDown {
        reason: BrainDownCode::Absent,
    }));
}

/// Дочитан ли ответ мозга до конца.
#[cfg(feature = "brain")]
pub(super) const fn is_whole(outcome: &BrainOutcome) -> bool {
    match outcome {
        BrainOutcome::Finished(s) => !s.is_error,
        // План дописан строкой `done`; хвост хода мозг дочитает сам.
        BrainOutcome::Ended => true,
        _ => false,
    }
}

/// Ход мозга для журнала: события и чем он кончился.
#[cfg(feature = "brain")]
pub(super) fn report<R: Recognizer, T: Tts>(
    front: &Front<R, T>,
    events: Vec<TurnEvent>,
    finished: bool,
) {
    let done = brain_done(&events, finished);
    for e in events {
        front.emit(LoopEvent::Turn(e));
    }
    front.emit(LoopEvent::Turn(done));
    front.emit(LoopEvent::BrainDone { finished });
}

/// Ответ кончился не сам: бросить недочитанное или отметить, что мозг пропал.
#[cfg(feature = "brain")]
pub(super) fn wind_up<R: Recognizer, T: Tts>(
    b: &mut Brain,
    outcome: &BrainOutcome,
    front: &Front<R, T>,
    brain_down: &mut Option<Box<str>>,
) {
    match outcome {
        BrainOutcome::Finished(_) | BrainOutcome::Ended => {}
        BrainOutcome::Cancelled | BrainOutcome::DeadlineExceeded => b.abort_turn(),
        // Провайдер закрыт: маршрутизатор отдаст ход следующему при новой фразе.
        _ => brain_unavailable(front, brain_down, "ход мозга оборвался", BrainDownCode::Cut),
    }
}

/// Экран для мозга вместе с тем, что без него рассказал рассказчик. Рассказ впереди: всё, что
/// стоит в экране после метки браузера, мозг считает именами со страницы.
#[cfg(feature = "brain")]
pub(super) fn with_talk(built: ScreenBuilt, told: &Talk, in_talk: bool) -> ScreenText {
    let mut screen = screen_text(built);
    if !told.is_empty() {
        screen.full.insert_str(0, &told.block());
    }
    if in_talk {
        screen.full.insert_str(0, super::talk::GOES_ON);
    }
    screen
}

/// Мозг пропал посреди дела.
#[cfg(feature = "brain")]
const STUCK: &str = "Мозг перестал отвечать, дело не закончено.";

/// Ни один мозг не взял просьбу.
#[cfg(feature = "brain")]
const BRAIN_OFF: &str = "Мозг сейчас недоступен, это я не сделал.";

#[cfg(feature = "brain")]
/// Итог хода мозга для журнала: миллисекунды до первого токена и до конца последнего круга.
pub(super) fn brain_done(events: &[TurnEvent], finished: bool) -> TurnEvent {
    let at = |want: Stage| {
        events.iter().find_map(|e| match e {
            TurnEvent::Mark { stage, at_us, .. } if *stage == want => {
                u32::try_from(at_us / 1000).ok()
            }
            _ => None,
        })
    };
    let turn = events
        .iter()
        .find_map(|e| match e {
            TurnEvent::Started { turn, .. } => Some(*turn),
            _ => None,
        })
        .unwrap_or_else(|| alfred_domain::TurnId::new(0));
    let end = events.iter().rev().find_map(|e| match e {
        TurnEvent::Round { at_ms, ms, .. } => Some(at_ms.saturating_add(*ms)),
        _ => None,
    });
    TurnEvent::BrainDone {
        turn,
        first_ms: at(Stage::BrainFirstToken),
        end_ms: end
            .or_else(|| at(Stage::EndLine))
            .or_else(|| at(Stage::Finished)),
        finished,
    }
}

/// Короткая причина отказа мозга без текста ошибки: тот может нести пути, куски вывода
/// бэкенда и ключи. Только имя провайдера и вид ошибки.
#[cfg(feature = "brain")]
pub(super) fn short_reason(e: &alfred_brains::ModelError) -> String {
    match e {
        // Текст собран маршрутизатором как «провайдер: вид» и безопасен.
        alfred_brains::ModelError::Unavailable(s) => s.to_string(),
        other => format!("{:?}", other.kind()),
    }
}

/// Сообщить о недоступном мозге, если эту причину хозяин ещё не видел.
#[cfg(feature = "brain")]
pub(super) fn brain_unavailable<R: Recognizer, T: Tts>(
    front: &Front<R, T>,
    said: &mut Option<Box<str>>,
    reason: &str,
    code: BrainDownCode,
) {
    // В журнал уходит каждый отказ (только код), хозяину причина говорится один раз.
    front.emit(LoopEvent::Turn(TurnEvent::BrainDown { reason: code }));
    if said.as_deref() == Some(reason) {
        return;
    }
    *said = Some(reason.into());
    front.emit(LoopEvent::BrainUnavailable {
        reason: reason.into(),
    });
}

/// Все действия хода исполнены кодом и удались (хоть одно действие было).
pub(super) fn code_succeeded(events: &[TurnEvent]) -> bool {
    let mut any = false;
    for e in events {
        if let TurnEvent::Outcome { outcome, .. } = e {
            if !outcome.is_success() {
                return false;
            }
            any = true;
        }
    }
    any
}
