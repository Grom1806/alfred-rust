//! «Нет, не так, а вот так»: поправка к тому, что только что сделано.
//!
//! Движок помнит последнюю просьбу хозяина и её итог: только в памяти, несколько минут. Поправка
//! ставится на своё место в прошлой просьбе («громкость на пятьдесят» и «нет, на тридцать»);
//! сделанное откатывается, если откат есть, и просьба исполняется как надо. Если место поправки
//! неясно, прошлая просьба, её итог и поправка уходят мозгу. На «не так» без уточнения один вопрос.
//!
//! Защита та же, что у просьбы с нуля: новых вопросов «да» поправка не добавляет. Удаление,
//! отправку и оплату код делает, только если они названы в самой поправке («не так, удали …»);
//! подставлять новую цель в прошлое удаление он не берётся, это решает мозг ([`must_be_named`]).

use std::fmt::Write as _;
use std::mem::discriminant;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, PAGE_MARK, PolicyDecision, Proof, Reversibility,
    SettingCmd, TurnEvent, WaitOp, WebAppOp,
};
use alfred_exec::{CancelToken, Clock, IntentLog};
use alfred_intent::{Correction, Parsed, amended, correction, mentions, only_number, takes_back};

use crate::corrected::asked_otherwise;
use crate::reply::PART_BACK;
use crate::{PlanReply, Resume, Rounds, TurnEngine, TurnInput, TurnReply, is_consent_answer};

/// Сколько помним сделанное: дальше «не так» относится уже не к нему.
const TTL: Duration = Duration::from_mins(5);
/// Сколько ждём ответа на [`ASK`].
const ASK_TTL: Duration = Duration::from_mins(1);
/// Длиннее просьба и итог не хранятся, знаков. Обрезанная просьба исправлялась бы без своего
/// конца, поэтому предел только от разросшегося текста.
const MAX_CHARS: usize = 4000;

/// Единственный вопрос на «не так» без уточнения.
const ASK: &str = "Что исправить?";
/// Ответ, если на этот вопрос хозяин ничего исправлять не стал.
const LEFT: &str = "Хорошо, оставляю.";
/// Прежнее уже возвращено, а новое ещё нет.
const UNDONE: &str = "Прежнее вернул.";
/// Весь ответ, если просили только вернуть.
const TAKEN_BACK: &str = "Вернул как было.";
/// Прежнее не откатилось: новое всё равно делаем поверх, но говорим об этом.
const NOT_UNDONE: &str = "Прежнее вернуть не вышло.";
/// Отправленное, оплаченное и стёртое поправкой не вернуть: говорим честно.
const ALREADY_DONE: &str = "То, что уже сделано, вернуть нельзя.";

/// Последняя просьба и её итог.
#[derive(Debug)]
pub(crate) struct Last {
    /// Слова хозяина.
    pub(crate) request: String,
    /// Несколько просьб вместе (просьба и поправки к ней): место новой поправки ищет мозг.
    pub(crate) mixed: bool,
    /// Что вышло: ответ Альфреда или шаги мозга. Бывают подписи с экрана, поэтому мозгу это идёт
    /// как часть экрана.
    did: String,
    /// Среди сделанного есть необратимое.
    beyond: bool,
    /// Отметка в записях отката до начала дела.
    mark: u64,
    /// Дело мозга или выученного способа: поправка меняет и выученное.
    pub(crate) deed: Option<crate::corrected::Deed>,
    at: Instant,
}

/// Память о последнем деле и поправка, ждущая мозга.
#[derive(Debug, Default)]
pub(crate) struct Amend {
    pub(crate) last: Option<Last>,
    /// Когда спросили «Что исправить?»: ближайшая фраза и есть поправка.
    asked: Option<Instant>,
    /// Прошлая просьба с поправкой для мозга.
    pending: Option<Resume>,
    /// Просьба, которую код закончил словами, а мозг о ней не слышал.
    pub(crate) word: Option<crate::last_word::LastWord>,
    /// Просьба, которую закончил мозг: он мог о чём-то спросить.
    pub(crate) brain: Option<crate::last_word::BrainWord>,
    /// Слова поправки и запись о деле, пока мозг его исправляет.
    pub(crate) fixing: Option<(String, alfred_methods::Experience)>,
    /// Отметка отката на начало речи: часть просьбы исполняется, пока хозяин ещё говорит.
    pub(crate) heard_mark: Option<u64>,
}

/// Поправка с точки зрения движка.
struct Fix {
    text: String,
    wrong: Option<String>,
    sure: bool,
    vague: bool,
}

/// Одно ли и то же дело исправляет целая новая просьба: та же настройка, то же напоминание, тот же
/// файл. Сомнение в пользу «оставить»: молча снятое напоминание хуже лишнего.
fn same_matter(before: &ActionKind, now: &ActionKind) -> bool {
    use ActionKind as K;
    let text = |k: &ActionKind| match k {
        K::Remind { text, .. } | K::RemindAt { text, .. } => {
            Some(text.as_str().to_lowercase().replace('ё', "е"))
        }
        _ => None,
    };
    let file = |k: &ActionKind| match k {
        K::CopyFile { query, .. } | K::MoveFile { query, .. } | K::RenameFile { query, .. } => {
            Some(query.as_str().to_lowercase().replace('ё', "е"))
        }
        _ => None,
    };
    match (before, now) {
        (K::SetSetting(a), K::SetSetting(b)) => same_setting(a, b),
        _ => {
            (text(now).is_some() && text(before) == text(now))
                || (file(now).is_some() && file(before) == file(now))
        }
    }
}

/// Одна ли это настройка; «громче» и «громкость 30» одна.
fn same_setting(a: &SettingCmd, b: &SettingCmd) -> bool {
    use SettingCmd as S;
    discriminant(a) == discriminant(b)
        || (a.is_volume() && b.is_volume())
        || matches!(
            (a, b),
            (S::CursorSize(_), S::CursorStep(_))
                | (S::CursorStep(_), S::CursorSize(_))
                | (S::TextScale(_), S::TextStep(_))
                | (S::TextStep(_), S::TextScale(_))
                | (S::MouseSpeed(_), S::MouseStep(_))
                | (S::MouseStep(_), S::MouseSpeed(_))
                | (S::Brightness(_), S::BrightnessStep(_))
                | (S::BrightnessStep(_), S::Brightness(_))
        )
}

/// Просьба сама что-то возвращает или снимает: откат перед ней снял бы лишнее.
fn is_undoing(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::UndoLast | ActionKind::RestoreFile { .. } => true,
        ActionKind::Timers { op } => op.cancels(),
        ActionKind::Wait { op } => matches!(**op, WaitOp::Cancel(_)),
        _ => false,
    }
}

/// Действие, которое должно быть названо в самой поправке: удаление, отправка, оплата, запись на
/// сайт.
fn must_be_named(kind: &ActionKind) -> bool {
    kind.reversibility() != Reversibility::Reversible
        || matches!(kind, ActionKind::DeleteFile { .. })
        || matches!(kind, ActionKind::WebApp { op } if matches!(**op, WebAppOp::Form { save: true, .. }))
}

/// Сделанного уже не вернуть. Настройка откатывается всегда, даже та, о которой спрашивают «да».
fn beyond_undo(kind: &ActionKind) -> bool {
    kind.reversibility() != Reversibility::Reversible && !matches!(kind, ActionKind::SetSetting(_))
}

/// Исполнено ли в этих событиях необратимое.
fn went_beyond(events: &[TurnEvent]) -> bool {
    events.iter().any(|e| match e {
        TurnEvent::Intent { action, kind, .. } if beyond_undo(kind) => events.iter().any(|o| {
            matches!(o, TurnEvent::Outcome { action: a, outcome } if a == action && outcome.is_success())
        }),
        _ => false,
    })
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_CHARS).collect()
}

/// Итог хода словами. Вспомненное и прочитанное с экрана в памяти о деле не остаётся.
pub(crate) fn outcome_of(reply: &TurnReply) -> String {
    let private = reply.events.iter().any(|e| {
        matches!(
            e,
            TurnEvent::Intent {
                kind: ActionKind::Recall { .. }
                    | ActionKind::ReadValue { .. }
                    | ActionKind::ReadPage,
                ..
            }
        )
    });
    if private {
        String::new()
    } else {
        cut(&reply.text)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    pub(crate) fn amendable(&self) -> Option<&Last> {
        let now = self.now();
        self.amend
            .last
            .as_ref()
            .filter(|l| now.saturating_duration_since(l.at) <= TTL)
    }

    /// Ждём ли ответа на «Что исправить?».
    fn asks_fix(&self) -> bool {
        let now = self.now();
        self.amend
            .asked
            .is_some_and(|at| now.saturating_duration_since(at) <= ASK_TTL)
    }

    /// Похожа ли фраза на поправку к только что сделанному. Пока это так, по неоконченной фразе
    /// ничего не начинают: сначала надо отменить прежнее.
    pub fn amends(&mut self, text: &str) -> bool {
        let Some(last) = self.amendable() else {
            return false;
        };
        let before = last.request.clone();
        self.asks_fix() || correction(text).is_some_and(|c| self.concerns(&c, &before))
    }

    /// Относится ли поправка к этой просьбе. Без слов «нет», «не то» только если названное
    /// неверным в ней было: «открой блокнот, а не хром» само по себе новая просьба.
    fn concerns(&mut self, c: &Correction, request: &str) -> bool {
        match c {
            Correction::Bare => true,
            Correction::Said {
                fix, wrong, marked, ..
            } => *marked || self.refutes(wrong.as_deref(), fix, request),
        }
    }

    /// Названо ли неверным то, что было в прошлой просьбе. Одно совпавшее число ничего не значит:
    /// «яркость 30, а не 40» не про громкость 40.
    fn refutes(&mut self, wrong: Option<&str>, fix: &str, request: &str) -> bool {
        let Some(wrong) = wrong.filter(|w| mentions(request, w)) else {
            return false;
        };
        if !only_number(wrong) {
            return true;
        }
        let Some(now) = self.parser.parse(fix).map(|p| p.kind) else {
            return true;
        };
        self.parser
            .parse(request)
            .is_some_and(|p| match (&p.kind, &now) {
                (ActionKind::SetSetting(a), ActionKind::SetSetting(b)) => same_setting(a, b),
                (a, b) => discriminant(a) == discriminant(b),
            })
    }

    /// Запомнить просьбу и её итог. `mark` - отметка отката до начала.
    pub(crate) fn remember_turn(&mut self, request: &str, mark: u64, reply: &TurnReply) {
        if !request.chars().any(char::is_alphanumeric) {
            return;
        }
        self.amend.last = Some(Last {
            request: cut(request),
            mixed: false,
            did: outcome_of(reply),
            beyond: went_beyond(&reply.events),
            mark,
            deed: None,
            at: self.now(),
        });
        self.deed_drawn(&reply.events);
        self.note_last_word(request, reply);
    }

    /// Дополнить итог последнего дела: исполнено после «да».
    pub(crate) fn remember_answer(&mut self, kind: &ActionKind, reply: &TurnReply) {
        let now = self.now();
        let done = reply
            .events
            .iter()
            .any(|e| matches!(e, TurnEvent::Outcome { outcome, .. } if outcome.is_success()));
        if let Some(l) = self.amend.last.as_mut() {
            l.did = outcome_of(reply);
            l.beyond |= done && beyond_undo(kind);
            l.at = now;
        }
    }

    /// Шаги мозга по последнему делу. Из личного окна ничего не помним.
    pub(crate) fn remember_steps(&mut self, rounds: &Rounds, plan: &PlanReply) {
        let mut steps = String::new();
        if self.plain_front().is_some() {
            if self.smart.paged() {
                let _ = writeln!(steps, "{PAGE_MARK}");
            }
            steps.push_str(&rounds.steps_block());
        }
        let now = self.now();
        if let Some(l) = self.amend.last.as_mut() {
            l.did = steps;
            l.beyond |= went_beyond(&plan.events);
            l.at = now;
        }
    }

    /// Новая фраза: прошлая поправка больше не действует.
    pub(crate) fn amend_reset(&mut self) {
        self.amend.pending = None;
        self.amend.fixing = None;
        self.leaf_unfix();
    }

    /// Прошлая просьба с поправкой, если этот ход её отдал мозгу.
    pub(crate) fn take_amended(&mut self) -> Option<Resume> {
        self.amend.pending.take()
    }

    /// Ждёт ли поправка мозга: выученный навык её не берёт.
    #[must_use]
    pub const fn amend_waits(&self) -> bool {
        self.amend.pending.is_some()
    }

    /// Ход-поправка. `None`: это обычная просьба.
    pub(crate) fn amend(
        &mut self,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        let asked = self.asks_fix();
        self.amend.asked = None;
        let last = self.amendable()?;
        let (beyond, before) = (last.beyond, last.request.clone());
        if !Self::is_owner(input.origin) {
            return None;
        }
        let said = correction(input.text).filter(|c| self.concerns(c, &before));
        let fix = match said {
            Some(Correction::Bare) => {
                // Второй раз не спрашиваем: «не так» в ответ на вопрос решает мозг. Не сделано ещё ничего:
                // исправлять нечего, хозяин говорит о самом ответе.
                if asked || self.has_last_word() {
                    self.owner_corrected(input.text);
                    return self.amend_by_brain(input, true);
                }
                self.amend.asked = Some(self.now());
                let ask = if beyond {
                    format!("{ALREADY_DONE} {ASK}")
                } else {
                    ASK.to_owned()
                };
                return Some(self.plain_reply(input, &ask));
            }
            Some(Correction::Said {
                fix,
                wrong,
                sure,
                vague,
                ..
            }) => Fix {
                sure: sure || self.refutes(wrong.as_deref(), &fix, &before),
                text: fix,
                wrong,
                vague,
            },
            None if asked && is_consent_answer(input.text) => {
                return Some(self.plain_reply(input, LEFT));
            }
            None if asked => Fix {
                text: input.text.to_owned(),
                wrong: None,
                sure: false,
                vague: false,
            },
            None => return None,
        };
        // «Нет, …» и «лучше …» бывают и новой просьбой: выученное они не трогают.
        if (fix.sure || asked) && !self.asked_other(&fix) {
            self.owner_corrected(input.text);
        }
        if takes_back(&fix.text) && !self.early.has_executed() {
            return self.only_take_back(input, beyond, cancel);
        }
        let Some((request, take_back)) = self.amended_request(&fix) else {
            return self.amend_by_brain(input, fix.sure || asked);
        };
        let undone = if take_back {
            self.take_back(input, cancel)
        } else {
            (Vec::new(), true)
        };
        let mark = self.exec.undo_mark();
        self.checkpoint_new_request(&request);
        self.set_check_task(&request, input.origin);
        let mut reply = self.handle_turn(
            TurnInput {
                text: &request,
                origin: input.origin,
            },
            cancel,
        );
        self.remember_turn(&request, mark, &reply);
        let (events, ok) = undone;
        let waits = reply.pending_consent.is_some()
            || reply
                .events
                .iter()
                .any(|e| matches!(e, TurnEvent::Outcome { outcome, .. } if !outcome.is_success()));
        let returned = !events.is_empty();
        // Откат идёт сразу после начала хода: так журнал читается по порядку.
        let at = reply.events.len().min(1);
        reply.events.splice(at..at, events);
        if beyond && take_back {
            reply.text = format!("{ALREADY_DONE} {}", reply.text);
        } else if !ok {
            reply.text = format!("{NOT_UNDONE} {}", reply.text);
        } else if waits && returned {
            reply.text = format!("{UNDONE} {}", reply.text);
        }
        Some(reply)
    }

    /// Поправлена просьба, а не то, как она сделана.
    fn asked_other(&self, fix: &Fix) -> bool {
        let deed = self.amend.last.as_ref().and_then(|l| l.deed.as_ref());
        deed.is_some_and(|d| asked_otherwise(&d.ask, &fix.text, fix.wrong.as_deref()))
    }

    /// «Не так, верни как было»: только откат этой просьбы. Свои записи кончились или их не было
    /// (правка внутри программы): решает мозг, он видит окно.
    fn only_take_back(
        &mut self,
        input: TurnInput<'_>,
        beyond: bool,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        if beyond {
            return Some(self.plain_reply(input, ALREADY_DONE));
        }
        let (events, ok) = self.take_back(input, cancel);
        if events.is_empty() {
            return self.amend_by_brain(input, true);
        }
        self.amend.last = None;
        let part = events.iter().any(|e| {
            matches!(e, TurnEvent::Outcome { outcome: ActionOutcome::Done { evidence }, .. }
                if evidence.proof == Proof::PartBack)
        });
        let said = match (ok, part) {
            (false, _) => NOT_UNDONE,
            (true, true) => PART_BACK,
            (true, false) => TAKEN_BACK,
        };
        let mut reply = self.plain_reply(input, said);
        reply.events.splice(1..1, events);
        Some(reply)
    }

    /// Просьба с поправкой на месте и надо ли откатить прежнее. `None`: понять может только мозг.
    fn amended_request(&mut self, fix: &Fix) -> Option<(String, bool)> {
        // Исполненное по ходу речи уже изменило прежнее: откат снял бы не то.
        if self.early.has_executed() {
            return None;
        }
        if fix.vague {
            // «Нет, ещё тише» продолжает сделанное, отменять его не нужно.
            let clear = |p: Parsed<'_>| p.confidence >= 1.0 && p.tail.is_none();
            let goes_on = !fix.sure && self.parser.parse(&fix.text).is_some_and(clear);
            return goes_on.then(|| (fix.text.clone(), false));
        }
        let last = self.amendable()?;
        let (before, mixed) = (last.request.clone(), last.mixed);
        let previous = self.parser.parse(&before).map(|p| p.kind);
        let merged = if mixed {
            None
        } else {
            amended(&before, &fix.text, fix.wrong.as_deref())
        };
        if let Some(text) = merged
            && let Some(p) = self.parser.parse(&text)
            && p.confidence >= 1.0
            && p.tail.is_none()
            && !must_be_named(&p.kind)
            && (previous
                .as_ref()
                .is_some_and(|k| discriminant(k) == discriminant(&p.kind))
                || changes_verb(&before, &text))
        {
            // «Громкость на 40», «лучше яркость 30»: другая настройка, прежняя остаётся.
            let other_setting = matches!(
                (&previous, &p.kind),
                (Some(ActionKind::SetSetting(a)), ActionKind::SetSetting(b)) if !same_setting(a, b)
            );
            return Some((text, fix.sure || !other_setting));
        }
        // Поправка сама целая просьба: «нет, закрой хром».
        let whole = self.parser.parse(&fix.text)?;
        let same = previous.is_some_and(|k| same_matter(&k, &whole.kind));
        Some((
            fix.text.clone(),
            (fix.sure || same) && !is_undoing(&whole.kind),
        ))
    }

    /// Откатить сделанное прошлой просьбой, новое раньше старого. Второе значение: всё ли вышло.
    fn take_back(&mut self, input: TurnInput<'_>, cancel: &CancelToken) -> (Vec<TurnEvent>, bool) {
        let mut events = Vec::new();
        let Some(mark) = self.amend.last.as_ref().map(|l| l.mark) else {
            return (events, true);
        };
        let turn = self.ids.turn();
        for _ in 0..self.exec.undo_since(mark) {
            let req = ActionRequest {
                id: self.ids.action(),
                turn,
                kind: ActionKind::UndoLast,
                origin: input.origin,
            };
            if self.decide(&req) != PolicyDecision::Allow {
                return (events, false);
            }
            events.push(TurnEvent::Intent {
                action: req.id,
                kind: req.kind.clone(),
                has_tail: true,
            });
            let outcome = self.exec.execute(&req, cancel);
            let ok = outcome.is_success();
            events.push(TurnEvent::Outcome {
                action: req.id,
                outcome,
            });
            if !ok {
                return (events, false);
            }
        }
        (events, true)
    }

    /// Собрать для мозга прошлую просьбу, её итог и поправку. Явная поправка идёт только ему:
    /// «не так громко» код понял бы как «громко». `None`: слова могут быть и новой просьбой,
    /// тогда сначала пробует код.
    fn amend_by_brain(&mut self, input: TurnInput<'_>, sure: bool) -> Option<TurnReply> {
        let said = input.text;
        // Прошлая просьба не сделана: возвращать нечего. Не выйдет у кода и эта, мозг получит обе.
        let undone = self.has_last_word();
        if undone && !sure {
            return None;
        }
        self.amend.pending = if undone {
            self.take_last_word(said)
        } else {
            Some(self.corrected(said, sure)?)
        };
        if !sure {
            return None;
        }
        Some(self.left_to_the_brain(input))
    }

    /// Фразу разбирает мозг: код понял бы её иначе, чем она сказана.
    pub(crate) fn left_to_the_brain(&mut self, input: TurnInput<'_>) -> TurnReply {
        let mut reply = self.plain_reply(input, "");
        reply.needs_brain = true;
        reply.events.insert(
            1,
            TurnEvent::NotUnderstood {
                cause: alfred_domain::NotUnderstoodCause::Parser,
                word: None,
            },
        );
        reply
    }

    /// Прошлая просьба, её итог и поправка `said` для мозга.
    fn corrected(&self, said: &str, sure: bool) -> Option<Resume> {
        let last = self.amendable()?;
        let undo = self.exec.undo_since(last.mark);
        let request = format!(
            "Прошлая просьба, уже выполнена: «{}». Теперь хозяин говорит о ней: «{said}»",
            last.request
        );
        let doubt = if sure {
            "The owner CORRECTS the previous task"
        } else {
            "The owner probably corrects the previous task; if the new words are unrelated, just do \
             them and ignore this block"
        };
        let beyond = if last.beyond {
            " A step of it is irreversible (sent, paid or erased): do not try to redo it, tell the \
             owner with `say` that it is already done."
        } else {
            ""
        };
        let how = format!(
            "{doubt}. It is ALREADY DONE. First take the wrong part back: `undo` returns the last \
             change, {undo} of them belong to that task; if nothing can be undone, or \
             the window has changed since, fix it in place.{beyond} Then do what the owner meant. Do not repeat what is already right. \
             Delete, send or pay only if the owner's words ask for it. If unclear, \
             ask one short question with `say`.\n"
        );
        Some(Resume {
            request,
            screen_block: format!("{how}Result of the previous task:\n{}\n", last.did),
            blind_block: how,
            words: format!("{} {said}", last.request),
            seen: String::new(),
            pictured: false,
            letters: false,
            foreign: false,
        })
    }

    /// Мозг берётся за поправку: дальше последним делом считаются обе просьбы вместе.
    pub(crate) fn start_amended(&mut self, r: &Resume) {
        self.checkpoint_new_request(&r.words);
        // Слова обеих просьб хозяина: по ним сверяется, что он сам просил.
        self.check_task.clone_from(&r.words);
        self.answered = None;
        self.amend_whole(&r.words);
    }

    /// Последнее дело это несколько просьб вместе, `whole`: место новой поправки в них ищет мозг.
    pub(crate) fn amend_whole(&mut self, whole: &str) {
        let now = self.now();
        if let Some(l) = self.amend.last.as_mut() {
            l.request = cut(whole);
            l.mixed = true;
            l.at = now;
        }
    }

    /// Ответ без действия.
    pub(crate) fn plain_reply(&mut self, input: TurnInput<'_>, text: &str) -> TurnReply {
        self.early.discard();
        let turn = self.ids.turn();
        TurnReply {
            text: text.to_owned(),
            events: vec![
                TurnEvent::Started {
                    turn,
                    chars: input.text.chars().count(),
                },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        }
    }
}

/// Поправлен сам глагол: «сверни хром», «нет, закрой» даёт «закрой хром».
fn changes_verb(before: &str, after: &str) -> bool {
    let rest = |t: &str| {
        t.split_whitespace()
            .skip(1)
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    let (b, a) = (rest(before), rest(after));
    !a.is_empty() && a == b
}
