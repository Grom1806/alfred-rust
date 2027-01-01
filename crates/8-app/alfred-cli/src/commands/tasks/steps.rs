//! Исполнитель шагов дела: сказать, дождаться, выключить или отдать строку движку хода.

use std::sync::{Arc, Mutex, PoisonError};

use alfred_domain::{ActionOutcome, Channel, Origin, PolicyDecision, SystemOp, TurnEvent};
use alfred_tasks::{Due, StepExecutor, StepResult, SystemWall, WallClock};
use alfred_turn::{CancelToken, PlanReply, TurnInput, TurnReply};

use super::bell::{Bells, bell_for};
use super::{
    DO, Deliver, HOOK_LINE, Hook, INSTALL, OPEN_INSTALLED, POWER, REMOVE, REPORT, ReportNews,
    ReportTo, StepFactory, TELL,
};
use crate::setup::engine::CliEngine;
use crate::waits::Found;

/// Последние секунды отсчитывают руки в систему.
const POWER_GRACE: i64 = 10;

/// Срок выключения прошёл без Альфреда (он был закрыт, компьютер спал): больше не выключаем.
const POWER_LATE: i64 = 30;

/// Назначенное на время дело не догоняет, если опоздало сильнее (компьютер спал), секунд.
const TOO_LATE: i64 = 15 * 60;

/// Отчёт о сообщениях нужен и позже срока: компьютер включили, когда хозяин за него сел. А к вечеру
/// утренний уже ни к чему, секунд.
const REPORT_LATE: i64 = 12 * 3600;

/// Сколько раз ждать, пока новая программа появится в списке, и по сколько.
const INDEX_TRIES: u32 = 6;

const INDEX_PAUSE: std::time::Duration = std::time::Duration::from_secs(4);

/// Что вышло из хода плана: одним словом для исполнителя дел.
fn step_result(reply: &PlanReply) -> StepResult {
    result_of(reply.pending_consent.is_some(), &reply.events)
}

fn result_of(asks: bool, events: &[TurnEvent]) -> StepResult {
    if asks {
        return StepResult::Failed(2);
    }
    let mut result = StepResult::Done(0);
    for e in events {
        match e {
            TurnEvent::Policy {
                decision: PolicyDecision::Deny(_),
                ..
            } => return StepResult::Failed(2),
            TurnEvent::NotUnderstood { .. } => return StepResult::Failed(3),
            TurnEvent::Outcome { outcome, .. } => match outcome {
                ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {}
                // Исход неизвестен: повторять вслепую нельзя, решает исполнитель дел.
                ActionOutcome::Unknown => result = StepResult::Unknown,
                ActionOutcome::Failed(_)
                | ActionOutcome::Ambiguous { .. }
                | ActionOutcome::Cancelled { .. } => return StepResult::Failed(1),
            },
            _ => {}
        }
    }
    result
}

/// Исполнитель шагов: `say` доставляет, остальное идёт через движок хода.
pub(super) struct Steps {
    pub(super) hook: Option<Hook>,
    pub(super) deliver: Deliver,
    pub(super) make: StepFactory,
    pub(super) engine: Mutex<Option<CliEngine>>,
    pub(super) found: Found,
    pub(super) system: System,
    pub(super) report: Report,
    pub(super) ring: Bells,
    pub(super) remind: Remind,
}

/// Кому отдать напоминание, которое стоит повторить, если его не расслышали.
pub(super) type Remind = Arc<std::sync::OnceLock<Deliver>>;

/// Руки в систему для назначенного выключения; без них оно не делается.
pub(super) type System = Arc<std::sync::OnceLock<Arc<dyn alfred_exec::SystemHands>>>;

/// Кому отдать просьбу об отчёте: голосовому циклу, у него есть мозг и он знает, занят ли хозяин.
pub(super) type Report = Arc<std::sync::OnceLock<ReportTo>>;

/// Срок и имена программ из строки шага об отчёте.
pub(super) fn report_of(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix(REPORT)?.split_once(' ')
}

impl Steps {
    /// Напоминание вслух.
    fn remind(&self, text: &str) {
        self.remind.get().unwrap_or(&self.deliver)(text);
    }

    /// Сказать текст в срок. Будильник и таймер ещё и звенят, пока их не погасят: сама их реплика
    /// звучит один раз.
    fn say(&self, text: &str) {
        match (bell_for(text), self.ring.get()) {
            (Some(what), Some(bell)) => {
                bell.ring(what, text);
                (self.deliver)(text);
            }
            _ => self.remind(text),
        }
    }

    /// Отчёт о сообщениях: просьба уходит циклу, он прочитает и расскажет, когда хозяин свободен.
    fn chat_report(&self, rest: &str, late: i64) -> StepResult {
        let (due, chats) = rest.split_once(' ').unwrap_or(("0", rest));
        // У дела без повтора срок записан и в строке: компьютер мог спать между сроком и шагом.
        let due: i64 = due.parse().unwrap_or(0);
        let late = if due > 0 {
            late.max(WallClock::now(&SystemWall) - due)
        } else {
            late
        };
        if late > REPORT_LATE {
            (self.deliver)(&format!(
                "Пропустил отчёт о сообщениях ({chats}): меня не было. Если нужен, скажите «сделай \
                 утренний отчёт по сообщениям в {chats}»."
            ));
            return StepResult::Failed(4);
        }
        let wish = alfred_intent::report_wish(chats);
        match self.report.get() {
            Some(to) => to(ReportNews::Due, &wish),
            // В текстовом режиме ход начинает только сам хозяин.
            None => (self.deliver)(&format!("Пора для отчёта. Напишите: «{wish}».")),
        }
        StepResult::Done(0)
    }

    /// Предупредить, дать минуту на «стоп» и выключить. Опоздавший срок не исполняется.
    fn power(&self, rest: &str, cancel: &CancelToken) -> StepResult {
        // Событие последнее: в имени программы бывают пробелы.
        let mut parts = rest.splitn(4, ' ');
        let op = match parts.next() {
            Some("shutdown") => SystemOp::Shutdown,
            Some("restart") => SystemOp::Restart,
            _ => return StepResult::Failed(3),
        };
        let number = |s: Option<&str>| s.and_then(|s| s.parse::<i64>().ok());
        let (Some(due), Some(warn)) = (number(parts.next()), number(parts.next())) else {
            return StepResult::Failed(3);
        };
        // Событие могло случиться, пока Альфреда не было или компьютер спал: просили вечером, а
        // хозяин уже за работой. Решает он, обычной просьбой с обычным «да».
        if let Some(event) = parts.next().filter(|e| !e.is_empty()) {
            let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
            let live = found.get(event).is_some_and(|c| !c.late);
            drop(found);
            if !live {
                let what = if op == SystemOp::Restart {
                    "перезагрузи"
                } else {
                    "выключи"
                };
                (self.deliver)(&format!(
                    "Дождался, но меня перезапускали или компьютер спал, поэтому сам не решаю. Если ещё нужно, скажите «{what} компьютер»."
                ));
                return StepResult::Failed(4);
            }
        }
        let now = || WallClock::now(&SystemWall);
        let started = now();
        let end = if due > 0 {
            due.max(started + warn)
        } else {
            started + warn
        };
        let restart = op == SystemOp::Restart;
        let late = || {
            let what = if restart {
                "Перезагрузку"
            } else {
                "Выключение"
            };
            (self.deliver)(&format!("{what} пропустил: срок прошёл без меня."));
            StepResult::Failed(4)
        };
        if due > 0 && started - due > POWER_LATE {
            return late();
        }
        let what = if restart {
            "перезагружу"
        } else {
            "выключу"
        };
        let when = match end - started {
            50.. => "Через минуту".to_owned(),
            left => format!("Через {} секунд", left.max(POWER_GRACE)),
        };
        (self.deliver)(&format!(
            "{when} {what} компьютер. Чтобы отменить, скажите «стоп»."
        ));
        while now() < end - POWER_GRACE {
            if cancel.is_cancelled() {
                return StepResult::Failed(1);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Компьютер уснул посреди отсчёта: хозяин вернулся и про срок уже не помнит.
        if now() - end > POWER_LATE {
            return late();
        }
        if cancel.is_cancelled() {
            return StepResult::Failed(1);
        }
        if let Some(system) = self.system.get()
            && system.run(op).is_ok()
        {
            // «Стоп» мог прийти между проверкой и началом отсчёта: тогда он его ещё не видел.
            if cancel.is_cancelled() {
                system.call_off();
                return StepResult::Failed(1);
            }
            return StepResult::Done(0);
        }
        (self.deliver)("Не получилось: система не приняла просьбу.");
        StepResult::Failed(1)
    }

    fn found(&self, event: &str) -> Vec<String> {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        found.get(event).map_or_default(|c| c.names.clone())
    }

    /// Сказать, чего дождались, с именем скачанного или установленного, если оно известно.
    fn tell(&self, rest: &str) -> StepResult {
        let (event, words) = rest.split_once('\t').unwrap_or(("", rest));
        let names = self.found(event);
        match &names[..] {
            [] => (self.deliver)(words),
            [one] => (self.deliver)(&format!("{}: {one}.", words.trim_end_matches('.'))),
            many => (self.deliver)(&format!("{words} Всего: {}.", many.len())),
        }
        StepResult::Done(0)
    }

    /// Просьба хозяина на потом. Спросить «да» некого, поэтому такое не делается, а говорится.
    fn ask(&self, rest: &str, cancel: &CancelToken) -> StepResult {
        let (due, words) = rest.split_once(' ').unwrap_or(("0", rest));
        let due: i64 = due.parse().unwrap_or(0);
        if due > 0 && WallClock::now(&SystemWall) - due > TOO_LATE {
            (self.deliver)(&format!("Опоздал со сроком и делать не стал: «{words}»."));
            return StepResult::Failed(4);
        }
        #[cfg(all(windows, feature = "brain"))]
        let _working = crate::lessons::working::Working::start();
        let mut slot = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        let engine = slot.get_or_insert_with(|| (self.make)());
        // Последняя проверка: как бы просьба ни попала в дела, стирать и отправлять в срок некому.
        if !engine.may_run_alone(words) {
            (self.deliver)(&format!(
                "Не стал делать «{words}» сам: такое только при вас. Если нужно, скажите ещё раз."
            ));
            return StepResult::Failed(4);
        }
        let input = TurnInput {
            text: words,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        };
        let reply: TurnReply = engine.handle(input, cancel);
        engine.drop_consent();
        if reply.pending_consent.is_some() {
            (self.deliver)(&format!(
                "Дождался, но «{words}» без вашего «да» не делаю. Скажите это ещё раз сами."
            ));
        } else if reply.needs_brain || reply.tail.is_some() {
            (self.deliver)(&format!(
                "Дождался, но не смог сделать до конца: «{words}»."
            ));
            return StepResult::Failed(3);
        } else if !reply.text.is_empty() {
            let read = reply.aloud().map_or_default(|t| format!(" {t}"));
            (self.deliver)(&format!("{}{read}", reply.text));
        }
        result_of(reply.pending_consent.is_some(), &reply.events)
    }

    /// Открыть установленное. Название чужое, поэтому оно идёт только целью строки `open`: ничем
    /// другим, кроме имени программы, оно стать не может.
    fn open_installed(&self, event: &str, cancel: &CancelToken) -> StepResult {
        let names = self.found(event);
        let [name] = &names[..] else {
            (self.deliver)("Установка закончилась, но какую программу открыть, не понял.");
            return StepResult::Failed(3);
        };
        let mut slot = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        // Список программ прежнего движка собран до установки.
        *slot = None;
        let engine = slot.insert((self.make)());
        let line = format!("open {name}");
        for i in 0..INDEX_TRIES {
            // Короткими шагами: выход и «стоп» паузу не ждут.
            let until = std::time::Instant::now() + INDEX_PAUSE;
            while i > 0 && !cancel.is_cancelled() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if cancel.is_cancelled() {
                return StepResult::Failed(1);
            }
            let reply = engine.run_plan([&line], false, cancel);
            let result = step_result(&reply);
            if reply
                .events
                .iter()
                .any(|e| matches!(e, TurnEvent::Outcome { .. }))
                && matches!(result, StepResult::Done(_))
            {
                (self.deliver)(&reply.text);
                return result;
            }
        }
        (self.deliver)(&format!("Установилось: {name}. Открыть не получилось."));
        StepResult::Failed(1)
    }
}

/// Слова с точкой на конце, если знака нет.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

/// Срок с днём: «вчера в 9:00».
fn when(at: i64) -> String {
    let minute = crate::hands::tasks::local_minute(at);
    let day = crate::hands::tasks::day_name(at, WallClock::now(&SystemWall));
    format!("{day}в {}:{:02}", minute / 60, minute % 60)
}

impl StepExecutor for Steps {
    /// Опоздавшее дело задним числом не делается, а называется пропущенным. Напоминание говорится
    /// всё равно, но с честным сроком.
    fn execute_due(&self, line: &str, due: Due, cancel: &CancelToken) -> StepResult {
        if let Some(rest) = line.strip_prefix(REPORT) {
            return self.chat_report(rest, due.late);
        }
        let late = due.late > TOO_LATE;
        if late && let Some(text) = line.strip_prefix("say ") {
            self.remind(&format!(
                "{} Срок был {}, но меня тогда не было.",
                sentence(text),
                when(due.at)
            ));
            return StepResult::Done(0);
        }
        if late && let Some((_, words)) = line.strip_prefix(DO).and_then(|r| r.split_once(' ')) {
            let more = match due.missed {
                0 => String::new(),
                n => format!(" До этого пропустил ещё {n}."),
            };
            (self.deliver)(&format!(
                "Пропустил «{words}» {}: меня не было или компьютер спал.{more} Если ещё нужно, \
                 скажите.",
                when(due.at)
            ));
            return StepResult::Failed(4);
        }
        self.execute(line, cancel)
    }

    fn execute(&self, line: &str, cancel: &CancelToken) -> StepResult {
        if line == HOOK_LINE {
            // Без подключённого банка голоса шаг ничего не делает и не считается сбоем.
            return self.hook.as_ref().map_or(StepResult::Done(0), |h| h());
        }
        if let Some(text) = line.strip_prefix("say ") {
            self.say(text);
            return StepResult::Done(0);
        }
        if let Some(rest) = line.strip_prefix(TELL) {
            return self.tell(rest);
        }
        if let Some(rest) = line.strip_prefix(DO) {
            return self.ask(rest, cancel);
        }
        if let Some(rest) = line.strip_prefix(REPORT) {
            return self.chat_report(rest, 0);
        }
        if let Some(rest) = line.strip_prefix(POWER) {
            return self.power(rest, cancel);
        }
        if let Some(rest) = line.strip_prefix(INSTALL) {
            return crate::hands::packages::finish(rest, cancel, &*self.deliver);
        }
        if let Some(rest) = line.strip_prefix(REMOVE) {
            return crate::hands::packages::finish_removal(rest, cancel, &*self.deliver);
        }
        if let Some(event) = line.strip_prefix(OPEN_INSTALLED) {
            return self.open_installed(event, cancel);
        }
        // Урок без хозяина не должен работать на экране одновременно с делом.
        #[cfg(all(windows, feature = "brain"))]
        let _working = crate::lessons::working::Working::start();
        let mut slot = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        let engine = slot.get_or_insert_with(|| (self.make)());
        let reply = engine.run_plan([line], false, cancel);
        // Слова хода («Открыл Блокнот.») сообщаем хозяину: дело шло без него.
        if !reply.text.is_empty() {
            (self.deliver)(&reply.text);
        }
        step_result(&reply)
    }
}
