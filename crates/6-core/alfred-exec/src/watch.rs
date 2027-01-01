//! Секундомер: «запусти секундомер», «сколько на секундомере», «останови».
//!
//! Живёт, пока работает Альфред: на диск не пишется.

use std::time::Duration;

use alfred_domain::WatchOp;

/// Накоплено до остановки и с какого мига идёт сейчас.
#[derive(Debug, Default)]
pub(crate) struct Stopwatch {
    kept: Duration,
    since: Option<Duration>,
}

impl Stopwatch {
    /// Сделать `op` в миг `now`; ответ: сколько на секундомере. `None`: он не запущен.
    pub(crate) fn turn(&mut self, op: WatchOp, now: Duration) -> Option<Duration> {
        let going = self.since.map(|from| now.saturating_sub(from));
        let shown = self.kept + going.unwrap_or_default();
        let known = going.is_some() || !shown.is_zero();
        match op {
            WatchOp::Start => self.since = self.since.or(Some(now)),
            WatchOp::Stop => {
                *self = Self {
                    kept: shown,
                    since: None,
                }
            }
            WatchOp::Reset => {
                // Идущий начинает с нуля, стоящий остаётся стоять.
                *self = Self {
                    kept: Duration::ZERO,
                    since: going.map(|_| now),
                }
            }
            WatchOp::Read => {}
        }
        (known || op == WatchOp::Start).then_some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watch_stands_goes_on_and_starts_over() {
        let secs = Duration::from_secs;
        let mut w = Stopwatch::default();
        assert_eq!(w.turn(WatchOp::Read, secs(5)), None);
        assert_eq!(w.turn(WatchOp::Start, secs(10)), Some(secs(0)));
        assert_eq!(w.turn(WatchOp::Read, secs(40)), Some(secs(30)));
        assert_eq!(w.turn(WatchOp::Stop, secs(70)), Some(secs(60)));
        assert_eq!(w.turn(WatchOp::Read, secs(100)), Some(secs(60)));
        assert_eq!(w.turn(WatchOp::Start, secs(200)), Some(secs(60)));
        assert_eq!(w.turn(WatchOp::Reset, secs(210)), Some(secs(70)));
        assert_eq!(w.turn(WatchOp::Read, secs(215)), Some(secs(5)));
    }
}
