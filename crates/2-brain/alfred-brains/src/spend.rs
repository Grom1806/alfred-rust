//! Учёт токенов чужих попыток и дочитывание прерванного хода.

use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, TurnStats};

use crate::brain::Brain;

/// Прибавляет расход `other` к `into`: токены складываются, ошибка и длительность остаются.
pub fn add_spent(into: &mut TurnStats, other: &TurnStats) {
    into.input_tokens += other.input_tokens;
    into.output_tokens += other.output_tokens;
    into.cache_read_tokens += other.cache_read_tokens;
    into.cache_creation_tokens += other.cache_creation_tokens;
}

/// Есть ли в расходе хоть один токен.
pub(crate) fn is_spent(s: &TurnStats) -> bool {
    s.input_tokens + s.output_tokens + s.cache_read_tokens + s.cache_creation_tokens > 0
}

/// Дочитывает прерванный ход до `Done` не дольше `limit`, чтобы хвост не достался следующему
/// ходу тёплой сессии. Возвращает расход, если `Done` пришёл. Мёртвый провайдер (отвечает
/// «ничего» мгновенно) не задерживает: цикл выходит сразу.
pub(crate) fn drain_until_done(b: &mut dyn Brain, limit: Duration) -> Option<TurnStats> {
    let end = Instant::now() + limit;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let t0 = Instant::now();
        match b.next_event(left.min(Duration::from_millis(50))) {
            Some(BrainEvent::Done(s)) => return Some(s),
            Some(BrainEvent::Closed) => return None,
            None if t0.elapsed() < Duration::from_millis(2) => return None,
            Some(_) | None => {}
        }
    }
}

/// Статистика из `Done` среди событий.
pub(crate) fn done_stats(evs: &[BrainEvent]) -> Option<TurnStats> {
    evs.iter().find_map(|e| match e {
        BrainEvent::Done(s) => Some(*s),
        _ => None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn spent_tokens_add_up_and_zero_is_not_spent() {
        let mut a = TurnStats {
            input_tokens: 10,
            output_tokens: 2,
            ..TurnStats::default()
        };
        let b = TurnStats {
            input_tokens: 5,
            output_tokens: 1,
            cache_read_tokens: 3,
            ..TurnStats::default()
        };
        add_spent(&mut a, &b);
        assert_eq!(
            (a.input_tokens, a.output_tokens, a.cache_read_tokens),
            (15, 3, 3)
        );
        assert!(is_spent(&a));
        assert!(!is_spent(&TurnStats::default()));
    }
}
