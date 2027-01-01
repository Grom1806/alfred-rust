//! Счёт без модели: ответ считает код, а в калькуляторе его ещё и набирает и сверяет.

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, AppId, Origin, PlanKey, Target, TurnEvent};
use alfred_exec::{CancelToken, Clock, IntentLog};

use super::{Chain, Marker, TurnEngine};

const CALCULATOR: &str = "calculator";
/// Строка итога в калькуляторе Windows.
const RESULT: &str = "CalculatorResults";

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// «Посчитай 125 на 8»: ответ считает код, без модели. Если впереди калькулятор или просили
    /// считать в нём, счёт ещё и набирается там. `true` — фраза обработана.
    pub(super) fn say_sum(
        &mut self,
        (index, phrase): (usize, &str),
        origin: Origin,
        cancel: &CancelToken,
        events: &mut Vec<TurnEvent>,
        m: Marker,
        run: &mut Chain,
    ) -> bool {
        let Some(mut sum) = alfred_intent::sum(phrase).filter(|_| Self::is_owner(origin)) else {
            return false;
        };
        let ready = self.calculator_in_front();
        // «Открой калькулятор и посчитай»: окно уже есть, но вперёд могло ещё не выйти.
        let opened = index > 0 && sum.keys.is_some() && opened_calculator(events);
        sum.in_calculator |= opened;
        // «Открой … и посчитай»: считать просили там. Без калькулятора впереди решает мозг.
        if index > 0 && !sum.in_calculator && (!ready || sum.keys.is_none()) {
            return false;
        }
        let said = run.text.len();
        let from = events.len();
        let mut step = index;
        if sum.in_calculator && !ready {
            // Уже открытый калькулятор «открой» не поднимает, для этого второй шаг.
            for open in [true, false] {
                if open && opened {
                    continue;
                }
                if self.calculator_in_front() || !went_well(&events[from..]) {
                    break;
                }
                let Some(app) = AppId::new(CALCULATOR) else {
                    break;
                };
                let kind = if open {
                    ActionKind::OpenApp { app }
                } else {
                    ActionKind::FocusApp { app }
                };
                if self.run_clause(step, kind, true, origin, cancel, events, m, run) {
                    run.tail = Some(phrase.to_owned());
                    return true;
                }
                step += 1;
            }
            // Окно появляется раньше кнопок: до них нажатия пропали бы.
            if self.calculator_in_front() {
                self.exec.shown_by_id(RESULT, |_| true);
            }
        }
        let keys = sum.keys.as_deref().filter(|_| self.calculator_in_front());
        let agrees = |name: &str| sum.agrees(name);
        let mut shown = None;
        // Только что открытый калькулятор может пропустить первые нажатия: набор с Esc
        // повторяется один раз.
        for _ in 0..2 {
            let Some(keys) = keys.filter(|_| went_well(&events[from..])) else {
                break;
            };
            // Esc убирает то, что в калькуляторе уже набрано.
            let clear = PlanKey::new("escape").map(|key| ActionKind::Key { key });
            for kind in clear.into_iter().chain([ActionKind::TypeText {
                text: Target::new(keys),
            }]) {
                // Esc не прошёл: цифры легли бы поверх набранного раньше.
                if !went_well(&events[from..]) {
                    break;
                }
                if self.run_clause(step, kind, false, origin, cancel, events, m, run) {
                    return true;
                }
                step += 1;
            }
            if !went_well(&events[from..]) {
                break;
            }
            let name = self
                .exec
                .shown_by_id(RESULT, |name| agrees(name) == Some(true));
            shown = Some(name.as_deref().and_then(agrees));
            if shown != Some(Some(false)) || !self.calculator_in_front() {
                break;
            }
        }
        // О нажатых клавишах говорить незачем, о неудаче надо.
        if went_well(&events[from..]) {
            run.text.truncate(said);
        } else {
            shown = None;
        }
        if let Some(shown) = shown {
            match shown {
                Some(false) => run.say("Калькулятор показал другое, вот мой счёт:"),
                None if sum.in_calculator => {
                    run.say("Набрал в калькуляторе, но итог там не прочитал, вот мой счёт:");
                }
                Some(true) | None => {}
            }
        } else if sum.in_calculator && went_well(&events[from..]) {
            run.say("Калькулятор не вышел вперёд, посчитал сам:");
        }
        run.say(&format!("{}.", sum.answer));
        true
    }

    fn calculator_in_front(&self) -> bool {
        self.exec
            .foreground_app()
            .is_some_and(|a| a.as_str() == CALCULATOR)
    }
}

/// Последним в этой фразе открывали калькулятор, и он открылся.
fn opened_calculator(events: &[TurnEvent]) -> bool {
    let last = events.iter().rposition(|e| {
        matches!(e, TurnEvent::Intent { kind: ActionKind::OpenApp { app } | ActionKind::FocusApp { app }, .. }
            if app.as_str() == CALCULATOR)
    });
    last.is_some_and(|at| {
        let after = &events[at + 1..];
        went_well(after) && !after.iter().any(|e| matches!(e, TurnEvent::Intent { .. }))
    })
}

/// Все ли исполненные шаги вышли.
fn went_well(events: &[TurnEvent]) -> bool {
    events.iter().all(|e| match e {
        TurnEvent::Outcome { outcome, .. } => outcome.is_success(),
        _ => true,
    })
}
