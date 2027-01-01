//! Просил ли об этом шаге сам хозяин, решает тот, кто чужого текста не видел.
//!
//! Прочитав документ или страницу, мозг мог послушаться их, а не хозяина, поэтому дальше он делает
//! только то, о чём хозяин просил сам. По словам это узнаётся не всегда: «посмотри в памятке, какая
//! громкость нужна, и сделай такую» кончалось отказом (проба 24.12). Тогда спрашивается второй мозг
//! ([`AskedJudge`]): ему дают одну просьбу хозяина и название дела, которое составил код. Ни
//! прочитанного, ни слов первого мозга он не видит, и подговорить его некому.
//!
//! То же и до чтения, где код ждёт в просьбе своё слово: «разгреби мне загрузки» слова «разложи» не
//! содержит. Знакомое слово разрешает дело сразу, а его отсутствие ничего не запрещает.
//!
//! Ответ идёт около секунды, и ждать его на каждом деле хозяину незачем. Пока мозг думает над
//! прочитанным, судью спрашивают сразу обо всём, что бывает чаще ([`AskedJudge::ahead`]): названное им
//! делается без ожидания, а об остальном его спросят отдельно, как раньше.
//!
//! Он может и промолчать: процесс не поднялся, нет сети, вышел срок. Это не «нет», ничего не решено, и
//! о деле один раз спрашивают хозяина: дела здесь все обратимые.
//!
//! Вопросов «да?» это не отменяет: необратимое спрашивает хозяина, как всегда.

use std::sync::{MutexGuard, PoisonError};
use std::time::Instant;

use alfred_domain::{
    ActionKind, ActionRequest, DenyReason, Fingerprint, JudgeCode, Origin, PolicyDecision,
    TurnEvent,
};
use alfred_exec::CancelToken;

use crate::provenance::{AHEAD, asked_ahead, one_file};

/// Что судья сказал о деле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Не просил.
    No,
    /// Просил об этом деле.
    Yes,
    /// Хозяин велел сделать всё, что написано в прочитанном: «сделай по списку». Остальные дела оттуда
    /// тоже его, и о каждом заново не спрашивают.
    All,
}

/// Ответ на вопрос сразу о многом ([`AskedJudge::ahead`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    /// Обо всём, что написано в прочитанном, как [`Asked::All`].
    All,
    /// О делах с этими номерами в списке, с нуля.
    These(Vec<usize>),
}

/// Тот, кто решает по одним словам хозяина.
pub trait AskedJudge: Send {
    /// Просил ли хозяин словами `task` о деле `deed`. `None`: ответа нет, решать хозяину.
    fn asked(&mut self, task: &str, deed: &str, cancel: &CancelToken) -> Option<Asked>;

    /// Спросить, о каких из `things` просил хозяин, и ответа не ждать. `false`: не спросили.
    fn ahead(&mut self, _task: &str, _things: &[&str]) -> bool {
        false
    }

    /// Ответ на [`Self::ahead`]. `None`: его нет, решать хозяину.
    fn listed(&mut self, _cancel: &CancelToken) -> Option<Listed> {
        None
    }

    /// Мозг закончил: держать для этой просьбы больше ничего не нужно.
    fn end(&mut self) {}
}

/// Вопрос сразу обо всём.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Ahead {
    #[default]
    No,
    /// Спросили, ответа ещё никто не ждал.
    Sent,
    /// Номера дел, о которых хозяин просил.
    Known(Vec<usize>),
}

/// Судья и то, что уже решено об этой просьбе: дважды об одном не спрашивают ни его, ни хозяина.
pub(crate) struct Judge {
    mind: Box<dyn AskedJudge>,
    task: String,
    told: Vec<(String, JudgeCode)>,
    /// Что он сказал заранее.
    ahead: Ahead,
    /// Он велел сделать всё, что там написано.
    all: bool,
    /// Уже промолчал: до конца просьбы его больше не ждут.
    silent: bool,
    /// Шаг, о котором вместо него спросили хозяина, и название дела.
    doubt: Option<(Fingerprint, String)>,
    /// До этого шага мозг уже прочитал чужой текст.
    read: bool,
    /// Ответы, которых ещё нет в журнале.
    log: Vec<TurnEvent>,
    /// О чём он сказал «нет» последним: мозг узнаёт об этом словами.
    denied: Option<String>,
}

/// Больше разных дел за одну просьбу у него не спрашивают.
const MAX_ASKED: usize = 16;

impl Judge {
    pub(crate) fn new(judge: Box<dyn AskedJudge>) -> Self {
        Self {
            mind: judge,
            task: String::new(),
            told: Vec::new(),
            ahead: Ahead::No,
            all: false,
            silent: false,
            doubt: None,
            read: false,
            log: Vec::new(),
            denied: None,
        }
    }

    /// Мозг закончил. Решённое остаётся: просьба может ждать «да» хозяина или его «продолжи».
    pub(crate) fn end(&mut self) {
        self.mind.end();
        // Непрочитанный ответ ушёл вместе с процессом: после «да» хозяина это не молчание судьи.
        if self.ahead == Ahead::Sent {
            self.ahead = Ahead::No;
        }
    }

    fn forget(&mut self) {
        self.task.clear();
        self.told.clear();
        self.ahead = Ahead::No;
        self.all = false;
        self.silent = false;
        self.doubt = None;
        self.log.clear();
        self.denied = None;
    }

    fn about(&mut self, task: &str) {
        if self.task != task {
            self.forget();
            task.clone_into(&mut self.task);
        }
    }

    /// Мозг сейчас думает: спросить обо всём сразу. Один раз за просьбу.
    fn ask_ahead(&mut self, task: &str) {
        self.about(task);
        if self.ahead == Ahead::No && !self.all && !self.silent {
            let things: Vec<_> = AHEAD.iter().map(|(thing, _)| *thing).collect();
            if self.mind.ahead(task, &things) {
                self.ahead = Ahead::Sent;
            }
        }
    }

    /// Ответ судьи о деле, о котором его ещё не спрашивали. Сперва то, что он сказал заранее:
    /// названного там довольно, а пропущенное не «нет», о нём спрашивают отдельно.
    fn answer(&mut self, deed: &str, cancel: &CancelToken) -> Option<Asked> {
        if self.ahead == Ahead::Sent {
            self.ahead = match self.mind.listed(cancel)? {
                Listed::All => return Some(Asked::All),
                Listed::These(these) => Ahead::Known(these),
            };
        }
        let known = |at: usize| matches!(&self.ahead, Ahead::Known(these) if these.contains(&at));
        if asked_ahead(deed).any(known) {
            return Some(Asked::Yes);
        }
        let task = std::mem::take(&mut self.task);
        let answer = self.mind.asked(&task, deed, cancel);
        self.task = task;
        answer
    }

    fn asked(&mut self, task: &str, deed: &str, cancel: &CancelToken) -> JudgeCode {
        self.about(task);
        if let Some((_, said)) = self.told.iter().find(|(d, _)| *d == deed) {
            return *said;
        }
        if self.all {
            return JudgeCode::Yes;
        }
        if self.told.len() >= MAX_ASKED || cancel.is_cancelled() {
            return JudgeCode::No;
        }
        if !self.silent {
            let began = Instant::now();
            let answer = self.answer(deed, cancel);
            self.all = answer == Some(Asked::All);
            let said = match answer {
                Some(Asked::Yes | Asked::All) => JudgeCode::Yes,
                Some(Asked::No) => JudgeCode::No,
                // «Стоп» хозяина это не молчание судьи.
                None if cancel.is_cancelled() => return JudgeCode::No,
                None => JudgeCode::Silent,
            };
            self.log.push(TurnEvent::Judged {
                deed: deed.into(),
                said,
                ms: u32::try_from(began.elapsed().as_millis()).unwrap_or(u32::MAX),
            });
            self.silent = said == JudgeCode::Silent;
            self.told.push((deed.to_owned(), said));
            return said;
        }
        self.told.push((deed.to_owned(), JudgeCode::Silent));
        JudgeCode::Silent
    }
}

impl<D: alfred_desktop::Desktop, C: alfred_exec::Clock, L: alfred_exec::IntentLog>
    crate::TurnEngine<D, C, L>
{
    fn judge(&self) -> Option<MutexGuard<'_, Judge>> {
        let judge = self.judge.as_ref()?;
        Some(judge.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Ответ судьи о деле `deed`. Без судьи, без слов хозяина и с телефона он всегда «нет».
    fn judged(&self, deed: &str, cancel: &CancelToken) -> JudgeCode {
        if self.remote_task || self.check_task.is_empty() {
            return JudgeCode::No;
        }
        self.judge().map_or(JudgeCode::No, |mut judge| {
            let task = self.judged_task();
            let said = judge.asked(task, deed, cancel);
            self.in_trial(|trial| trial.judged(task, deed, &format!("{said:?}")));
            judge.denied = (said == JudgeCode::No).then(|| deed.to_owned());
            said
        })
    }

    /// Просьба для судьи. Ответ хозяина на слова мозга («решай сам») понятен только вместе с ними.
    fn judged_task(&self) -> &str {
        let told = self.answered.as_ref().map(|a| a.told.as_str());
        told.unwrap_or(&self.check_task)
    }

    /// О чём судья сказал «нет» с прошлого раза.
    pub(crate) fn take_denied(&self) -> Option<String> {
        self.judge()?.denied.take()
    }

    /// Мозг прочитал ответы рук и думает, что делать дальше: судья тем временем решает, о чём просил
    /// хозяин. Просьбе, которая ждёт одного ответа, он не нужен.
    pub(crate) fn judge_ahead(&self) {
        if self.remote_task
            || self.check_task.is_empty()
            || alfred_intent::only_listens(self.his_words())
        {
            return;
        }
        if let Some(mut judge) = self.judge() {
            judge.ask_ahead(self.judged_task());
        }
    }

    /// Просил ли хозяин в этой просьбе о деле `deed`. Молчание судьи это не «да».
    pub(crate) fn he_asked(&self, deed: &str, cancel: &CancelToken) -> bool {
        self.judged(deed, cancel) == JudgeCode::Yes
    }

    /// Решение о шаге мозга. Отказ «это из чужого текста» пересматривается, если второй мозг по
    /// словам хозяина подтвердит, что просил он сам, а промолчит, так решает хозяин. Второе: дело
    /// подтверждено, и имя или адрес в нём может быть из прочитанного.
    pub(crate) fn decide_or_ask(
        &self,
        req: &ActionRequest,
        cancel: &CancelToken,
    ) -> (PolicyDecision, bool) {
        let decision = self.decide(req);
        if decision == PolicyDecision::Deny(DenyReason::ForeignOrigin) {
            self.decide_by_sense(req, cancel)
        } else {
            (decision, false)
        }
    }

    /// То же, когда о деле не говорят слова просьбы: «разгреби мне загрузки», «чтоб духу этой вкладки
    /// тут не было». Знакомого коду слова здесь нет, и это ещё не отказ: просил ли о таком хозяин,
    /// решает судья. Дело без названия ([`Self::deed_after`]) остаётся закрытым.
    pub(crate) fn decide_by_sense(
        &self,
        req: &ActionRequest,
        cancel: &CancelToken,
    ) -> (PolicyDecision, bool) {
        let refused = (PolicyDecision::Deny(DenyReason::ForeignOrigin), false);
        let Some(deed) = self.deed_after(req) else {
            return refused;
        };
        let mut said = self.judged(&deed, cancel);
        // «Список дел» это «дела.txt»: без имени судья о таком файле сказал «нет» (большие дела 25.12).
        if said == JudgeCode::No
            && let Some(one) = one_file(&req.kind, &deed)
        {
            said = self.judged(&one, cancel);
        }
        match said {
            JudgeCode::Yes => (self.decide_as(req, true), true),
            JudgeCode::No => refused,
            JudgeCode::Silent => {
                let asked = self.decide_as(req, true);
                // У защиты есть и другая причина, например напоминание не на тот день.
                if matches!(asked, PolicyDecision::Deny(_)) {
                    return (asked, false);
                }
                // Вопрос без слов хозяин не услышит, и просьба повиснет. Отказ хотя бы узнает мозг.
                if self.question(&req.kind).is_empty() {
                    return refused;
                }
                if let Some(mut judge) = self.judge() {
                    judge.doubt = Some((req.kind.fingerprint(), deed));
                    judge.read = req.origin == Origin::Model { foreign_seen: true };
                }
                (PolicyDecision::Ask, false)
            }
        }
    }

    /// Ждёт ли шаг `kind` хозяина потому, что судья промолчал, а попросить о нём мог и прочитанный
    /// текст.
    pub(crate) fn may_be_foreign(&self, kind: &ActionKind) -> bool {
        self.judge()
            .filter(|judge| judge.read)
            .and_then(|judge| judge.doubt.as_ref().map(|(step, _)| step.kind() == kind))
            .unwrap_or(false)
    }

    /// Хозяин ответил о шаге `kind`. «Нет» закрывает всё дело до конца просьбы, а «да», как любое
    /// согласие, относится к одному шагу.
    pub(crate) fn he_answered(&self, kind: &ActionKind, yes: bool) {
        let Some(mut judge) = self.judge() else {
            return;
        };
        let Some((step, deed)) = judge.doubt.take() else {
            return;
        };
        if yes || step.kind() != kind {
            return;
        }
        if let Some((_, said)) = judge.told.iter_mut().find(|(d, _)| *d == deed) {
            *said = JudgeCode::No;
        }
    }

    /// Новая просьба: решённое о прежней к ней не относится.
    pub(crate) fn forget_judged(&self) {
        if let Some(mut judge) = self.judge() {
            judge.forget();
        }
    }

    /// Ответы судьи, которых ещё нет в журнале. Звать после каждого круга мозга.
    pub fn take_judged(&self) -> Vec<TurnEvent> {
        self.judge()
            .map_or_default(|mut judge| std::mem::take(&mut judge.log))
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, AskedJudge, CancelToken, Judge, JudgeCode, Listed};

    /// Как живой: конец хода уносит и процесс, и ответ, который никто не прочитал.
    #[derive(Default)]
    struct Mind(Option<Listed>);

    impl AskedJudge for Mind {
        fn asked(&mut self, _: &str, _: &str, _: &CancelToken) -> Option<Asked> {
            Some(Asked::Yes)
        }
        fn ahead(&mut self, _: &str, _: &[&str]) -> bool {
            self.0 = Some(Listed::These(Vec::new()));
            true
        }
        fn listed(&mut self, _: &CancelToken) -> Option<Listed> {
            self.0.take()
        }
        fn end(&mut self) {
            self.0 = None;
        }
    }

    #[test]
    fn an_answer_lost_with_the_turn_is_not_his_silence() {
        let mut judge = Judge::new(Box::<Mind>::default());
        judge.ask_ahead("убери вкладку");
        judge.end();
        let said = judge.asked("убери вкладку", "close browser tabs", &CancelToken::new());
        assert_eq!(said, JudgeCode::Yes);
    }
}
