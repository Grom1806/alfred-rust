//! Компактная строка таймингов хода для `--events`.

use std::fmt::Write as _;

use alfred_domain::{Stage, TurnEvent};

/// Время словами: до миллисекунды в микросекундах, дальше в миллисекундах.
fn push_us(out: &mut String, us: u64) {
    // `write!` в `String` не даёт ошибки.
    let _ = if us < 1000 {
        write!(out, "{us}мкс")
    } else {
        write!(out, "{}мс", us / 1000)
    };
}

fn push_part(out: &mut String, label: &str, us: u64) {
    if !out.is_empty() {
        out.push_str(" · ");
    }
    out.push_str(label);
    out.push(' ');
    push_us(out, us);
}

/// Круги мозга одного дела: сколько его ждали и кто отвечал.
fn push_rounds(out: &mut String, events: &[TurnEvent]) {
    let (mut rounds, mut waited, mut who) = (Vec::new(), 0_u64, None);
    let mut read = super::tokens::Read::default();
    for e in events {
        read.observe(e);
        if let TurnEvent::Round {
            first_ms,
            wait_ms,
            ms,
            model,
            ..
        } = e
        {
            let first = first_ms.map_or_else(|| "-".to_owned(), |ms| ms.to_string());
            rounds.push(format!("{first}/{wait_ms}/{ms}"));
            waited += u64::from(*wait_ms);
            who = Some(model);
        }
    }
    let Some(who) = who else {
        return;
    };
    push_part(out, "ждали мозг", waited * 1000);
    let _ = write!(
        out,
        " · кругов {} (слово/ждали/весь, мс: {}) · {who}{}",
        rounds.len(),
        rounds.join(", "),
        read.suffix()
    );
}

/// Одна строка таймингов по отметкам хода; `None`, если отметок нет.
///
/// «action» — сумма отрезков «начато → готово» (в плане действий может быть несколько). У дела из
/// нескольких кругов всё считается от его начала, а «всего» это последний круг вместе с прежними.
pub(crate) fn format_timing(events: &[TurnEvent]) -> Option<String> {
    let mut parsed = None;
    let mut policy = None;
    let mut total = None;
    let mut action: Option<u64> = None;
    let mut started = None;
    let mut screen = None;
    let mut skill = None;
    let mut first_token = None;
    let mut first_line = None;
    let mut first_action = None;
    // Начало круга, к которому относятся отметки.
    let mut round = 0;
    for e in events {
        let (stage, at_us) = match e {
            // Длительность, а не отметка: сколько собирался экран до этого круга.
            TurnEvent::Mark {
                stage: Stage::ScreenBuilt,
                at_us,
                ..
            } => {
                screen = screen.or(Some(*at_us));
                continue;
            }
            TurnEvent::Mark { stage, at_us, .. } => (stage, &(round + at_us)),
            TurnEvent::Round { at_ms, .. } => {
                round = u64::from(*at_ms) * 1000;
                continue;
            }
            _ => continue,
        };
        match stage {
            Stage::SkillLookup => skill = skill.or(Some(*at_us)),
            Stage::Parsed => parsed = parsed.or(Some(*at_us)),
            Stage::PolicyDecided => policy = policy.or(Some(*at_us)),
            Stage::BrainFirstToken => first_token = first_token.or(Some(*at_us)),
            Stage::PlanLine => first_line = first_line.or(Some(*at_us)),
            Stage::ActionStarted => {
                first_action = first_action.or(Some(*at_us));
                started = Some(*at_us);
            }
            Stage::ActionDone => {
                if let Some(s) = started.take() {
                    action = Some(action.unwrap_or(0).saturating_add(at_us.saturating_sub(s)));
                }
            }
            Stage::Finished => total = Some(*at_us),
            _ => {}
        }
    }
    let total = total?;
    // Стадии мозга показываются только у хода, где мозг отвечал.
    if first_token.is_none() {
        first_line = None;
        first_action = None;
    }
    let mut out = String::with_capacity(64);
    for (label, v) in [
        ("экран", screen),
        ("навык", skill),
        ("parsed", parsed),
        ("policy", policy),
        ("токен", first_token),
        ("строка", first_line),
        ("1-е действие", first_action),
        ("action", action),
    ] {
        if let Some(v) = v {
            push_part(&mut out, label, v);
        }
    }
    push_part(&mut out, "всего", total);
    push_rounds(&mut out, events);
    out.push_str(&crate::setup::tokens::timing_suffix(events));
    out.insert_str(0, "тайминг: ");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::TurnId;

    fn mark(stage: Stage, at_us: u64) -> TurnEvent {
        TurnEvent::Mark {
            turn: TurnId::new(1),
            stage,
            at_us,
        }
    }

    #[test]
    fn formats_full_turn() {
        let ev = [
            mark(Stage::Heard, 0),
            mark(Stage::Parsed, 12),
            mark(Stage::PolicyDecided, 15),
            mark(Stage::ActionStarted, 20),
            mark(Stage::ActionDone, 140_020),
            mark(Stage::Finished, 141_000),
        ];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some("тайминг: parsed 12мкс · policy 15мкс · action 140мс · всего 141мс")
        );
    }

    #[test]
    fn screen_and_skill_lookup_are_shown() {
        let ev = [
            mark(Stage::ScreenBuilt, 2400),
            mark(Stage::SkillLookup, 80),
            mark(Stage::Finished, 9000),
        ];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some("тайминг: экран 2мс · навык 80мкс · всего 9мс")
        );
    }

    #[test]
    fn brain_stages_are_shown_only_when_the_brain_answered() {
        let ev = [
            mark(Stage::BrainFirstToken, 410_000),
            mark(Stage::PlanLine, 412_000),
            mark(Stage::ActionStarted, 413_000),
            mark(Stage::ActionDone, 450_000),
            mark(Stage::Finished, 460_000),
        ];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some(
                "тайминг: токен 410мс · строка 412мс · 1-е действие 413мс · action 37мс · всего 460мс"
            )
        );
    }

    /// Дело из двух кругов: «всего» это всё дело, а не последний круг.
    #[test]
    fn a_deed_of_two_rounds_is_counted_whole() {
        let round = |n, at_ms, first_ms, wait_ms, ms| TurnEvent::Round {
            n,
            at_ms,
            first_ms: Some(first_ms),
            wait_ms,
            ms,
            context: 9000,
            cached: 8000,
            stored: 1000,
            letters: 60,
            model: "opus, CLI 2".into(),
        };
        let ev = [
            round(1, 100, 1400, 1900, 2500),
            mark(Stage::ScreenBuilt, 95_000),
            mark(Stage::BrainFirstToken, 1_400_000),
            mark(Stage::Finished, 2_500_000),
            round(2, 3000, 1200, 1300, 2000),
            mark(Stage::BrainFirstToken, 1_200_000),
            mark(Stage::ActionStarted, 1_300_000),
            mark(Stage::ActionDone, 1_900_000),
            mark(Stage::Finished, 2_000_000),
        ];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some(
                "тайминг: экран 95мс · токен 1500мс · 1-е действие 4300мс · action 600мс · всего 5000мс · \
ждали мозг 3200мс · кругов 2 (слово/ждали/весь, мс: 1400/1900/2500, 1200/1300/2000) · opus, CLI 2 · прочитал 18 000 (из кэша 16 000, запись в кэш 2 000), \
ответ 120 знаков"
            )
        );
    }

    #[test]
    fn short_turn_without_action() {
        let ev = [mark(Stage::Parsed, 3), mark(Stage::Finished, 4)];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some("тайминг: parsed 3мкс · всего 4мкс")
        );
    }

    #[test]
    fn tokens_suffix_on_timing_line() {
        let ev = [
            mark(Stage::Parsed, 3),
            TurnEvent::Tokens {
                turn: TurnId::new(1),
                input: 1000,
                output: 234,
                cache_read: 18_000,
                cache_write: 0,
                brain_calls: 1,
                speculative: false,
            },
            mark(Stage::Finished, 4),
        ];
        assert_eq!(
            format_timing(&ev).as_deref(),
            Some("тайминг: parsed 3мкс · всего 4мкс · токены 1 234 (+кэш 18 000)")
        );
    }

    #[test]
    fn no_marks_no_line() {
        assert_eq!(
            format_timing(&[TurnEvent::NotUnderstood {
                cause: alfred_domain::NotUnderstoodCause::Unknown,
                word: None
            }]),
            None
        );
        assert_eq!(format_timing(&[mark(Stage::Heard, 0)]), None);
    }
}
