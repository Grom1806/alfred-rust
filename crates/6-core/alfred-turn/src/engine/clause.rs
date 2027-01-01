//! Исполнение одной части фразы: защита, действие, ответ и ступень лестницы.

use super::{Chain, TurnEngine};
use crate::marks::Marker;
use crate::reply;
use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, Origin, PolicyDecision, Rung, Stage,
    TurnEvent,
};
use alfred_exec::{CancelToken, Clock, Detail, IntentLog, PackageFound};
use std::time::Duration;

/// Программы на компьютере нет.
const ABSENT: ActionOutcome = ActionOutcome::Failed(FailReason::NotInstalled);

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Одна часть фразы: намерение, защита, исполнение или готовый итог. `true` — дальше не идти.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_clause(
        &mut self,
        index: usize,
        kind: ActionKind,
        has_tail: bool,
        origin: Origin,
        cancel: &CancelToken,
        events: &mut Vec<TurnEvent>,
        m: Marker,
        run: &mut Chain,
    ) -> bool {
        let req = ActionRequest {
            id: self.ids.action(),
            turn: m.turn(),
            kind: self.click_in_front(crate::my_data::by_label(kind), false),
            origin,
        };
        events.push(TurnEvent::Intent {
            action: req.id,
            kind: req.kind.clone(),
            has_tail,
        });
        let decision = self.decide(&req);
        events.push(TurnEvent::Policy {
            action: req.id,
            decision: decision.clone(),
        });
        m.mark(self.exec.clock().now(), Stage::PolicyDecided, events);
        match decision {
            PolicyDecision::Deny(why) => {
                self.early.discard();
                run.say(reply::denied(why));
                true
            }
            PolicyDecision::Ask => {
                self.early.discard();
                run.say(&self.question(&req.kind));
                self.remember_question(req.clone());
                run.pending = Some(req);
                true
            }
            PolicyDecision::Allow => {
                m.mark(self.exec.clock().now(), Stage::ActionStarted, events);
                let began = self.exec.clock().now();
                self.exec.take_sighted();
                let done = self.clause_outcome(index, &req, cancel, events);
                if done.started {
                    m.mark(self.exec.clock().now(), Stage::ActionDone, events);
                    let rung = self.rung_of(&req.kind);
                    events.push(self.rung_event(rung, began, done.outcome.is_success()));
                }
                let detail = done.detail;
                if let Some(kind) = self.leads_to(&req.kind, &done.outcome, detail.as_ref()) {
                    if done.outcome == ABSENT {
                        let names = self.parser.catalog();
                        run.say(&reply::spoken(&done.outcome, &req.kind, names, None));
                    }
                    events.push(TurnEvent::Outcome {
                        action: done.action,
                        outcome: done.outcome,
                    });
                    return self.run_clause(index, kind, has_tail, origin, cancel, events, m, run);
                }
                let text = match &done.correction {
                    Some(note) => {
                        reply::corrected_text(note, &done.outcome, &req.kind, self.parser.catalog())
                    }
                    None => reply::spoken(
                        &done.outcome,
                        &req.kind,
                        self.parser.catalog(),
                        detail.as_ref(),
                    ),
                };
                let by_code = &mut self.smart.by_code;
                by_code.ended((&req.kind, &done.outcome), detail.as_ref(), &text);
                // Найденное ещё по ходу речи мозг тоже должен видеть: «… и открой первый из них».
                let news = done.started || detail.is_some();
                if has_tail && news && done.outcome.is_success() {
                    by_code.note(&req.kind, detail.as_ref(), &text);
                }
                let picture = crate::picture::lines(&done.outcome, detail.as_ref());
                if !picture.is_empty() {
                    self.picture = picture;
                }
                if let Some(page) = detail.and_then(crate::reply_world::foreign) {
                    run.page = Some(page);
                }
                run.say(&text);
                let cancelled = matches!(done.outcome, ActionOutcome::Cancelled { .. });
                events.push(TurnEvent::Outcome {
                    action: done.action,
                    outcome: done.outcome,
                });
                cancelled
            }
        }
    }

    /// Просьба ведёт к другому действию; можно ли его, решает таблица защиты.
    fn leads_to(
        &self,
        kind: &ActionKind,
        outcome: &ActionOutcome,
        detail: Option<&Detail>,
    ) -> Option<ActionKind> {
        match (kind, detail) {
            // Файл оказался программой: спросить, запустить или отказать.
            (_, Some(Detail::Program(path))) => Some(ActionKind::RunFile { path: path.clone() }),
            // Программа нашлась в каталоге. Выбирать не пришлось, только если её номер целиком
            // назвал сам хозяин.
            (ActionKind::FindPackage { name }, Some(Detail::Package(PackageFound::One(pack)))) => {
                Some(ActionKind::InstallPackage {
                    by_id: name.as_str().trim().eq_ignore_ascii_case(pack.id.as_str()),
                    pack: pack.clone(),
                })
            }
            (ActionKind::FindInstalled { .. }, Some(Detail::Package(PackageFound::One(pack)))) => {
                Some(ActionKind::RemovePackage { pack: pack.clone() })
            }
            // Своей программы нет, а сайт с тем же именем есть.
            (ActionKind::OpenApp { app }, _) if *outcome == ABSENT => {
                let site = self.parser.site_of(app)?;
                Some(ActionKind::OpenSite { site })
            }
            _ => None,
        }
    }

    /// На какой ступени лестницы исполнено действие фразы, понятой без мозга.
    fn rung_of(&self, kind: &ActionKind) -> Rung {
        if self.exec.take_sighted() {
            return Rung::Screen;
        }
        match kind {
            ActionKind::Draw {
                app: Some(app),
                topic,
                ..
            } if self.exec.can_build(app, topic.as_str()) => Rung::Objects,
            ActionKind::Draw { .. } => Rung::Brain,
            ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::Toggle { .. }
            | ActionKind::Select { .. }
            | ActionKind::Expand { .. }
            | ActionKind::Scroll { .. }
            | ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::AppCommand { .. } => Rung::Keys,
            _ => Rung::Code,
        }
    }

    /// Запись «ступень, сколько, вышло ли» с начала `began`.
    pub(crate) fn rung_event(&self, rung: Rung, began: Duration, ok: bool) -> TurnEvent {
        let spent = self.exec.clock().now().saturating_sub(began);
        TurnEvent::Rung {
            rung,
            ms: u32::try_from(spent.as_millis()).unwrap_or(u32::MAX),
            ok,
        }
    }
}
