//! Ответы на универсальные руки: переключить, выбрать, раскрыть, записать, прочитать, прокрутить.
//!
//! Имена элементов говорит хозяин, поэтому их можно повторять в ответе. То, что прочитано из
//! программы, здесь не звучит: это чужой текст, он идёт отдельной дорогой ([`alfred_exec::Detail::Page`]).

use alfred_domain::{ActionKind, ActionOutcome, FailReason, MouseDo, Proof, Reversibility};

/// Общее для универсальных рук. `None` — итог особый для действия.
fn common(outcome: &ActionOutcome, what: &str) -> Option<String> {
    Some(match outcome {
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => format!("Не уверен, {what}: проверить не удалось."),
        // Вызов ушёл, а программа не ответила в срок: «включил» было бы неправдой.
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Dispatched => {
            crate::reply::STILL_THINKING.to_owned()
        }
        ActionOutcome::Failed(FailReason::NotRunning) => "Программа не запущена.".to_owned(),
        ActionOutcome::Failed(FailReason::Timeout) => "Программа не поменяла состояние.".to_owned(),
        ActionOutcome::Failed(FailReason::WaitingForOwner) => {
            "Программа ждёт вашего ответа.".to_owned()
        }
        _ => return None,
    })
}

fn missing(outcome: &ActionOutcome, target: &str, fallback: &str) -> String {
    match outcome {
        ActionOutcome::Ambiguous { .. } => format!("Нашёл несколько «{target}». Какой?"),
        ActionOutcome::Failed(FailReason::NotFound) => format!("Не вижу «{target}»."),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("«{target}»: {detail}.")
        }
        _ => fallback.to_owned(),
    }
}

/// Ответ действия без имени элемента: сделал, не сделал с причиной, не сделал.
fn plain(outcome: &ActionOutcome, unsure: &str, [did, refused, failed]: [&str; 3]) -> String {
    if let Some(t) = common(outcome, unsure) {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => did.to_owned(),
        // Оборвалось посередине: «не провёл» было бы неправдой.
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.starts_with(alfred_desktop::PART_DONE) =>
        {
            format!("Н{}.", &detail["н".len()..])
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("{refused}: {detail}.")
        }
        _ => failed.to_owned(),
    }
}

/// Ответ свободной мыши.
fn mouse_text(outcome: &ActionOutcome, act: MouseDo) -> String {
    // Ввод ушёл, а перемены в окне нет: наведению её и не нужно, а щелчок мог прийтись мимо.
    if matches!(outcome, ActionOutcome::Done { evidence } if evidence.proof == Proof::Dispatched) {
        let words = match act {
            MouseDo::Hover => "Навёл.",
            _ => "Нажал, но в окне ничего не изменилось.",
        };
        return words.to_owned();
    }
    let words = match act {
        MouseDo::Drag => ["Провёл.", "Мышью не провёл", "Не удалось провести мышью."],
        MouseDo::Hover => ["Навёл.", "Мышь не навёл", "Не удалось навести мышь."],
        MouseDo::Wheel(_) | MouseDo::Sideways(_) => {
            ["Пролистал.", "Не пролистал", "Не удалось пролистать."]
        }
        _ => ["Нажал.", "Не нажал", "Не вижу, куда нажать."],
    };
    plain(outcome, "сработало ли", words)
}

/// Ответ на итог. `None` — действие не из универсальных рук.
pub(crate) fn text(outcome: &ActionOutcome, kind: &ActionKind) -> Option<String> {
    Some(match kind {
        ActionKind::Toggle { target, on, .. } => {
            if let Some(t) = common(outcome, "переключилось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { .. } => match on {
                    Some(true) => format!("Включил «{}».", target.as_str()),
                    Some(false) => format!("Выключил «{}».", target.as_str()),
                    None => format!("Переключил «{}».", target.as_str()),
                },
                ActionOutcome::AlreadyDone { .. } => format!("«{}» уже так.", target.as_str()),
                _ => missing(outcome, target.as_str(), "Не удалось переключить."),
            }
        }
        ActionKind::Select { target, .. } => {
            if let Some(t) = common(outcome, "выбралось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { .. } => format!("Выбрал «{}».", target.as_str()),
                ActionOutcome::AlreadyDone { .. } => format!("«{}» уже выбрано.", target.as_str()),
                _ => missing(outcome, target.as_str(), "Не удалось выбрать."),
            }
        }
        ActionKind::Expand { target, open, .. } => {
            if let Some(t) = common(outcome, "раскрылось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { .. } if *open => format!("Раскрыл «{}».", target.as_str()),
                ActionOutcome::Done { .. } => format!("Свернул «{}».", target.as_str()),
                ActionOutcome::AlreadyDone { .. } => format!("«{}» уже так.", target.as_str()),
                _ => missing(outcome, target.as_str(), "Не удалось раскрыть."),
            }
        }
        ActionKind::SetValue { spec, .. } => {
            if let Some(t) = common(outcome, "записалось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { evidence } if evidence.proof == Proof::Typed => {
                    format!("Записал в «{}», проверить не могу.", spec.target.as_str())
                }
                ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
                    format!("Записал в «{}».", spec.target.as_str())
                }
                _ => missing(outcome, spec.target.as_str(), "Не удалось записать."),
            }
        }
        ActionKind::ReadValue { target, .. } => {
            if let Some(t) = common(outcome, "прочиталось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
                    "Прочитал.".to_owned()
                }
                _ => missing(outcome, target.as_str(), "Не удалось прочитать."),
            }
        }
        ActionKind::Scroll { .. } => {
            if let Some(t) = common(outcome, "прокрутилось ли") {
                return Some(t);
            }
            match outcome {
                ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
                    "Пролистал.".to_owned()
                }
                ActionOutcome::Failed(FailReason::LaunchFailed { .. }) => {
                    "Окно не впереди, листать нечем.".to_owned()
                }
                _ => "Не удалось пролистать.".to_owned(),
            }
        }
        ActionKind::Key { .. } => plain(
            outcome,
            "сработала ли клавиша",
            ["Нажал.", "Клавишу не нажал", "Не удалось нажать клавишу."],
        ),
        ActionKind::Drag { .. } => plain(
            outcome,
            "появилось ли",
            [
                "Провёл.",
                "Не провёл как надо",
                "Не удалось провести по листу.",
            ],
        ),
        ActionKind::Mouse { act } => mouse_text(outcome, act.act),
        _ => return None,
    })
}

/// Вопрос о согласии. `None` — действие не из универсальных рук или спрашивать нечего.
pub(crate) fn ask(kind: &ActionKind) -> Option<String> {
    let money = |k: &ActionKind| {
        if k.reversibility() == Reversibility::SpendsMoney {
            " Это трата денег."
        } else {
            ""
        }
    };
    Some(match kind {
        ActionKind::Key { key } => {
            format!("Нажать клавишу {}? Скажите «да».", key.as_str())
        }
        ActionKind::Drag { .. } => "Провести мышью по листу? Скажите «да».".to_owned(),
        ActionKind::Mouse { act } => {
            format!(
                "Нажать мышью «{}»?{} Скажите «да».",
                act.what.as_str(),
                money(kind)
            )
        }
        ActionKind::Toggle { target, .. } => {
            format!(
                "Переключить «{}»?{} Скажите «да».",
                target.as_str(),
                money(kind)
            )
        }
        ActionKind::Select { target, .. } => {
            format!(
                "Выбрать «{}»?{} Скажите «да».",
                target.as_str(),
                money(kind)
            )
        }
        ActionKind::SetValue { spec, .. } => {
            format!(
                "Записать значение в «{}»? Скажите «да».",
                spec.target.as_str()
            )
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::{Evidence, Target, ValueSpec, WindowRef, WindowState};

    fn t(s: &str) -> Target {
        Target::new(s)
    }

    fn evidence() -> Evidence {
        Evidence {
            window: WindowRef::NONE,
            observed: WindowState::gone(
                alfred_domain::AppId::new("chrome").unwrap_or_else(|| unreachable!()),
            ),
            proof: Proof::StateRead,
        }
    }

    fn done() -> ActionOutcome {
        ActionOutcome::Done {
            evidence: evidence(),
        }
    }

    #[test]
    fn toggle_says_what_state_it_reached() {
        let k = |on| ActionKind::Toggle {
            app: None,
            target: t("Звук"),
            on,
        };
        assert_eq!(
            text(&done(), &k(Some(true))).as_deref(),
            Some("Включил «Звук».")
        );
        assert_eq!(
            text(&done(), &k(Some(false))).as_deref(),
            Some("Выключил «Звук».")
        );
        assert_eq!(
            text(&done(), &k(None)).as_deref(),
            Some("Переключил «Звук».")
        );
        let already = ActionOutcome::AlreadyDone {
            evidence: evidence(),
        };
        assert_eq!(
            text(&already, &k(Some(true))).as_deref(),
            Some("«Звук» уже так.")
        );
    }

    #[test]
    fn failures_are_honest_and_never_say_done() {
        let k = ActionKind::Select {
            app: None,
            target: t("Почта"),
        };
        let nf = ActionOutcome::Failed(FailReason::NotFound);
        assert_eq!(text(&nf, &k).as_deref(), Some("Не вижу «Почта»."));
        let amb = ActionOutcome::Ambiguous { candidates: 3 };
        assert!(text(&amb, &k).is_some_and(|s| s.contains("несколько")));
        let mut sent = evidence();
        sent.proof = Proof::Dispatched;
        let sent = ActionOutcome::Done { evidence: sent };
        assert!(text(&sent, &k).is_some_and(|s| !s.contains("Выбрал")));
        let slow = ActionOutcome::Failed(FailReason::Timeout);
        assert_eq!(
            text(&slow, &k).as_deref(),
            Some("Программа не поменяла состояние.")
        );
        assert!(text(&ActionOutcome::Unknown, &k).is_some_and(|s| s.starts_with("Не уверен")));
    }

    #[test]
    fn read_value_never_speaks_the_content() {
        let k = ActionKind::ReadValue {
            app: None,
            target: t("Статус"),
        };
        assert_eq!(text(&done(), &k).as_deref(), Some("Прочитал."));
    }

    #[test]
    fn ask_only_for_changes_and_mentions_money() {
        let pay = ActionKind::Toggle {
            app: None,
            target: t("Оплатить подписку"),
            on: None,
        };
        assert!(ask(&pay).is_some_and(|s| s.contains("трата денег")));
        let set = ActionKind::SetValue {
            app: None,
            spec: Box::new(ValueSpec {
                target: t("Поиск"),
                text: t("секрет"),
            }),
        };
        let q = ask(&set).unwrap_or_default();
        assert!(q.contains("Поиск") && !q.contains("секрет"), "{q}");
        assert!(
            ask(&ActionKind::ReadValue {
                app: None,
                target: t("x")
            })
            .is_none()
        );
    }

    #[test]
    fn other_kinds_are_not_ours() {
        assert!(text(&done(), &ActionKind::ReadPage).is_none());
    }
}
