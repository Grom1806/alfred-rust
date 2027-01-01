//! Работа нескольких потоков над одним списком, которую можно бросить на полпути.

use std::num::NonZero;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

/// Лепка идёт рядом с живой картинкой, поэтому все ядра она не занимает.
const MOST: usize = 4;

/// Отмена заказа. Хозяин попросил другое: прежнее бросается на ближайшем куске, а не доделывается.
#[derive(Clone, Debug, Default)]
pub struct Halt(Arc<AtomicBool>);

impl Halt {
    /// Бросить.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Уже бросили.
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Сделать `work` над каждым куском и сложить ответы в прежнем порядке. Свободный поток берёт
/// следующий кусок сам, поэтому тяжёлые и лёгкие куски можно не взвешивать заранее. `None`: заказ
/// бросили, и ответов нет.
pub(super) fn share<T: Sync, R: Send>(
    halt: &Halt,
    jobs: &[T],
    work: impl Fn(&T) -> R + Sync,
) -> Option<Vec<R>> {
    let next = AtomicUsize::new(0);
    let hand = || {
        let mut done = Vec::new();
        while !halt.is_set() {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(number) else {
                break;
            };
            done.push((number, work(job)));
        }
        done
    };
    let hands = thread::available_parallelism()
        .map_or(1, NonZero::get)
        .min(MOST)
        .min(jobs.len());
    let mut done = thread::scope(|scope| {
        let helpers: Vec<_> = (1..hands).map(|_| scope.spawn(hand)).collect();
        let mut done = hand();
        for helper in helpers {
            match helper.join() {
                Ok(more) => done.extend(more),
                Err(fault) => std::panic::resume_unwind(fault),
            }
        }
        done
    });
    if done.len() < jobs.len() {
        return None;
    }
    done.sort_unstable_by_key(|(number, _)| *number);
    Some(done.into_iter().map(|(_, answer)| answer).collect())
}
