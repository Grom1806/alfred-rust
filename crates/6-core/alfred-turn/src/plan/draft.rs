//! «Ответь ему, что приду завтра»: мозг пишет слова ответа, в поле сообщения их ставит код.
//!
//! Мозг видел чужую переписку, поэтому действий ему не даётся: из его плана берётся один текст.
//! Куда его поставить, решил код по словам хозяина ещё до ответа мозга. Отправляет хозяин.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionRequest, Channel, Origin, PolicyDecision, Target, TurnEvent,
};
use alfred_exec::{CancelToken, Clock, Drafted, IntentLog};
use alfred_plan::{PlanLine, parse_line, plain_line};

use super::{Flow, Run};
use crate::{TurnEngine, reply};

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Пишет ли мозг черновик ответа.
    pub(super) fn drafting(&self) -> bool {
        self.smart.draft().is_some() && !self.smart.replays()
    }

    /// Строки мозга, когда он пишет черновик. Команды не исполняются и не заканчивают дело, «#12»
    /// здесь номер заказа, а не элемент окна.
    pub(super) fn draft_lines(&self, lines: &[Box<str>], run: &mut Run<'_>) -> Flow {
        let done = lines.iter().any(|line| {
            let line = plain_line(line.clone(), self.parser.catalog());
            self.draft_line(&line, run) == Flow::Stop
        });
        if done { Flow::Stop } else { Flow::Go }
    }

    fn draft_line(&self, line: &str, run: &mut Run<'_>) -> Flow {
        match parse_line(line, self.parser.catalog()) {
            PlanLine::Say(text) => run.draft.push(text.replace("\\n", "\n")),
            PlanLine::Act(ActionKind::TypeText { text }) => {
                run.draft.push(text.as_str().replace("\\n", "\n"));
            }
            // «Допиши в конец» здесь то же: поле с ответом одно, и ставит его код.
            PlanLine::Act(ActionKind::EditText { edit }) if edit.adds() => {
                run.draft.push(edit.with.as_str().to_owned());
            }
            // Перенос строки без нового `say`: иначе хозяин получил бы полсообщения.
            PlanLine::Unknown if !run.draft.is_empty() => run.draft.push(line.to_owned()),
            PlanLine::Done => {
                run.finished = true;
                return Flow::Stop;
            }
            _ => {}
        }
        Flow::Go
    }

    /// Поставить написанное в поле и сказать, что вышло.
    pub(super) fn put_draft(&self, cancel: &CancelToken, run: &mut Run<'_>) {
        let Some(place) = self.smart.draft() else {
            return;
        };
        if cancel.is_cancelled() {
            return;
        }
        let text = std::mem::take(&mut run.draft).join("\n");
        if text.trim().is_empty() {
            run.say(reply::DRAFT_EMPTY);
            return;
        }
        let channel = if self.remote_task {
            Channel::Remote
        } else {
            Channel::Text
        };
        let req = ActionRequest {
            id: self.ids.action(),
            turn: run.turn,
            kind: ActionKind::TypeText {
                text: Target::new(&text),
            },
            origin: Origin::Owner { channel },
        };
        run.events.push(TurnEvent::Intent {
            action: req.id,
            kind: req.kind.clone(),
            has_tail: false,
        });
        let decision = self.decide(&req);
        run.events.push(TurnEvent::Policy {
            action: req.id,
            decision: decision.clone(),
        });
        // Вопроса «напечатать?» здесь нет: после «да» текст пошёл бы туда, где тогда стоит курсор.
        let end = if decision == PolicyDecision::Allow {
            let (outcome, end) = self.exec.put_draft(&req, place, &text, cancel);
            run.events.push(TurnEvent::Outcome {
                action: req.id,
                outcome,
            });
            end
        } else {
            Drafted::Stuck
        };
        if cancel.is_cancelled() {
            return;
        }
        run.say(reply::drafted(end));
        if !matches!(end, Drafted::Put | Drafted::Unseen) {
            // Работа не пропадает: хозяин слышит сам ответ.
            let spoken = text.split_whitespace().collect::<Vec<_>>().join(" ");
            run.say(&format!("Мой вариант: {spoken}"));
        }
        if !run.finished {
            run.say(reply::DRAFT_BROKEN);
        }
    }
}
