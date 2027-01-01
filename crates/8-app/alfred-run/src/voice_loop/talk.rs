//! Беседа в цикле голоса: кому и когда отвечает собеседник.
//!
//! У него свой мозг, без рук и без экрана. Слова беседы живут только здесь и уходят вместе с ней: ни
//! мозгу с руками, ни рассказчику, ни памяти, ни диску, ни журналу они не достаются. К делу ведёт
//! одно: фраза хозяина с именем. Её всегда первым слышит мозг с руками, и её одну: собеседник не
//! знает ни дел, ни экрана и только разговаривал бы вместо дела (журнал хозяина 24.12, шесть раз).
//! Если дела в ней нет, мозг снова пишет `talk on`, и беседа идёт дальше.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;

use alfred_desktop::Desktop;
use alfred_domain::BrainDownCode;
use alfred_ear::Recognizer;
use alfred_turn::{BrainOutcome, CancelToken, Clock, IntentLog, PlanReply, TalkEnd, TurnEngine};
use alfred_voice::Tts;

use super::VoiceLoop;
use super::brain_turn::{brain_unavailable, is_whole, report, short_reason, wind_up};
use crate::addressing::mentions_name;
use crate::front::Front;
use crate::talk::{BESIDE, CALLED, Farewell, Talk, TalkHeard, keep_last};
use crate::teller::Make;
use crate::{AudioFrame, Brain, LoopEvent};

/// Обычный мозг начал беседу молча: хозяин должен узнать, что его слушают.
const LISTENING: &str = "Я вас слушаю.";
/// Ответ на «пока».
const BYE: &str = "До встречи.";
/// Ни один мозг не взялся отвечать.
const NOBODY: &str = "Мозг сейчас недоступен, поговорим позже.";
/// Ответ оборвался раньше первого слова.
const LOST: &str = "Простите, я отвлёкся. Повторите, пожалуйста.";
/// Мозгу с руками: беседа идёт, но её слов он не видит.
pub(super) const GOES_ON: &str = "A talk with the owner goes on, somebody else listens there.\n";
/// Сколько знаков беседы пересказывать процессу, который её не помнит.
const RECAP: usize = 1500;

/// Собеседник и то, как его собрать.
pub(super) struct Talker {
    make: Make,
    /// Идущая беседа.
    now: Option<Chat>,
    /// Фразу, которую цикл разбирает сейчас, забрала беседа.
    took: bool,
}

impl Talker {
    pub(super) const fn new(make: Make) -> Self {
        Self {
            make,
            now: None,
            took: false,
        }
    }

    /// «Забудь»: беседа идёт дальше с чистого листа, и процесс для неё новый. Уходит и то, на что
    /// ещё не ответили.
    pub(super) fn forget(&mut self) {
        if let Some(chat) = self.now.as_mut() {
            drop(chat.talk.take());
            chat.said.clear();
            chat.aside.clear();
            chat.brain = (self.make)();
            chat.brain.warm();
        }
    }

    /// На сказанное по имени посреди беседы ответил мозг с руками: беседа жива и знает об этом.
    pub(super) fn answered_beside(&mut self, asked: &str, answer: &str, now: u64) {
        if let Some(chat) = self.now.as_mut() {
            let answer = Some(answer).filter(|a| !a.is_empty());
            let lines = std::iter::once(line(CALLED, asked)).chain(answer.map(|a| line(OWN, a)));
            chat.missed(lines);
            chat.talk.answered(now);
        }
    }
}

/// Одна беседа.
struct Chat {
    talk: Talk,
    brain: Brain,
    /// Сказанное обоими, по строке на реплику.
    said: VecDeque<String>,
    /// Сказанное по имени и ответы мозга с руками: собеседник о них ещё не знает.
    aside: Vec<String>,
}

/// Своя реплика в пересказе.
const OWN: &str = "Альфред";

/// Реплика одной строкой, с пометкой, чья она.
fn line(who: &str, text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    format!("{who}: {}", words.join(" "))
}

impl Chat {
    /// Дописать в пересказ сказанное ему и его ответ; старое уходит с начала.
    fn remember(&mut self, asked: &str, answer: &str) {
        self.said.extend(asked.lines().map(str::to_owned));
        self.said.push_back(line(OWN, answer));
        keep_last(&mut self.said, RECAP);
    }

    /// То же о словах, которых собеседник не слышал: отвечал не он.
    fn missed(&mut self, lines: impl Iterator<Item = String>) {
        for line in lines {
            self.said.push_back(line.clone());
            self.aside.push(line);
        }
        keep_last(&mut self.said, RECAP);
    }

    /// Просьба собеседнику: новые слова, а перед ними прежние, которых его процесс не помнит.
    fn request(&self, words: &str) -> String {
        let (before, lines) = if self.brain.recalls() {
            ("Meanwhile:\n", Vec::from_iter(&self.aside))
        } else {
            ("Earlier in this talk:\n", Vec::from_iter(&self.said))
        };
        if lines.is_empty() {
            return words.to_owned();
        }
        let mut full = String::from(before);
        for line in lines {
            full.push_str(line);
            full.push('\n');
        }
        full.push_str("Said now:\n");
        full.push_str(words);
        full
    }
}

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Хозяин хочет не дела, а поговорить: так ответил обычный мозг. Дела за этой фразой нет, и о ней
    /// не узнают ни память, ни навыки, ни рассказчик, ни «продолжи». Если беседа уже идёт, а мозг
    /// ничего не сказал, на эти слова отвечает собеседник: он знает, о чём шла речь.
    pub(super) fn begin_talk(
        &mut self,
        asked: &str,
        (outcome, plan): (&BrainOutcome, PlanReply),
        cancel: &CancelToken,
    ) {
        let Self {
            front,
            engine,
            brain,
            brain_down,
            talker,
            ..
        } = self;
        let (Some(doer), Some(talker)) = (brain.as_mut(), talker.as_mut()) else {
            return;
        };
        talker.took = true;
        engine.deed_was_talk();
        report(front, plan.events, is_whole(outcome));
        wind_up(doer, outcome, front, brain_down);
        doer.leave_deed();
        // Перебили раньше, чем он сел слушать: беседы не было.
        if cancel.is_cancelled() {
            return;
        }
        if front.is_talking() && talker.now.is_some() {
            let now = front.samples();
            if !plan.text.is_empty() {
                talker.answered_beside(asked, &plan.text, now);
            } else if let Some(chat) = talker.now.as_mut() {
                chat.talk.answered(now);
                chat.talk.hear(CALLED, asked, now);
            }
            return;
        }
        let mut answer = plan.text;
        if answer.is_empty() {
            LISTENING.clone_into(&mut answer);
            front.say_stock(LISTENING, cancel);
        }
        front.talk(true);
        if !front.is_talking() {
            return;
        }
        let mut brain = (talker.make)();
        brain.warm();
        let mut chat = Chat {
            talk: Talk::new(front.samples()),
            brain,
            said: VecDeque::new(),
            aside: Vec::new(),
        };
        chat.missed([line(CALLED, asked), line(OWN, &answer)].into_iter());
        talker.now = Some(chat);
    }

    /// Фраза хозяина, которой код не узнал, посреди беседы. Сказанное по имени идёт обычным путём,
    /// а услышанное перед ним без имени остаётся беседе. Истина: и сама фраза досталась ей.
    pub(super) fn talker_takes(&mut self, heard: &str, run: &str) -> bool {
        let Self {
            front,
            engine,
            talker,
            ..
        } = self;
        let left = |h: &TalkHeard| matches!(h, TalkHeard::Bye(_));
        if !front.is_talking() || front.talk_heard.iter().any(left) || engine.carries_on(run) {
            return false;
        }
        let Some(talker) = talker.as_mut() else {
            return false;
        };
        let Some(chat) = talker.now.as_mut() else {
            return false;
        };
        // Сказанное раньше встаёт перед ней. Прощаний здесь нет, они проверены выше.
        for earlier in front.talk_heard.drain(..) {
            let _ = chat.talk.listen(earlier);
        }
        // Без имени сюда доходит только «да» на вопрос, который успел устареть: это слова рядом.
        if mentions_name(heard) || !alfred_turn::is_consent_answer(heard) {
            // Ответит мозг с руками, и второй ответ поверх его слов не нужен.
            let beside = chat.talk.take();
            chat.missed(beside.lines().map(str::to_owned));
            return false;
        }
        chat.talk.hear(BESIDE, heard, front.samples());
        engine.deed_was_talk();
        talker.took = true;
        true
    }

    /// Забрала ли беседа фразу, которую цикл только что разобрал.
    pub(super) fn took_talk(&mut self) -> bool {
        (self.talker.as_mut()).is_some_and(|t| std::mem::take(&mut t.took))
    }

    /// Оборот беседы: разобрать услышанное, проститься или ответить, когда пора.
    pub(super) fn converse(&mut self, rx: &mut Receiver<AudioFrame>) {
        let Self { front, talker, .. } = self;
        let Some(talker) = talker.as_mut() else {
            return;
        };
        let Some(chat) = talker.now.as_mut() else {
            return;
        };
        if !front.is_talking() {
            // «Стоп» и «не слушай» кончают беседу сами.
            talker.now = None;
            return;
        }
        let bye = std::iter::from_fn(|| front.talk_heard.pop_front())
            .find_map(|heard| chat.talk.listen(heard));
        let now = front.samples();
        let sounding = front.is_sounding();
        if sounding {
            chat.talk.alive(now);
        }
        if bye.is_some() || chat.talk.over(now) {
            self.part();
            if bye == Some(Farewell::Aloud) {
                self.say_bye();
            }
        } else if chat.talk.due(now) && !sounding && front.pending.is_empty() {
            self.beside(rx, Self::reply_in_talk);
        }
    }

    /// Беседа окончена: собеседник уходит, и всё сказанное вместе с ним.
    fn part(&mut self) {
        self.front.talk(false);
        if let Some(t) = self.talker.as_mut() {
            t.now = None;
        }
    }

    fn say_bye(&mut self) {
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.front.say_stock(BYE, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
    }

    /// Ответить на всё, что сказано с прошлого ответа.
    fn reply_in_talk(&mut self) {
        // После вопроса о деле говорили уже не о нём. Иначе «да» на слова собеседника выключило бы
        // компьютер. Слух во время ответа спрашивает о вопросе у `front`, поэтому снят он и там.
        self.engine.drop_consent();
        self.pending_delete = None;
        self.front.expect_answer(false);
        let Self {
            front,
            engine,
            brain_down,
            talker,
            ..
        } = self;
        let Some(chat) = talker.as_mut().and_then(|t| t.now.as_mut()) else {
            return;
        };
        let words = chat.talk.take();
        front.begin_turn();
        front.yields(chat.talk.yields());
        let cancel = front.cancel.clone();
        let (end, text) = answer(engine, front, chat, brain_down, &words, &cancel);
        front.yields(false);
        self.finish_reply(&cancel);
        self.front.end_turn();
        // Неуслышанный ответ будет на всё сразу.
        let unheard = cancel.is_cancelled() && !self.front.has_spoken();
        let now = self.front.samples();
        let Some(chat) = self.talker.as_mut().and_then(|t| t.now.as_mut()) else {
            return;
        };
        if unheard {
            chat.talk.put_back(&words);
            return;
        }
        chat.aside.clear();
        if end != TalkEnd::NotMine {
            chat.remember(&words, &text);
        }
        let over = match end {
            TalkEnd::Over => true,
            TalkEnd::NotMine => chat.talk.not_mine(),
            TalkEnd::Goes => {
                chat.talk.answered(now);
                false
            }
        };
        if over {
            self.part();
        }
    }
}

/// Спросить собеседника. Возвращает, что дальше с беседой, и всё, что он сказал вслух.
fn answer<R, T, D, C, L>(
    engine: &mut TurnEngine<D, C, L>,
    front: &mut Front<R, T>,
    chat: &mut Chat,
    brain_down: &mut Option<Box<str>>,
    words: &str,
    cancel: &CancelToken,
) -> (TalkEnd, String)
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    let request = chat.request(words);
    if let Err(e) = chat.brain.prepare(&request) {
        front.say(NOBODY, cancel);
        let reason = short_reason(&e);
        brain_unavailable(front, brain_down, &reason, BrainDownCode::Start);
        return (TalkEnd::Over, String::new());
    }
    front.prepare_speech();
    front.emit(LoopEvent::BrainSent { reused: false });
    let (outcome, reply) = crate::turn::stream_talk(engine, front, &mut chat.brain, words, cancel);
    if outcome.is_cut() && reply.text.is_empty() {
        front.say_stock(LOST, cancel);
    }
    report(front, reply.events, is_whole(&outcome));
    wind_up(&mut chat.brain, &outcome, front, brain_down);
    (reply.end, reply.text)
}
