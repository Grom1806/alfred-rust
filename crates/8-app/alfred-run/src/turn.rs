//! Ход мозга: отправка фразы и потоковое исполнение плана с речью по мере появления строк.

use std::cell::RefCell;

use alfred_claude::BrainEvent;
use alfred_desktop::Desktop;
use alfred_domain::TurnEvent;
use alfred_ear::Recognizer;
use alfred_turn::{
    BrainOutcome, CancelToken, Clock, IntentLog, PlanReply, Rounds, ShowLine, ShowReply, ShowTask,
    TalkReply, TurnEngine, attach_tokens,
};
use alfred_voice::Tts;

use crate::Brain;
use crate::ahead::Ahead;
use crate::front::Front;

/// Мозг долго не начинает отвечать.
const THINKING: &str = "Ещё думаю.";

/// Итератор кусков мозга, который перед каждым куском разбирает услышанное потоком рядом:
/// перебивание действует, пока идёт ход. Пустой кусок значит, что мозг долго молчит: дальше он не
/// идёт, а хозяин слышит, что о нём не забыли.
struct Pumped<'a, 'b, I, R: Recognizer, T: Tts> {
    inner: I,
    front: &'a RefCell<&'b mut Front<R, T>>,
    cancel: &'a CancelToken,
}

impl<I, R, T> Iterator for Pumped<'_, '_, I, R, T>
where
    I: Iterator<Item = Box<str>>,
    R: Recognizer,
    T: Tts,
{
    type Item = Box<str>;

    fn next(&mut self) -> Option<Box<str>> {
        loop {
            if let Ok(mut f) = self.front.try_borrow_mut() {
                f.absorb();
            }
            let chunk = self.inner.next()?;
            if !chunk.is_empty() {
                return Some(chunk);
            }
            if let Ok(mut f) = self.front.try_borrow_mut() {
                f.say_still(THINKING, self.cancel);
            }
        }
    }
}

/// Прочитать ответ мозга, исполнить план по строкам, фразы сразу отдавать в речь. Ответ, с которого
/// дело начинается (`first`), звучит уже с первого предложения.
pub(crate) fn stream_plan<R, T, D, C, L>(
    engine: &mut TurnEngine<D, C, L>,
    front: &mut Front<R, T>,
    b: &mut Brain,
    (buffered, first): (Option<Vec<BrainEvent>>, bool),
    rounds: &mut Rounds,
    cancel: &CancelToken,
) -> (BrainOutcome, PlanReply)
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    // Спекулятивные итоги и токены собираем после хода, когда `b` снова свободен.
    let mut chunks = b.chunks(cancel, buffered.unwrap_or_default());
    chunks.tells_silence();
    // Срок считается по молчанию мозга между кусками (60 с), а не по времени исполнения шагов:
    // длинный макет с самопроверкой идёт дольше минуты, потолок хода 600 с. Отмена как прежде.
    let cell = RefCell::new(front);
    let ahead = RefCell::new(Ahead::new(first && engine.answers_aloud()));
    let plan = {
        let pumped = Pumped {
            inner: &mut chunks,
            front: &cell,
            cancel,
        };
        let pumped = pumped.inspect(|chunk| {
            let mut ahead = ahead.borrow_mut();
            let begun = ahead.is_begun();
            if let Ok(mut f) = cell.try_borrow_mut()
                && let Some(part) = ahead.hear(chunk)
            {
                f.say_part(&part, begun, cancel);
            }
        });
        let mut on_say = |s: &str| {
            if let Ok(mut f) = cell.try_borrow_mut() {
                match ahead.borrow_mut().rest(s) {
                    Some(rest) => f.say_rest(rest, cancel),
                    None if s == alfred_turn::STILL_DOING => f.say_still(s, cancel),
                    None if crate::lively::is_stock(s) => f.say_stock(s, cancel),
                    None => f.say(s, cancel),
                }
            }
        };
        engine.run_round(pumped, rounds, cancel, &mut on_say)
    };
    // План остановился на `done` (или отказе защиты): не ждём `result` мозга, хвост отпущен.
    let outcome = chunks.release();
    let mut plan = plan;
    plan.events.splice(0..0, engine.take_judged());
    plan.events.insert(0, chunks.round());
    if let Some(read) = plan.aloud() {
        cell.borrow_mut().say(&read, cancel);
    }
    count_tokens(b, &outcome, &mut plan.events);
    (outcome, plan)
}

/// Прочитать рассказ с живой картиной: каждая строка уходит в речь или на экран, как дописана.
pub(crate) fn stream_show<R, T, D, C, L>(
    engine: &mut TurnEngine<D, C, L>,
    front: &mut Front<R, T>,
    b: &mut Brain,
    buffered: Option<Vec<BrainEvent>>,
    task: ShowTask<'_>,
    tape: &mut Vec<Box<str>>,
    cancel: &CancelToken,
) -> (BrainOutcome, ShowReply)
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    let mut chunks = b.chunks(cancel, buffered.unwrap_or_default());
    chunks.tells_silence();
    let cell = RefCell::new(front);
    let mut reply = {
        let pumped = Pumped {
            inner: &mut chunks,
            front: &cell,
            cancel,
        };
        let mut tell = |line: ShowLine<'_>| {
            match line {
                ShowLine::Say(text) => tape.push(format!("say {text}").into()),
                ShowLine::Draw(line) => tape.push(line.into()),
                ShowLine::Act => {}
            }
            if let Ok(mut f) = cell.try_borrow_mut() {
                f.tell(line, cancel);
            }
        };
        engine.run_show(pumped, task, cancel, &mut tell)
    };
    let outcome = chunks.release();
    reply.events.insert(0, chunks.round());
    count_tokens(b, &outcome, &mut reply.events);
    (outcome, reply)
}

/// Прочитать ответ собеседника: каждая фраза уходит в речь, как дописана. Своего имени он вслух не
/// говорит: ответ может повторять чужие слова рядом, и с именем из колонок они стали бы делом.
pub(crate) fn stream_talk<R, T, D, C, L>(
    engine: &mut TurnEngine<D, C, L>,
    front: &mut Front<R, T>,
    b: &mut Brain,
    asked: &str,
    cancel: &CancelToken,
) -> (BrainOutcome, TalkReply)
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    let mut chunks = b.chunks(cancel, Vec::new());
    // «Ещё думаю» здесь не звучит: собеседник вправе промолчать, а слово вслух сочли бы его ответом.
    let cell = RefCell::new(front);
    let mut reply = {
        let pumped = Pumped {
            inner: &mut chunks,
            front: &cell,
            cancel,
        };
        let mut say = |text: &str| {
            if let Ok(mut f) = cell.try_borrow_mut() {
                f.say(&alfred_turn::unnamed(text), cancel);
            }
        };
        engine.run_talk(pumped, asked, cancel, &mut say)
    };
    let outcome = chunks.release();
    reply.events.insert(0, chunks.round());
    count_tokens(b, &outcome, &mut reply.events);
    (outcome, reply)
}

/// Токены ответа и выброшенной спекуляции: потраченное зря тоже видно в журнале.
fn count_tokens(b: &mut Brain, outcome: &BrainOutcome, events: &mut Vec<TurnEvent>) {
    if let BrainOutcome::Finished(stats) = outcome {
        attach_tokens(events, stats, false);
    }
    if let Some(wasted) = b.spec.take_wasted() {
        attach_tokens(events, &wasted, true);
    }
}
