//! Значки программ: по адресу от Альфреда получается картинка, из которой можно лепить.
//!
//! Достаёт их материя, а не сам Альфред. Значок Windows рисует чужим кодом, который живёт в
//! оболочке, и если он упадёт, то вместе с лицом: его Альфред поднимет снова, а сам и не заметит.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::Builder;
use std::time::Duration;

use crate::shape::Relief;

/// Дольше значка не ждут: дело уже идёт, и сцена начнётся без него.
const PATIENCE: Duration = Duration::from_millis(300);
/// Столько значков помнится: вокруг стольких программ идёт обычный разговор.
const MOST: usize = 12;

/// Достать значок. Зовётся в своём потоке и может зависнуть.
type Fetch = fn(&str) -> Option<Relief>;

pub(super) struct Icons {
    fetch: Fetch,
    kept: Arc<Mutex<Kept>>,
}

/// Значки, которые уже доставали.
#[derive(Default)]
struct Kept {
    /// Программы без значка тоже помнятся, чтобы не искать его снова.
    known: VecDeque<(Box<str>, Option<Arc<Relief>>)>,
    /// Один значок ещё достают. Второго потока до тех пор не будет: зависшая оболочка собрала бы их
    /// десяток.
    is_busy: bool,
}

impl Default for Icons {
    fn default() -> Self {
        Self::new(fetch)
    }
}

#[cfg(windows)]
fn fetch(from: &str) -> Option<Relief> {
    let (size, pixels) = crate::sys::icon(from)?;
    Relief::new(size, &pixels)
}

/// Оболочки Windows здесь нет, и значков тоже.
#[cfg(not(windows))]
fn fetch(_: &str) -> Option<Relief> {
    None
}

impl Icons {
    pub(super) fn new(fetch: Fetch) -> Self {
        Self {
            fetch,
            kept: Arc::default(),
        }
    }

    /// Значок по этому адресу. `None`: его нет или он не успел. Опоздавший останется на следующий
    /// раз.
    pub(super) fn get(&self, from: &str) -> Option<Arc<Relief>> {
        let mut kept = open(&self.kept);
        if let Some((_, icon)) = kept.known.iter().find(|(known, _)| **known == *from) {
            return icon.clone();
        }
        if kept.is_busy {
            return None;
        }
        let (fetch, own, from) = (self.fetch, Arc::clone(&self.kept), Box::from(from));
        let (tell, told) = mpsc::channel();
        let work = move || {
            let icon = fetch(&from).map(Arc::new);
            let mut kept = open(&own);
            kept.is_busy = false;
            if kept.known.len() == MOST {
                kept.known.pop_front();
            }
            kept.known.push_back((from, icon.clone()));
            drop(kept);
            // Там могли уже не дождаться.
            let _ = tell.send(icon);
        };
        kept.is_busy = Builder::new().name("icon".into()).spawn(work).is_ok();
        drop(kept);
        told.recv_timeout(PATIENCE).ok().flatten()
    }
}

/// Под этими замками только перекладывают готовое: прерванное посередине ничего не портит.
fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow(from: &str) -> Option<Relief> {
        if from == "медленная" {
            std::thread::sleep(PATIENCE * 2);
        }
        (from != "без значка").then(|| Relief::new([8, 8], &[[200, 40, 30, 255]; 64]))?
    }

    /// Зависшая оболочка не держит показ и не копит потоки, а опоздавший значок не пропадает.
    #[test]
    fn a_late_icon_is_kept_for_the_next_time() {
        let icons = Icons::new(slow);
        assert!(icons.get("обычная").is_some() && icons.get("без значка").is_none());
        assert!(icons.get("медленная").is_none());
        assert!(icons.get("другая").is_none(), "первый поток ещё занят");
        assert!(icons.get("обычная").is_some(), "готовый виден и тогда");
        std::thread::sleep(PATIENCE * 2);
        assert!(icons.get("медленная").is_some() && icons.get("другая").is_some());
    }
}
