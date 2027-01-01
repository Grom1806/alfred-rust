//! Уведомления фоновых дел (напоминания): звучат между ходами. Пропал голос (сеть, лимит):
//! несказанное ждёт и говорится, когда он вернётся, а не пропадает молча.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_ear::Recognizer;
use alfred_turn::{CancelToken, Clock, IntentLog};
use alfred_voice::Tts;

use super::VoiceLoop;
use crate::ring::{got_it, is_echo};

/// Пауза перед новой попыткой: первая и самая длинная (каждая неудача её удваивает).
const RETRY: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_mins(8);

/// Как часто смотреть, освободился ли хозяин.
const LOOK_AGAIN: Duration = Duration::from_secs(20);

/// Столько просьба ждёт свободного хозяина. Дальше вместо неё звучит, что она не дождалась.
const WISH_WAITS: Duration = Duration::from_hours(12);

/// Напоминание, которое он не расслышал, повторяется не больше стольких раз.
const REPEATS: u8 = 2;
/// Столько тишины ждёт повтор: хозяин договорил, а не перевёл дух.
const QUIET: Duration = Duration::from_secs(2);
/// Столько после напоминания ждём, пока он договорит. Дольше бывает, только если пропал микрофон.
const HIS_WORDS: Duration = Duration::from_secs(15);

/// Что сказать хозяину между ходами.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Напоминание, итог фонового дела: говорится обязательно.
    Once(String),
    /// «Напомни …»: если хозяин говорил поверх или реплика оборвалась, она повторяется.
    Remind(String),
    /// Просьба хозяина, срок которой пришёл, а исполняет её мозг («утренний отчёт»). Идёт обычным
    /// ходом, когда хозяин свободен; новая сменяет ту, что ещё ждёт.
    Wish(String),
    /// Эту просьбу сняли с расписания: если она ещё ждёт, то уже не исполняется.
    NoWish(String),
    /// Слышит ли Альфред: нужна только последняя весть, прежняя уже неверна.
    Hearing(String),
}

/// Уведомление в очереди.
#[derive(Debug)]
struct Waiting {
    notice: Notice,
    /// Когда пришло.
    since: Instant,
    /// Прошлая попытка сорвалась: слова прозвучат позже своего срока, а на лице уже были.
    late: bool,
    /// Какой это повтор.
    again: u8,
}

/// Очередь уведомлений.
#[derive(Debug)]
pub(super) struct Notices {
    rx: Receiver<Notice>,
    unsaid: VecDeque<Waiting>,
    /// Отдано голосу одной репликой, но ещё не ясно, прозвучало ли.
    saying: Vec<Waiting>,
    /// Токен этой реплики: отменён, значит её оборвали.
    token: CancelToken,
    /// Когда она смолкла, пока хозяин ещё говорит.
    ended: Option<Instant>,
    /// Напоминания, которые надо повторить, и не раньше какого мига.
    again: VecDeque<Waiting>,
    again_at: Option<Instant>,
    retry_at: Option<Instant>,
    pause: Duration,
    wish: Option<Wish>,
    /// Пришло новое, что ещё не говорилось.
    fresh: bool,
}

/// Просьба, которая ждёт свободного хозяина.
#[derive(Debug)]
struct Wish {
    text: String,
    since: Instant,
    /// Раньше не спрашивать, свободен ли он.
    look_at: Instant,
}

/// Занят ли хозяин.
pub(super) type Busy = Box<dyn Fn() -> bool + Send>;

impl Notices {
    pub(super) fn new(rx: Receiver<Notice>) -> Self {
        Self {
            rx,
            unsaid: VecDeque::new(),
            saying: Vec::new(),
            token: CancelToken::new(),
            ended: None,
            again: VecDeque::new(),
            again_at: None,
            retry_at: None,
            pause: RETRY,
            wish: None,
            fresh: false,
        }
    }

    /// Разложить пришедшее по местам.
    fn take_in(&mut self, now: Instant) {
        for notice in self.rx.try_iter() {
            let notice = match notice {
                Notice::Wish(text) => {
                    self.wish = Some(Wish {
                        text,
                        since: now,
                        look_at: now,
                    });
                    continue;
                }
                Notice::NoWish(text) => {
                    self.wish.take_if(|w| w.text == text);
                    continue;
                }
                other => other,
            };
            if matches!(notice, Notice::Hearing(_)) {
                self.unsaid
                    .retain(|w| !matches!(w.notice, Notice::Hearing(_)));
            }
            self.fresh = true;
            self.unsaid.push_back(Waiting {
                notice,
                since: now,
                late: false,
                again: 0,
            });
        }
    }

    /// Хозяин отказался от просьбы, которая ждёт, если в ней есть все `names`. Ложь: ничего не
    /// ждало.
    fn drop_wish(&mut self, now: Instant, names: &[Box<str>]) -> bool {
        self.take_in(now);
        let is_it = |w: &mut Wish| names.iter().all(|n| w.text.contains(&**n));
        self.wish.take_if(is_it).is_some()
    }

    /// Что говорить сейчас одной репликой: свежее по одному, а накопленное без голоса вместе.
    /// Новое паузы между попытками не ждёт.
    fn next(&mut self, now: Instant) -> Vec<Waiting> {
        self.take_in(now);
        if self.again_at.is_none_or(|at| now >= at)
            && let Some(again) = self.again.pop_front()
        {
            return vec![again];
        }
        let fresh = std::mem::take(&mut self.fresh);
        if !fresh && self.retry_at.is_some_and(|at| now < at) {
            return Vec::new();
        }
        let many = self.unsaid.iter().any(|w| w.late);
        let count = if many { self.unsaid.len() } else { 1 };
        self.unsaid.drain(..count.min(self.unsaid.len())).collect()
    }

    /// Просьба, срок которой пришёл, если хозяин свободен.
    fn take_wish(&mut self, now: Instant, busy: impl FnOnce() -> bool) -> Option<String> {
        let wish = self.wish.as_mut().filter(|w| now >= w.look_at)?;
        if now.duration_since(wish.since) >= WISH_WAITS {
            let text = self.wish.take()?.text;
            self.unsaid.push_back(Waiting {
                notice: Notice::Once(format!(
                    "Не дождался, пока вы освободитесь. Если ещё нужно, скажите «{text}»."
                )),
                since: now,
                late: false,
                again: 0,
            });
            return None;
        }
        if busy() {
            wish.look_at = now + LOOK_AGAIN;
            return None;
        }
        self.wish.take().map(|w| w.text)
    }

    fn lost(&mut self, batch: Vec<Waiting>, now: Instant) {
        for w in batch.into_iter().rev() {
            self.unsaid.push_front(Waiting { late: true, ..w });
        }
        self.retry_at = Some(now + self.pause);
        self.pause = (self.pause * 2).min(RETRY_MAX);
    }

    /// Реплика смолкла, а хозяин ещё говорит: ждать ли, чем кончит. `false`: ждать нечего.
    fn waits_for_him(&mut self, speaks: bool, now: Instant) -> bool {
        let reminds = self.saying.iter().any(Waiting::reminds);
        let ended = *self.ended.get_or_insert(now);
        reminds && speaks && now - ended < HIS_WORDS
    }

    /// Напоминание отзвучало, а поверх него сказано `over`: повторить, если его не расслышали.
    fn check(&mut self, batch: Vec<Waiting>, over: &[Box<str>], now: Instant) {
        self.ended = None;
        let cut = self.token.is_cancelled();
        for w in batch {
            let Notice::Remind(text) = &w.notice else {
                continue;
            };
            if w.again < REPEATS && is_missed(text, over, cut) {
                self.again.push_back(Waiting {
                    again: w.again + 1,
                    late: false,
                    ..w
                });
                self.put_off(now);
            }
        }
    }

    /// Хозяин снова говорит: повтор ждёт новой тишины.
    fn put_off(&mut self, now: Instant) {
        self.again_at = Some(now + QUIET);
    }

    /// Голос есть: ждать следующей попытки незачем.
    const fn sounded(&mut self) {
        self.retry_at = None;
        self.pause = RETRY;
    }
}

impl Waiting {
    const fn reminds(&self) -> bool {
        matches!(self.notice, Notice::Remind(_))
    }
}

/// Прозвучало ли напоминание впустую: его оборвали или говорили поверх. «Стоп» и «понял» значат, что
/// его услышали, а свой голос из колонок не считается.
fn is_missed(text: &str, over: &[Box<str>], cut: bool) -> bool {
    let mut his = over.iter().filter(|said| !is_echo(said, text)).peekable();
    let spoke = his.peek().is_some();
    (cut || spoke) && !his.any(|said| got_it(said))
}

/// Реплика: у опоздавших названо, когда они были.
fn wording(batch: &[Waiting], now: Instant) -> Vec<String> {
    let text = |w: &Waiting| match &w.notice {
        Notice::Remind(t) if w.again > 0 && !w.late => format!("Повторю: {}", t.trim()),
        Notice::Once(t)
        | Notice::Remind(t)
        | Notice::Hearing(t)
        | Notice::Wish(t)
        | Notice::NoWish(t) => t.trim().to_owned(),
    };
    if !batch.iter().any(|w| w.late) {
        return batch.iter().map(text).collect();
    }
    let intro = if batch.len() == 1 {
        "Раньше не мог сказать, голос пропадал."
    } else {
        "Голос пропадал, вот что я не смог сказать."
    };
    let each = batch
        .iter()
        .map(|w| format!("{}: {}", ago(now.duration_since(w.since)), text(w)));
    std::iter::once(intro.to_owned()).chain(each).collect()
}

/// «Только что», «40 минут назад», «2 часа назад».
fn ago(past: Duration) -> String {
    let minutes = past.as_secs() / 60;
    let (n, [one, few, many]) = match minutes {
        0 => return "Только что".to_owned(),
        1..120 => (minutes, ["минуту", "минуты", "минут"]),
        _ => (minutes / 60, ["час", "часа", "часов"]),
    };
    let word = match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    };
    format!("{n} {word} назад")
}

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Прозвучало ли отданное голосу. Ложь: ещё звучит, следующему рано. Спрашивать надо до
    /// нового хода: дальше голос знает только о нём.
    pub(super) fn settle_notice(&mut self) -> bool {
        let Some(n) = self.notices.as_mut() else {
            return true;
        };
        // Любая звучащая реплика, и обычный ответ тоже, значит, что голос вернулся.
        let sounding = self.front.is_sounding();
        let now = (self.clock)();
        let speaks = self.front.is_hearing_speech();
        if speaks {
            n.put_off(now);
        }
        if n.saying.is_empty() {
            if sounding {
                n.sounded();
            }
        } else if self.front.speech_lost() {
            let batch = std::mem::take(&mut n.saying);
            n.lost(batch, now);
        } else if !sounding {
            if n.waits_for_him(speaks, now) {
                return false;
            }
            let over = self.front.ears().over.take().unwrap_or_default();
            let batch = std::mem::take(&mut n.saying);
            n.sounded();
            n.check(batch, &over, now);
        }
        !sounding
    }

    /// Произнести накопившиеся уведомления. Зовётся, когда хозяин молчит и ход закончен, чтобы не
    /// говорить поверх него; перебить такую реплику можно как любую.
    pub(super) fn speak_notices(&mut self) {
        while self.settle_notice() {
            let now = (self.clock)();
            let batch = self.notices.as_mut().map_or_else(Vec::new, |n| n.next(now));
            if batch.is_empty() {
                return;
            }
            self.front.begin_turn();
            if batch.iter().all(|w| w.late) {
                self.front.speaker.mark_shown();
            }
            let cancel = self.front.cancel.clone();
            for line in wording(&batch, now) {
                self.front.say(&line, &cancel);
            }
            self.front.finish_speech(&cancel);
            self.front.end_turn();
            // Говорил ли он поверх, слух знает и о фразах не к Альфреду.
            let reminds = batch.iter().any(Waiting::reminds);
            self.front.ears().over = reminds.then(Vec::new);
            if let Some(n) = self.notices.as_mut() {
                n.saying = batch;
                n.token = cancel;
                n.ended = None;
            }
        }
    }

    /// Снять просьбу, которая ждёт свободного хозяина. Ложь: ничего не ждало.
    pub(super) fn drop_wish(&mut self, names: &[Box<str>]) -> bool {
        let now = (self.clock)();
        self.notices
            .as_mut()
            .is_some_and(|n| n.drop_wish(now, names))
    }

    /// Хозяин отказался от отчёта. Тот, что ждёт, не звучит; `true`: этого и хватило, а расписание
    /// остаётся. Иначе фраза идёт обычным ходом, он снимет отчёт с расписания.
    pub(super) fn refuse_report(&mut self, run: &str, heard: &str) -> bool {
        let Some(off) = self.engine.report_off(run) else {
            return false;
        };
        let waited = self.drop_wish(&off.chats);
        let answer = if waited && !off.for_good {
            "Хорошо, этого отчёта не будет. Если он не нужен совсем, скажите «убери отчёт из \
             расписания»."
        } else if !waited && off.today {
            "Сейчас отчёт не ждёт, а пропустить один день я не умею. Снять его совсем: «убери отчёт \
             из расписания»."
        } else {
            return false;
        };
        self.say_bank(answer, heard);
        true
    }

    /// Исполнить просьбу, срок которой пришёл. Не поверх игры, звонка, разговора и вопроса, на
    /// который хозяин ещё не ответил «да».
    pub(super) fn grant_wish(&mut self) {
        if self.front.is_sounding() || self.front.in_talk() || self.engine.awaiting_consent() {
            return;
        }
        let now = (self.clock)();
        let busy = || self.busy.as_ref().is_some_and(|busy| busy());
        let wish = self.notices.as_mut().and_then(|n| n.take_wish(now, busy));
        if let Some(wish) = wish {
            self.whole_turn((&wish, &wish, &wish));
        }
    }
}
