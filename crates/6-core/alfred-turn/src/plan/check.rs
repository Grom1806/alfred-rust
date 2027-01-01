//! Проверка шага живьём: разогрев окна, группа проверок, самопроверка.

use std::sync::{Mutex, PoisonError};

use super::rounds::WRONG;
use super::{
    ActionId, CancelToken, CheckCode, Clock, Desktop, Flow, IntentLog, Looked, MAX_FIXES, PlanLine,
    PolicyDecision, Run, TurnEngine, TurnEvent, WindowRef, fixable, parse_line, reply, run_one,
    unproven,
};
use crate::StepCheck;
use crate::smart::PageAsked;
use alfred_domain::{ActionOutcome, EndedBy, FailReason};
use alfred_exec::COVERED;

/// О чём взгляд на окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum About {
    /// Один шаг с риском. Если на всё дело сейчас и так посмотрят, отдельно его не смотрят.
    Step,
    /// Несколько шагов подряд.
    Group,
    /// Всё дело: сверяется с просьбой.
    Task,
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Поднять проверяющего заранее: один раз за план и только когда будет что и можно снять.
    pub(super) fn warm_check(&self, window: WindowRef, run: &mut Run<'_>) {
        if run.check_begun || self.check_task.is_empty() {
            return;
        }
        let Some(check) = &self.check else {
            return;
        };
        if self.exec.capture_allowed(window) {
            run.check_begun = true;
            check
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .begin(&self.check_task);
        }
    }

    /// План закончен, его снимки забыты. Дело идёт дальше (`more`): чистый проверяющий поднимается,
    /// пока мозг думает, и следующий взгляд не ждёт запуска. Не смотревший остаётся на месте.
    pub(super) fn renew_check(&self, more: bool) {
        if let Some(judge) = self.judge.as_ref().filter(|_| !more) {
            judge.lock().unwrap_or_else(PoisonError::into_inner).end();
        }
        let Some(check) = &self.check else {
            return;
        };
        let mut check = check.lock().unwrap_or_else(PoisonError::into_inner);
        let goes_on = more && !self.check_task.is_empty() && self.plain_front().is_some();
        if !goes_on || check.used() {
            check.end();
        }
        if goes_on {
            check.begin(&self.check_task);
        }
    }

    /// Один взгляд на все накопленные обратимые шаги, с теми же поправками, что и у одного. После
    /// него звучат слова, которые его ждали.
    pub(super) fn check_group(&self, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        let flow = self.look_at_group(About::Group, cancel, run);
        if flow == Flow::Go {
            run.tell_seen();
        }
        flow
    }

    /// Слова ждали взгляда на всё дело, а оно идёт дальше: взгляд на сделанное и слова сейчас.
    pub(super) fn speak_first(&self, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        if run.held.for_look() {
            self.check_group(cancel, run)
        } else {
            Flow::Go
        }
    }

    /// Перед шагом: сказать, что ждало взгляда, и не начинать его, если дело стоит на месте.
    pub(super) fn before_step(&self, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        match self.speak_first(cancel, run) {
            Flow::Go => run.no_more_steps(),
            Flow::Stop => Flow::Stop,
        }
    }

    /// Взгляд в конце плана. Если этим планом дело и кончается, он же сверяет его с просьбой;
    /// дело в несколько кругов или шагов сверяет [`Self::final_check`], и второй взгляд на его
    /// последние шаги не нужен. С непонятой командой дело ещё не кончено: сперва она вернётся
    /// мозгу.
    pub(super) fn check_last_group(&self, cancel: &CancelToken, run: &mut Run<'_>, ended: bool) {
        let over = ended && !run.more && !run.lost_command();
        if over && self.smart.replays_first() {
            self.compare_way(cancel, run);
            return;
        }
        if over && self.sees_group_later(run) {
            run.group.take();
            return;
        }
        let whole = over && run.rounds.as_ref().is_some_and(|r| r.is_first());
        let about = if whole { About::Task } else { About::Group };
        self.look_at_group(about, cancel, run);
    }

    /// Первый повтор выученного способа: запомниться могло и недоделанное, поэтому окно сверяется
    /// со всей просьбой, а не с нажатиями. Просимого нет: способ подвёл, дело берёт мозг.
    fn compare_way(&self, cancel: &CancelToken, run: &mut Run<'_>) {
        run.group.take();
        if let Some((window, action)) = run.last_in_window() {
            let steps = run.lines.join("\n");
            self.self_check(window, action, &steps, About::Task, cancel, run);
        }
    }

    fn look_at_group(&self, about: About, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        let about = if run.group.is_risky() {
            About::Step
        } else {
            about
        };
        match run.group.take() {
            Some((window, action, steps)) => {
                self.self_check(window, action, &steps, about, cancel, run)
            }
            None => Flow::Go,
        }
    }

    /// Один взгляд проверяющего; в журнал идёт только код итога.
    fn look_once(
        &self,
        check: &Mutex<Box<dyn StepCheck>>,
        (window, action): (WindowRef, ActionId),
        line: &str,
        about: About,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Looked {
        let mut check = check.lock().unwrap_or_else(PoisonError::into_inner);
        let whole = about == About::Task;
        let looked = if whole {
            if let Some(r) = run.rounds.as_mut() {
                r.verdict().compare();
            }
            // Поправка сверяется только с исполненными шагами: слова пропавших не в счёт.
            let shown = format!("{line}{}", run.lost_lines());
            check.check_task(window, &self.check_task, &shown, cancel)
        } else {
            check.check(window, &self.check_task, line, cancel)
        };
        run.events.push(TurnEvent::Checked {
            action,
            code: looked.code(),
        });
        if looked == Looked::Ok {
            run.verified();
            if whole {
                run.forgive();
            }
        }
        looked
    }

    /// Страницу мозг видел сам: ссылками на экране или целиком, когда хозяин просил прочитать.
    fn brain_looks(&self) -> bool {
        self.smart.saw_site() || self.smart.page() == Some(PageAsked::Read)
    }

    /// Посмотреть на окно шага (не на то, что случайно впереди) после недоказанного шага и исполнить не больше [`MAX_FIXES`] поправок.
    /// Окна под запретом не снимаются вовсе.
    ///
    /// Ошибка, которую поправить нельзя или поправка не помогла, возвращает дело мозгу, а когда
    /// продолжать нельзя, останавливает план, и хозяину об этом говорится.
    pub(super) fn self_check(
        &self,
        mut window: WindowRef,
        action: ActionId,
        step: &str,
        about: About,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let Some(check) = &self.check else {
            return Flow::Go;
        };
        if self.check_task.is_empty() {
            return Flow::Go;
        }
        // Поправки сверяются с исходным шагом: принятая поправка новых слов не добавляет.
        let original = step.trim();
        let mut line = original.to_owned();
        let mut action = action;
        let mut broken = false;
        for fixes in 0..=MAX_FIXES {
            if cancel.is_cancelled() {
                break;
            }
            if !self.exec.capture_allowed(window) {
                run.events.push(TurnEvent::Checked {
                    action,
                    code: CheckCode::Private,
                });
                if self.brain_looks()
                    && let Some(r) = run.rounds.as_mut()
                {
                    r.verdict().seen_by_brain();
                }
                break;
            }
            // Нажатие могло открыть меню или диалог: снимок ждёт его, а не застаёт окно без него.
            self.exec.let_show(cancel);
            let looked = self.look_once(check, (window, action), &line, about, cancel, run);
            if let Looked::Missing(lacks) = &looked {
                return self.not_all(lacks, run);
            }
            let Looked::Fix(fix) = looked else {
                broken = false;
                break;
            };
            // Рассуждение вместо поправки не доказывает ни ошибки, ни удачи. Впереди может быть
            // шаг, который не вернуть, поэтому дальше не идём и говорим, что итог не проверен;
            // если круг и так кончается, решит следующий взгляд.
            let PlanLine::Act(kind) = parse_line(&fix, self.parser.catalog()) else {
                broken = false;
                if about == About::Step {
                    break;
                }
                run.weak_step();
                if run.more {
                    break;
                }
                if !self.asks_if_done(run) {
                    run.unseen();
                }
                return run.stop_for(EndedBy::Check);
            };
            // Ошибка есть, пока следующий взгляд или руки не покажут обратное.
            broken = true;
            // Поправка действует на окно впереди: это должно быть то самое окно.
            if fixes == MAX_FIXES
                || !fixable(&kind, &fix, &self.check_task, original)
                || self.exec.desktop().foreground().ok().flatten() != Some(window)
            {
                break;
            }
            let (req, decision) = self.decide_action(kind, cancel, run);
            // Вопрос или отказ на поправку: её не делаем, план останавливается с ошибкой.
            if decision != PolicyDecision::Allow {
                break;
            }
            let (outcome, detail) = run_one(&self.exec, &req, cancel);
            action = req.id;
            // Кнопка заперта открывшимся диалогом: прежний шаг, наоборот, сработал. Судить об этом
            // будет новый взгляд, на котором диалог уже виден; сама поправка ничего не сделала.
            if matches!(&outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
                if detail == COVERED)
            {
                run.events.push(TurnEvent::Outcome { action, outcome });
                continue;
            }
            let next = unproven(&req.kind, &outcome);
            let helped = outcome.is_success();
            if self.finish_action(&req, &fix, outcome, detail, run) == Flow::Stop {
                return Flow::Stop;
            }
            // Поправка доказана руками — смотреть незачем.
            let Some(next) = next else {
                broken = !helped;
                if helped {
                    run.verified();
                }
                break;
            };
            window = next;
            // Группу смотрим снова целиком: прежние шаги и поправку.
            line = if about == About::Step {
                fix
            } else {
                format!("{line}\n{fix}")
            };
        }
        if broken && !cancel.is_cancelled() {
            run.held.take();
            // Проверяющий правит одной строкой, а мозг знает всю просьбу и другие пути.
            if !self.hand_back(WRONG, None, run) {
                // О провале сказано: «не смог проверить» к нему не добавляется, а «Готово» неверно.
                run.told();
                run.ignored += 1;
                run.say(reply::CHECK_FAILED);
            }
            return run.stop_for(EndedBy::Check);
        }
        Flow::Go
    }
}
