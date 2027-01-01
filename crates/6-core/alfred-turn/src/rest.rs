//! Просьба, начало которой сделал разбор фразы: «открой блокнот и …». Программа уже на экране,
//! осталось дело в ней. Способ узнаётся по всей просьбе, а сам держит только остаток. Раньше такие
//! просьбы не запоминались совсем, и каждый повтор заново решал мозг.

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, ActionOutcome, Origin, Proof, TurnEvent};
use alfred_exec::{CancelToken, Clock, FEW_CONTROLS, IntentLog, ScreenBuilt};
use alfred_intent::window_place;
use alfred_plan_cache::Learned;

use crate::early::MAX_CLAUSES;
use crate::engine::Opened;
use crate::{PlanReply, SkillRun, TurnEngine, TurnReply};

/// Остаток фразы, который поймёт только мозг: её начало уже сделано по ходу речи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rest<'a> {
    /// Слова остатка.
    pub text: &'a str,
    /// Окно открыто только что и может быть ещё не дорисовано.
    pub fresh: bool,
}

impl Rest<'_> {
    /// Готово ли окно, чтобы показать его мозгу. Только что открытое он увидел бы одной рамкой.
    #[must_use]
    pub const fn drawn(&self, screen: &ScreenBuilt) -> bool {
        !self.fresh || screen.elements >= FEW_CONTROLS
    }
}

/// Просьба, которую начал код или мозг по ходу речи, и её остаток для мозга.
#[derive(Debug, Clone)]
pub(crate) struct Begun {
    whole: String,
    rest: String,
    /// Код начал с программы или сайта: такой способ можно запомнить.
    opened: bool,
    /// Начало делал мозг, пока хозяин говорил.
    by_brain: bool,
}

impl Begun {
    /// Просьба `whole`, начало которой мозг сделал, пока хозяин договаривал остаток `rest`.
    pub(crate) fn by_brain(whole: &str, rest: &str) -> Self {
        Self {
            whole: whole.to_owned(),
            rest: rest.to_owned(),
            opened: false,
            by_brain: true,
        }
    }

    /// Остаток, если просьбу `whole` начал мозг, пока хозяин говорил.
    pub(crate) fn left_to_say(&self, whole: &str) -> Option<&str> {
        self.rest_of(whole).filter(|_| self.by_brain)
    }

    /// Остаток, если код начал именно просьбу `whole`.
    pub(crate) fn rest_of(&self, whole: &str) -> Option<&str> {
        (self.whole == whole).then_some(&*self.rest)
    }

    /// Вся просьба, остаток которой `rest`.
    pub(crate) fn whole_of(&self, rest: &str) -> Option<&str> {
        (self.rest == rest).then_some(&*self.whole)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Доделать без мозга остаток `rest` просьбы `whole`; `begun`: чем её начал код.
    ///
    /// Сначала способ всей просьбы, затем выученное в этой программе отдельно: «открой блокнот и
    /// включи перенос» это «включи перенос» в нём. На сайте остаток сам по себе значит другое:
    /// «найди …» после «открой ютуб» ищет не там, где просто «найди …». Остаток, равный просьбе,
    /// значит, что код ничего не сделал: ищется обычный способ.
    pub fn run_skill_rest(
        &mut self,
        (whole, rest): (&str, &str),
        begun: &TurnReply,
        origin: Origin,
        cancel: &CancelToken,
    ) -> SkillRun {
        self.smart.begun = (whole != rest).then(|| Begun {
            whole: whole.to_owned(),
            rest: rest.to_owned(),
            opened: false,
            by_brain: false,
        });
        // После «да» доделывает мозг: способ всей просьбы повторил бы её с начала.
        if self.agreed.is_some() {
            return SkillRun::Miss;
        }
        if whole == rest {
            return self.run_skill_from(whole, origin, cancel);
        }
        let Some(start) = opened(&begun.events) else {
            return SkillRun::Miss;
        };
        let mut run = self.run_skill_from(whole, origin, cancel);
        if matches!(run, SkillRun::Miss) && self.in_front(start, &begun.events) {
            run = self.run_skill_from(rest, origin, cancel);
        }
        if matches!(run, SkillRun::Done(_)) {
            self.smart.begun = None;
        } else {
            self.smart.left_over(whole, rest);
            if let Some(begun) = &mut self.smart.begun {
                begun.opened = true;
            }
        }
        run
    }

    /// Остаток неоконченной фразы `text`, если всё до него уже сделано по ходу речи, а сам он
    /// достанется мозгу. Ничего не исполняет. `None`: код понимает фразу целиком, не понимает с
    /// первого слова или ещё не довёл начало до конца.
    pub fn begun_rest<'a>(&mut self, text: &'a str) -> Option<Rest<'a>> {
        if !self.early.has_executed() {
            return None;
        }
        let mut rest = Rest { text, fresh: false };
        let mut front_known = true;
        let mut opened = Opened::default();
        let mut before: Option<ActionKind> = None;
        for index in 0..MAX_CLAUSES {
            let Some(parsed) = before
                .take()
                .and_then(|kind| self.parser.same_for(&kind, rest.text))
                .or_else(|| self.clause_after(&opened, index, rest.text, front_known))
            else {
                let ours = index == 0 || alfred_intent::answers_itself(rest.text);
                return (!ours).then_some(rest);
            };
            opened.note(&parsed.kind);
            rest.text = parsed.tail?;
            let done = self.early.done(index, &parsed.kind)?;
            rest.fresh |= !stood_before(done);
            // Окно ещё переедет: снимок до этого показал бы его на старом месте.
            if window_place(&parsed.kind, rest.text).is_some() {
                return None;
            }
            front_known = matches!(
                &parsed.kind,
                ActionKind::OpenApp { app } | ActionKind::FocusApp { app }
                    if self.exec.foreground_app().as_ref() == Some(app)
            );
            before = Some(parsed.kind);
        }
        None
    }

    /// Удачный план мозга запоминается навыком: в следующий раз без модели. `part`: мозг делал лишь
    /// остаток `text` просьбы, которую начал код.
    pub fn learn_done(&mut self, part: bool, text: &str, plan: &PlanReply) {
        if part {
            let _ = self.learn_rest(text, plan);
        } else {
            let _ = self.learn_plan(text, plan);
            self.note_deed(text, plan);
        }
    }

    /// Мозг доделал остаток `rest` начатой кодом просьбы: запомнить его способ под всей просьбой.
    pub fn learn_rest(&mut self, rest: &str, plan: &PlanReply) -> Option<Learned> {
        let begun = self.smart.begun.take();
        let begun = begun.filter(|b| b.opened && b.rest == rest)?;
        self.learn_plan(&begun.whole, plan)
    }

    /// Впереди ли окно программы, которую открыл код.
    fn in_front(&self, start: &ActionKind, events: &[TurnEvent]) -> bool {
        if !matches!(
            start,
            ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. }
        ) {
            return false;
        }
        let shown = events.iter().find_map(|e| match e {
            TurnEvent::Outcome {
                outcome: ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence },
                ..
            } => Some(evidence.window),
            _ => None,
        });
        shown.is_some() && self.exec.desktop().foreground().ok().flatten() == shown
    }
}

/// Окно было открыто и до просьбы.
const fn stood_before(outcome: &ActionOutcome) -> bool {
    match outcome {
        ActionOutcome::AlreadyDone { .. } => true,
        ActionOutcome::Done { evidence } => matches!(evidence.proof, Proof::Shown),
        _ => false,
    }
}

/// Программа или сайт, которыми код начал просьбу; место окна и шаг, на котором он ничего не нашёл,
/// не в счёт. `None`: начал он с другого, и что сейчас впереди, неизвестно: файл, например, ещё
/// открывается.
fn opened(events: &[TurnEvent]) -> Option<&ActionKind> {
    let failed = events.iter().find_map(|e| match e {
        TurnEvent::Outcome { action, outcome } if !outcome.is_success() => Some(action),
        _ => None,
    });
    let mut kinds = events.iter().filter_map(|e| match e {
        TurnEvent::Intent { action, kind, .. }
            if !matches!(kind, ActionKind::FrontWindow { .. }) && Some(action) != failed =>
        {
            Some(kind)
        }
        _ => None,
    });
    let first = kinds.next().filter(|k| {
        matches!(
            k,
            ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } | ActionKind::OpenSite { .. }
        )
    })?;
    kinds.next().is_none().then_some(first)
}
