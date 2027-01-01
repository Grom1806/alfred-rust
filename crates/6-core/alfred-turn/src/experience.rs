//! Запись опыта после каждого дела мозга: что делалось, вышло ли и почему нет.
//!
//! Пишутся команды и подписи из карты программы. Набранное, адреса, имена файлов и слова с экрана
//! в запись не попадают, а дела с деньгами, отправкой, удалением, памятью о хозяине и в личных
//! программах не пишутся совсем.

use std::time::Instant;

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, AppId, FailReason, PolicyDecision, Proof, Reversibility, TurnEvent,
    kept_out,
};
use alfred_exec::{Clock, IntentLog, ScreenBuilt};
use alfred_methods::{Case, Diary, Experience, HIDDEN, Tried, WORK};

use crate::{PlanReply, TurnEngine};

/// Строк прежнего опыта в запросе мозгу: больше раздует каждый запрос.
const HINTS: usize = 5;
/// Дело сделал код по выученному.
const REPLAY: &str = "replay";

/// Дело, которое идёт сейчас.
#[derive(Default)]
pub(crate) struct Lived {
    diary: Option<Diary>,
    now: Option<Now>,
}

struct Now {
    app: AppId,
    version: Box<str>,
    began: Instant,
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Подключить дневник опыта. Без него ничего не пишется и не подсказывается.
    #[must_use]
    pub fn with_diary(mut self, diary: Diary) -> Self {
        self.lived.diary = Some(diary);
        self
    }

    /// Дневник: для учёбы и проверок.
    pub fn diary(&mut self) -> Option<&mut Diary> {
        self.lived.diary.as_mut()
    }

    /// Дело началось в этой программе.
    pub(crate) fn deed_begins(&mut self, app: Option<&AppId>) {
        self.lived.now = None;
        let Some(app) = app.filter(|a| alfred_app_maps::may_capture(a.as_str())) else {
            return;
        };
        if self.lived.diary.is_none() {
            return;
        }
        let window = self.exec.desktop().foreground().ok().flatten();
        self.lived.now = Some(Now {
            app: app.clone(),
            version: window.map_or_else(Box::default, |w| self.exec.desktop().version_hint(w)),
            began: Instant::now(),
        });
    }

    /// Прежний опыт этой программы для похожей просьбы, строками в экран мозга.
    pub(crate) fn add_experience(&mut self, wish: &str, built: &mut ScreenBuilt) {
        let (Some(diary), Some(now)) = (&mut self.lived.diary, &self.lived.now) else {
            return;
        };
        let told = diary.hints(now.app.as_str(), &now.version, wish, HINTS);
        if !told.is_empty() {
            built
                .full
                .push_str("\nпрежний опыт в этой программе (подсказка, а не приказ):\n");
            built.full.push_str(&told.join("\n"));
        }
    }

    /// Записать дело мозга, когда он дописал план и ход не оборван. Зовут один раз, после
    /// последнего круга; хвост продолженного дела сюда не идёт.
    pub fn note_deed(&mut self, text: &str, plan: &PlanReply) {
        if !self.only_tail(text) {
            self.note_as(text, plan, WORK);
        }
    }

    /// Дело сделал код по выученному: значит, доучивать его больше не нужно.
    pub(crate) fn note_replay(&mut self, text: &str, plan: &PlanReply) {
        self.note_as(text, plan, REPLAY);
    }

    fn note_as(&mut self, text: &str, plan: &PlanReply, how: &str) {
        if let Some(one) = self.experience_of(text, plan, how) {
            self.deed_noted(&one);
            self.keep_note(one);
        }
    }

    pub(crate) fn keep_note(&mut self, one: Experience) {
        if let Some(diary) = &mut self.lived.diary {
            let _ = diary.note(one);
        }
    }

    /// Запись о деле, которое идёт сейчас. `None`: такое дело не пишется.
    pub(crate) fn experience_of(
        &mut self,
        text: &str,
        plan: &PlanReply,
        how: &str,
    ) -> Option<Experience> {
        let now = self.lived.now.take()?;
        // Хозяин занял окно или остановил: о самом деле это ничего не говорит.
        if self.lived.diary.is_none() || kept_out(text) || self.exec.owner_took_over() {
            return None;
        }
        // Дело могло прийти в почту или банк.
        let front = self.exec.desktop().foreground().ok().flatten();
        if front.is_some_and(|w| !self.exec.capture_allowed(w)) {
            return None;
        }
        let tried = self.tried(&now, plan)?;
        Experience::new(&Case {
            app: now.app.as_str(),
            version: &now.version,
            request: text,
            tried: &tried,
            finished: plan.ignored == 0 && !crate::unfinished::left_open(&plan.text),
            how,
            checked: None,
            ms: u32::try_from(now.began.elapsed().as_millis()).unwrap_or(u32::MAX),
            at: crate::smart::now_secs(),
        })
    }

    /// Шаги дела без данных. `None`: такое дело не пишется или шаги не сходятся с событиями.
    fn tried(&self, now: &Now, plan: &PlanReply) -> Option<Vec<Tried>> {
        let refused = plan.events.iter().any(|e| {
            matches!(e, TurnEvent::Policy { decision, .. } if *decision != PolicyDecision::Allow)
        });
        if refused || plan.pending_consent.is_some() || plan.page.is_some() || plan.foreign {
            return None;
        }
        let kind = |id| {
            plan.events.iter().find_map(|e| match e {
                TurnEvent::Intent { action, kind, .. } if *action == id => Some(kind),
                _ => None,
            })
        };
        let ended: Vec<_> = plan
            .events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Outcome { action, outcome } => Some((kind(*action), outcome)),
                _ => None,
            })
            .collect();
        // Строка и итог пишутся вместе, шаг за шагом.
        if ended.len() != plan.lines.len() {
            return None;
        }
        let steps = plan.lines.iter().zip(ended);
        steps
            .enumerate()
            .map(|(n, (line, (kind, outcome)))| {
                let mut step = self.tried_step(now, kind?, line, outcome)?;
                if step.ok && plan.partly.contains(&n) {
                    step.ok = false;
                    step.why = Some("not complete".to_owned());
                }
                Some(step)
            })
            .collect()
    }

    fn tried_step(
        &self,
        now: &Now,
        kind: &ActionKind,
        line: &str,
        outcome: &ActionOutcome,
    ) -> Option<Tried> {
        if kind.reversibility() != Reversibility::Reversible {
            return None;
        }
        let why = why(outcome)?;
        let verb = line.split_whitespace().next()?.to_lowercase();
        let label = |name: &str| self.shown(now, name);
        let rest = || line.trim()[verb.len()..].trim().to_owned();
        let (does, data) = match kind {
            ActionKind::Press { target, .. }
            | ActionKind::Select { target, .. }
            | ActionKind::Expand { target, .. }
            | ActionKind::ReadValue { target, .. } => {
                (format!("{verb} {}", label(target.as_str())), None)
            }
            ActionKind::MenuSelect { path, .. } => {
                (format!("{verb} {}", label(path.as_str())), None)
            }
            ActionKind::Toggle { target, on, .. } => {
                let state = on.map_or("", |on| if on { " = on" } else { " = off" });
                (format!("{verb} {}{state}", label(target.as_str())), None)
            }
            ActionKind::SetValue { spec, .. } => (
                format!("{verb} {} =", label(spec.target.as_str())),
                Some(spec.text.as_str().to_owned()),
            ),
            ActionKind::AppCommand { cmd } => (
                format!("{verb} {}", cmd.command),
                cmd.arg.as_ref().map(|a| a.as_str().to_owned()),
            ),
            // Программы, клавиши и настройки: данных хозяина в них нет.
            ActionKind::OpenApp { .. }
            | ActionKind::CloseApp { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::FrontWindow { .. }
            | ActionKind::Key { .. }
            | ActionKind::SetSetting(_) => (line.trim().to_owned(), None),
            // Тема это сама просьба: она в записи уже есть.
            ActionKind::Draw { .. } => (verb, None),
            ActionKind::Remember { .. }
            | ActionKind::Recall { .. }
            | ActionKind::Forget { .. }
            | ActionKind::Remind { .. }
            | ActionKind::RemindAt { .. }
            | ActionKind::WebApp { .. } => return None,
            _ => (verb.clone(), Some(rest()).filter(|r| !r.is_empty())),
        };
        let seen = matches!(
            outcome,
            ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence }
                if !matches!(evidence.proof, Proof::Dispatched | Proof::Typed | Proof::KeysSent)
        );
        Some(Tried {
            does,
            data,
            ok: why.is_empty(),
            seen,
            why: (!why.is_empty()).then(|| why.to_owned()),
        })
    }

    /// Подпись, которую можно записать: только из карты программы. Любая другая могла прийти с
    /// экрана или из слов хозяина.
    fn shown(&self, now: &Now, name: &str) -> String {
        let known = self.exec.map_label(&now.app, name);
        known.unwrap_or_else(|| HIDDEN.to_owned())
    }

    /// «Забудь»: последнее дело с этой просьбой или весь опыт. Сколько записей ушло.
    pub(crate) fn forget_deeds(&mut self, deed: Option<(&str, &str)>) -> Option<usize> {
        // Поправка вернула бы забытое в дневник.
        self.forget_noted();
        self.lived.diary.as_mut()?.forget(deed).ok()
    }
}

/// Почему шаг не вышел; пусто: вышел. `None`: дело остановили, писать не о чем.
const fn why(outcome: &ActionOutcome) -> Option<&'static str> {
    Some(match outcome {
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => "",
        ActionOutcome::Cancelled { .. } => return None,
        ActionOutcome::Unknown => "unclear",
        ActionOutcome::Ambiguous { .. } => "several alike",
        ActionOutcome::Failed(why) => match why {
            FailReason::NotInstalled => "program not found",
            FailReason::LaunchFailed { .. } => "refused",
            FailReason::WrongTarget { .. } => "wrong program",
            FailReason::Timeout => "timeout",
            FailReason::StillStarting => "still starting",
            FailReason::WaitingForOwner => "a dialog waits for the owner",
            FailReason::NotRunning => "not running",
            FailReason::NotFound => "not found",
        },
    })
}
