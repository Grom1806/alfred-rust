//! Ответ мозга до последнего слова или до предела ожидания.

use std::time::{Duration, Instant};

use alfred_brains::Brain;
use alfred_claude::BrainEvent;

/// Шаг ожидания: с ним замечается «стоп» хозяина.
const STEP: Duration = Duration::from_millis(250);

/// Сколько ждать ответа.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wait {
    /// Весь ответ.
    pub(super) whole: Duration,
    /// Молчание: до первого слова и между словами.
    pub(super) quiet: Duration,
}

/// Дослушать начатый ход мозга. `None`: остановили, не дождались или ход сорвался.
/// `on_first` зовётся один раз, с первым словом.
pub(super) fn listen(
    brain: &mut dyn Brain,
    wait: Wait,
    cancel: &dyn Fn() -> bool,
    on_first: impl FnOnce(),
    on_chunk: &mut dyn FnMut(&str),
) -> Option<String> {
    let started = Instant::now();
    let mut spoke = started;
    let mut on_first = Some(on_first);
    let (mut blocks, mut deltas) = (String::new(), String::new());
    let whole = loop {
        if cancel() || started.elapsed() > wait.whole || spoke.elapsed() > wait.quiet {
            break false;
        }
        let event = brain.next_event(STEP);
        if matches!(event, Some(BrainEvent::Text(_) | BrainEvent::TextDelta(_))) {
            spoke = Instant::now();
            if let Some(first) = on_first.take() {
                first();
            }
        }
        match event {
            Some(BrainEvent::Text(t)) => {
                // Куски уже отданы по мере прихода; целый блок нужен, только если их не было.
                if deltas.is_empty() {
                    on_chunk(&t);
                }
                blocks.push_str(&t);
            }
            Some(BrainEvent::TextDelta(d)) => {
                on_chunk(&d);
                deltas.push_str(&d);
            }
            // Связь оборвалась, и мозг начал заново другими словами: сделанное по прежним
            // куском второй раз не делается.
            Some(BrainEvent::Anew) => break false,
            Some(BrainEvent::Done(stats)) => break !stats.is_error,
            Some(BrainEvent::Closed) => break true,
            _ => {}
        }
    };
    if !whole {
        brain.interrupt();
        return None;
    }
    brain.release();
    let text = if blocks.is_empty() { deltas } else { blocks };
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_brains::fake::{Script, ScriptedBrain};
    use alfred_brains::{BrainRequest, Trust};
    use alfred_claude::TurnStats;

    fn heard(script: Script, quiet: u64) -> (Option<String>, usize) {
        let (mut brain, probe) = ScriptedBrain::fixed("мозг", Trust::Subscription, script);
        brain
            .start(&BrainRequest::new("s", "u"))
            .expect("подделка запускается");
        let wait = Wait {
            whole: Duration::from_secs(10),
            quiet: Duration::from_millis(quiet),
        };
        let reply = listen(&mut brain, wait, &|| false, || {}, &mut |_| {});
        (reply, probe.interrupts())
    }

    #[test]
    fn a_silent_brain_is_not_waited_for_and_a_writing_one_is_heard_out() {
        let word = |ms: u64, text: &str| {
            (
                Duration::from_millis(ms),
                BrainEvent::TextDelta(text.to_owned()),
            )
        };
        let done = |ms: u64| {
            (
                Duration::from_millis(ms),
                BrainEvent::Done(TurnStats::default()),
            )
        };
        // Пишет дольше предела молчания, но не молчит.
        let writes = vec![
            word(300, "a"),
            word(600, "b"),
            word(900, "c"),
            word(1200, "d"),
            done(1210),
        ];
        assert_eq!(heard(writes, 700), (Some("abcd".to_owned()), 0));
        // Первое слово опоздало, и слово после долгого молчания тоже.
        assert_eq!(heard(vec![word(3000, "a"), done(3010)], 700), (None, 1));
        let stalls = vec![word(100, "a"), word(3000, "b"), done(3010)];
        assert_eq!(heard(stalls, 700), (None, 1));
    }
}
