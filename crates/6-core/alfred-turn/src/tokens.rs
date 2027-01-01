//! Учёт токенов хода мозга: итог `TurnStats` → событие `TurnEvent::Tokens`.

use alfred_claude::TurnStats;
use alfred_domain::{Stage, TurnEvent};

/// Число токенов в `u32` без паники: лишнее срезается.
fn narrow(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Событие токенов по итогу хода; `None`, если мозг ничего не потратил.
///
/// Номер хода берётся из первого `Started` в `events` (так ход плана и его токены
/// связаны без отдельной передачи номера через слои).
#[must_use]
pub fn tokens_event(
    events: &[TurnEvent],
    stats: &TurnStats,
    speculative: bool,
) -> Option<TurnEvent> {
    let turn = events.iter().find_map(|e| match e {
        TurnEvent::Started { turn, .. } => Some(*turn),
        _ => None,
    })?;
    let all = [
        stats.input_tokens,
        stats.output_tokens,
        stats.cache_read_tokens,
        stats.cache_creation_tokens,
    ];
    if all.iter().all(|&v| v == 0) {
        return None;
    }
    Some(TurnEvent::Tokens {
        turn,
        input: narrow(stats.input_tokens),
        output: narrow(stats.output_tokens),
        cache_read: narrow(stats.cache_read_tokens),
        cache_write: narrow(stats.cache_creation_tokens),
        brain_calls: u8::try_from(stats.num_turns).unwrap_or(u8::MAX),
        speculative,
    })
}

/// Дописать токены в события хода, не ломая порядок: перед завершающими отметками
/// (`Mark{Finished}`, `Finished`), чтобы строка таймингов хода уже знала о токенах.
pub fn attach_tokens(events: &mut Vec<TurnEvent>, stats: &TurnStats, speculative: bool) {
    let Some(event) = tokens_event(events, stats, speculative) else {
        return;
    };
    let at = events
        .iter()
        .rposition(|e| {
            !matches!(
                e,
                TurnEvent::Finished { .. }
                    | TurnEvent::Mark {
                        stage: Stage::Finished,
                        ..
                    }
            )
        })
        .map_or(0, |i| i + 1);
    events.insert(at, event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::TurnId;

    fn stats() -> TurnStats {
        TurnStats {
            input_tokens: 10,
            output_tokens: 20,
            cache_read_tokens: 300,
            cache_creation_tokens: 5,
            num_turns: 2,
            ..TurnStats::default()
        }
    }

    fn turn_events() -> Vec<TurnEvent> {
        let turn = TurnId::new(4);
        vec![
            TurnEvent::Started { turn, chars: 0 },
            TurnEvent::NotUnderstood {
                cause: alfred_domain::NotUnderstoodCause::Unknown,
                word: None,
            },
            TurnEvent::Mark {
                turn,
                stage: Stage::Finished,
                at_us: 9,
            },
            TurnEvent::Finished { turn },
        ]
    }

    #[test]
    fn attaches_before_finish_marks() {
        let mut ev = turn_events();
        attach_tokens(&mut ev, &stats(), false);
        assert!(matches!(
            ev[2],
            TurnEvent::Tokens {
                input: 10,
                output: 20,
                cache_read: 300,
                cache_write: 5,
                brain_calls: 2,
                speculative: false,
                ..
            }
        ));
        assert!(matches!(ev.last(), Some(TurnEvent::Finished { .. })));
    }

    #[test]
    fn zero_usage_emits_nothing() {
        let mut ev = turn_events();
        attach_tokens(&mut ev, &TurnStats::default(), false);
        assert_eq!(ev.len(), 4);
    }

    #[test]
    fn huge_counts_saturate() {
        let s = TurnStats {
            input_tokens: u64::MAX,
            num_turns: 9999,
            ..TurnStats::default()
        };
        let e = tokens_event(&turn_events(), &s, true);
        assert!(matches!(
            e,
            Some(TurnEvent::Tokens {
                input: u32::MAX,
                brain_calls: u8::MAX,
                speculative: true,
                ..
            })
        ));
    }
}
