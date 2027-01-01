//! Печатная проба: фразы приходят строками ввода, микрофон закрыт, всё остальное как в жизни.
//!
//! Свои окна, плеер, вид и голос живут только в голосовом цикле, и без микрофона проверить их было
//! нечем. Включается только вместе с меткой проверки: `ALFRED_RUN=test` и `ALFRED_TYPED=1`. Фраза идёт
//! дорогой нажатой кнопки, поэтому «да» на вопрос Альфреда так не ответить.

use std::io::{self, BufRead};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel};
use std::time::Duration;

use alfred_run::AudioFrame;

use super::env_nonempty;

/// Кадр тишины и как часто он приходит: столько же, сколько от микрофона.
const FRAME: usize = 320;
const EVERY: Duration = Duration::from_millis(20);

/// Дольше этого строка `пауза` не ждёт, секунд.
const LONGEST: u64 = 120;

/// Печатает ли фразы проверка.
pub(super) fn is_on() -> bool {
    let is = |name, want| env_nonempty(name).is_some_and(|v| v == want);
    is("ALFRED_RUN", "test") && is("ALFRED_TYPED", "1")
}

/// Сколько ждать перед следующей фразой: `пауза 5`.
fn pause(line: &str) -> Option<Duration> {
    let wait = line.strip_prefix("пауза ")?.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(wait.min(LONGEST)))
}

/// Фразы ввода по одной. Ввод кончился или пришло «выход»: канал закрыт.
fn read(phrases: &Sender<String>) {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let line = line.trim_start_matches('\u{feff}').trim();
        if crate::is_exit(line) {
            return;
        }
        if let Some(wait) = pause(line) {
            std::thread::sleep(wait);
        } else if !line.is_empty() && phrases.send(line.to_owned()).is_err() {
            return;
        }
    }
}

/// Поток ввода. Закрытый канал значит, что пробе конец.
pub(super) fn phrases() -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || read(&tx));
    rx
}

/// Следующая фраза для цикла; `over` запоминает, что ввод кончился.
pub(super) fn next(rx: &Receiver<String>, over: &Sender<()>) -> Option<String> {
    match rx.try_recv() {
        Ok(phrase) => Some(phrase),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            let _ = over.send(());
            None
        }
    }
}

/// Слать циклу тишину вместо микрофона, пока ввод не кончился и цикл жив.
pub(super) fn keep_quiet<T>(
    frames: &SyncSender<AudioFrame>,
    worker: &std::thread::JoinHandle<T>,
    over: &Receiver<()>,
) {
    while over.try_recv().is_err() && !worker.is_finished() {
        let _ = frames.try_send(vec![0; FRAME].into());
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, pause};
    use std::time::Duration;

    #[test]
    fn only_a_pause_line_waits_and_never_for_long() {
        assert_eq!(pause("пауза 5"), Some(Duration::from_secs(5)));
        assert_eq!(pause("пауза 9999"), Some(Duration::from_secs(LONGEST)));
        assert_eq!(pause("пауза в плеере"), None);
        assert_eq!(pause("открой блокнот"), None);
    }
}
