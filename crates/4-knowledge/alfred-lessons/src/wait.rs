//! Ожидание готовности вместо пауз: спрашиваем часто и идём дальше, как только перестало меняться.

use std::thread::sleep;
use std::time::{Duration, Instant};

/// Как часто спрашивать.
pub const POLL: Duration = Duration::from_millis(40);

/// Опрашивать `sample` каждые `poll`, пока соседние ответы не совпадают дольше `quiet` (ноль —
/// достаточно двух подряд), но не дольше `ceiling`. Отдаёт последний ответ.
pub fn steady<T>(
    quiet: Duration,
    ceiling: Duration,
    poll: Duration,
    mut sample: impl FnMut() -> T,
    same: impl Fn(&T, &T) -> bool,
) -> T {
    let began = Instant::now();
    sleep(poll);
    let mut last = sample();
    let mut since = Instant::now();
    while began.elapsed() < ceiling {
        sleep(poll);
        let now = sample();
        let still = same(&last, &now);
        last = now;
        if !still {
            since = Instant::now();
        } else if since.elapsed() >= quiet {
            break;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_on_two_equal_answers_and_at_the_ceiling() {
        let mut n = 0;
        let got = steady(
            Duration::ZERO,
            Duration::from_secs(5),
            Duration::ZERO,
            || {
                n += 1;
                n.min(3)
            },
            |a, b| a == b,
        );
        assert_eq!((got, n), (3, 4));
        let mut n = 0;
        let ceiling = Duration::from_millis(20);
        let began = Instant::now();
        steady(
            Duration::ZERO,
            ceiling,
            Duration::from_millis(1),
            || {
                n += 1;
                n
            },
            |a, b| a == b,
        );
        assert!(began.elapsed() >= ceiling);
    }
}
