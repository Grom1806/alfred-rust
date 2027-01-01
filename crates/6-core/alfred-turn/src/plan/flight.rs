//! Действия плана в своих потоках: занятия, запуск, итоги по порядку строк.

use super::answer::asks;
use super::{Flow, Run};
use crate::{TurnEngine, reply};
use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, NotUnderstoodCause, PolicyDecision, Stage,
    TurnEvent,
};
use alfred_exec::{CancelToken, Clock, Detail, Executor, IntentLog};
use alfred_plan::{self as plan_refs};
use alfred_plan::{PlanLine, parse_line, plain_line};
use std::thread::{Scope, ScopedJoinHandle};

/// Наибольшее число независимых действий плана, идущих одновременно.
const PARALLEL_CAP: usize = 4;

/// Чем занято действие: два действия идут одновременно, только если их занятия не пересекаются.
#[derive(Clone, PartialEq, Eq)]
enum Res {
    /// Запуск или закрытие одной программы.
    App(AppId),
    /// Единственная вкладка браузера: сайты и поиск идут друг за другом.
    Web,
    /// Память хозяина: записи идут по порядку.
    Memory,
    /// Окна Альфреда: собрать окно и сменить ему вид можно только по порядку.
    Own,
    /// Ничего общего с остальными (напоминание, таймер).
    Free,
}

/// Не зависит ли действие от окон и ввода: ему всё равно, что впереди.
pub(crate) fn stands_alone(kind: &ActionKind) -> bool {
    Res::of(kind).is_some()
}

impl Res {
    /// Занятие действия, которое можно вести фоном; `None` - действие зависит от окон, ввода
    /// или результата предыдущих и всегда идёт по порядку, после всех начатых.
    fn of(kind: &ActionKind) -> Option<Self> {
        Some(match kind {
            ActionKind::OpenApp { app } | ActionKind::CloseApp { app } => Self::App(app.clone()),
            ActionKind::OpenSite { .. } | ActionKind::WebSearch { .. } => Self::Web,
            ActionKind::Remember { .. } => Self::Memory,
            ActionKind::OwnWindow { .. } => Self::Own,
            ActionKind::Remind { .. }
            | ActionKind::RemindAt { .. }
            | ActionKind::Timer { .. }
            | ActionKind::Wait { .. }
            | ActionKind::OwnPlayer { .. }
            | ActionKind::Timers { .. } => Self::Free,
            _ => return None,
        })
    }

    /// Мешают ли занятия друг другу. Браузер не отличить от прочих программ по имени, поэтому
    /// веб-действие ждёт любой запуск и закрытие.
    fn clashes(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::App(a), Self::App(b)) => a == b,
            (Self::Web, Self::Web | Self::App(_))
            | (Self::Memory, Self::Memory)
            | (Self::Own, Self::Own)
            | (Self::App(_), Self::Web) => true,
            _ => false,
        }
    }
}

/// Действие, уже разрешённое защитой и идущее в своём потоке.
pub(super) struct Flight<'s> {
    req: ActionRequest,
    text: Box<str>,
    res: Res,
    handle: ScopedJoinHandle<'s, (ActionOutcome, Option<Detail>)>,
}

/// Исполнить действие и забрать его подробность в том же потоке (слот подробности у каждого свой).
pub(super) fn run_one<D: Desktop, C: Clock, L: IntentLog>(
    exec: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> (ActionOutcome, Option<Detail>) {
    let outcome = exec.execute(req, cancel);
    (outcome, exec.take_detail())
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Исполнить накопленные строки по порядку; при остановке остаток отбрасывается, а после вопроса
    /// хозяину и если дело идёт дальше, остаётся в `lines`.
    ///
    /// Независимые друг от друга действия (см. [`Res`]) уходят в свои потоки сразу, а чтение
    /// плана продолжается: следующие строки разбираются, пока они ещё идут. Любая строка,
    /// зависящая от окон, ввода или результата (и повтор той же программы), ждёт, пока все
    /// начатые действия завершатся, итоги идут в порядке строк. Защита решает про каждое
    /// действие до его начала, на этом потоке.
    pub(super) fn drain_lines<'s, 'e: 's>(
        &'e self,
        scope: &'s Scope<'s, 'e>,
        fleet: &mut Vec<Flight<'s>>,
        lines: &mut Vec<Box<str>>,
        cancel: &'e CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let mut flow = Flow::Go;
        let mut batch = std::mem::take(lines).into_iter();
        if self.reap(fleet, run) == Flow::Stop {
            self.settle(fleet, run);
            return Flow::Stop;
        }
        if self.drafting() {
            return self.draft_lines(batch.as_slice(), run);
        }
        for line in batch.by_ref() {
            if cancel.is_cancelled() {
                self.settle(fleet, run);
                return Flow::Stop;
            }
            // Дальше все, от защиты до выученных способов, видят только запись протокола.
            self.in_trial(|trial| trial.heard(&line));
            let line = plain_line(line, self.parser.catalog());
            let has_ref = line.contains('#');
            // `press #12` -> `press Сохранить`: имя берётся из таблицы последнего снимка, а она
            // меняется итогами начатых действий, поэтому сперва они завершаются.
            let text = if has_ref {
                if self.settle(fleet, run) == Flow::Stop
                    || self.speak_first(cancel, run) == Flow::Stop
                {
                    flow = Flow::Stop;
                    break;
                }
                match plan_refs::substitute_refs(&line, &mut |n| {
                    self.exec.resolve_screen_ref(n).ok()
                }) {
                    Ok(Some(t)) => t.into_boxed_str(),
                    Ok(None) => line,
                    Err(_) => {
                        self.stale_ref(&line, run);
                        flow = run.stop();
                        break;
                    }
                }
            } else {
                line
            };
            let parsed = parse_line(&text, self.parser.catalog());
            let parsed = self.step_meant(run.telling.next(parsed, &text), &text, run);
            run.m
                .mark(self.exec.clock().now(), Stage::PlanLine, &mut run.events);
            if let PlanLine::Unknown = parsed {
                run.log_lost(&text);
                // Начатое раньше могло бы вернуть место ввода: сперва его итоги.
                // Готовому способу без этого шага дальше нельзя.
                if self.settle(fleet, run) == Flow::Stop || self.smart.replays() {
                    flow = Flow::Stop;
                    break;
                }
                run.lost_line(&text);
                continue;
            }
            let res = match &parsed {
                PlanLine::Act(kind) if !has_ref => Res::of(kind),
                _ => None,
            };
            let Some(res) = res else {
                // Строка зависит от порядка: сперва итоги всего начатого.
                if self.settle(fleet, run) == Flow::Stop {
                    return Flow::Stop;
                }
                flow = self.step(parsed, &text, cancel, run);
                if flow == Flow::Stop {
                    break;
                }
                continue;
            };
            // Слова с экрана памятью о хозяине не становятся.
            let Some(kind) = self.owned_act(parsed, &text, run) else {
                continue;
            };
            if run.full(&kind) {
                flow = self.settle_over(fleet, &kind, &text, run);
                break;
            }
            // Занятое тем же, полный набор или вопрос, чей ответ ещё идёт: сначала завершаем начатое.
            let busy = |f: &Flight<'_>| f.res.clashes(&res) || asks(&f.req.kind, None);
            if (fleet.len() >= PARALLEL_CAP || fleet.iter().any(busy))
                && self.settle(fleet, run) == Flow::Stop
            {
                flow = Flow::Stop;
                break;
            }
            // Строку, которой нужен ответ, мозг напишет заново. А фоновое действие может сменить
            // окно: сперва смотрим на сделанное.
            if self.too_early(&kind, &text, run) || self.check_group(cancel, run) == Flow::Stop {
                flow = run.stop();
                self.settle(fleet, run);
                break;
            }
            run.count(&kind);
            let (req, decision) = self.decide_beside(kind, cancel, run);
            if decision != PolicyDecision::Allow {
                self.settle(fleet, run);
                flow = self.refuse_action(req, &text, &decision, run);
                break;
            }
            if self.launch(scope, fleet, (req, text, res), cancel, run) == Flow::Stop {
                return Flow::Stop;
            }
        }
        if run.pending.is_some() || run.more {
            lines.extend(batch);
        }
        flow
    }

    /// Номера из строки `line` на экране уже нет: мозг посмотрит ещё раз или об этом узнает хозяин.
    fn stale_ref(&self, line: &str, run: &mut Run<'_>) {
        run.events.push(TurnEvent::NotUnderstood {
            cause: NotUnderstoodCause::StaleScreen,
            word: None,
        });
        run.group.take();
        if !self.renumber(line, run) {
            run.say(reply::STALE_SCREEN);
        }
    }

    /// Начать разрешённое действие в своём потоке и поставить его в очередь итогов.
    fn launch<'s, 'e: 's>(
        &'e self,
        scope: &'s Scope<'s, 'e>,
        fleet: &mut Vec<Flight<'s>>,
        (req, text, res): (ActionRequest, Box<str>, Res),
        cancel: &'e CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        run.m.mark(
            self.exec.clock().now(),
            Stage::ActionStarted,
            &mut run.events,
        );
        let exec = &self.exec;
        let own = req.clone();
        let spawned = std::thread::Builder::new()
            .name("plan-action".into())
            .spawn_scoped(scope, move || run_one(exec, &own, cancel));
        if let Ok(handle) = spawned {
            fleet.push(Flight {
                req,
                text,
                res,
                handle,
            });
            return Flow::Go;
        }
        // Поток не создался: то же действие на этом потоке, после начатых.
        if self.settle(fleet, run) == Flow::Stop {
            return Flow::Stop;
        }
        let (outcome, detail) = run_one(exec, &req, cancel);
        run.m
            .mark(self.exec.clock().now(), Stage::ActionDone, &mut run.events);
        self.finish_action(&req, &text, outcome, detail, run)
    }

    /// Шаг сверх потолка: сперва итоги начатого. Оно само могло кончить дело: отказ, вопрос или
    /// хозяин вернулся.
    fn settle_over(
        &self,
        fleet: &mut Vec<Flight<'_>>,
        kind: &ActionKind,
        text: &str,
        run: &mut Run<'_>,
    ) -> Flow {
        match self.settle(fleet, run) {
            Flow::Go => self.over_limit(kind, text, run),
            Flow::Stop => Flow::Stop,
        }
    }

    /// Дождаться всех начатых действий и записать их итоги по порядку строк.
    pub(super) fn settle(&self, fleet: &mut Vec<Flight<'_>>, run: &mut Run<'_>) -> Flow {
        let mut flow = Flow::Go;
        for f in fleet.drain(..) {
            if self.land(f, run) == Flow::Stop {
                flow = Flow::Stop;
            }
        }
        flow
    }

    /// Итог одного начатого действия: дождаться потока и записать итог.
    fn land(&self, f: Flight<'_>, run: &mut Run<'_>) -> Flow {
        let (outcome, detail) = f.handle.join().unwrap_or((ActionOutcome::Unknown, None));
        run.m
            .mark(self.exec.clock().now(), Stage::ActionDone, &mut run.events);
        self.finish_action(&f.req, &f.text, outcome, detail, run)
    }

    /// Записать итоги уже завершённых действий с начала очереди, не ожидая остальных: речь об
    /// итоге не должна ждать, пока придёт следующая строка плана.
    fn reap(&self, fleet: &mut Vec<Flight<'_>>, run: &mut Run<'_>) -> Flow {
        while fleet.first().is_some_and(|f| f.handle.is_finished()) {
            if self.land(fleet.remove(0), run) == Flow::Stop {
                return Flow::Stop;
            }
        }
        Flow::Go
    }
}
