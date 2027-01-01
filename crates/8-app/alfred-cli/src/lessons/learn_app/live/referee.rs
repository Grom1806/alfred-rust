//! Мозги, которые смотрят на снимки: второй судья и наставник. На каждый вопрос новый разговор по
//! подписке; снимки только своего учебного окна и нигде не хранятся.

use std::time::{Duration, Instant};

use alfred_brains::{ClaudeCli, ClaudeCliConfig};
use alfred_claude::{BrainError, BrainEvent, CliSession};
use alfred_lessons::tasks::{MENTOR_SYSTEM, REFEREE_SYSTEM};

use crate::lessons::working::stopped;
use crate::mind::config::Backend;

/// Дольше этого ответа не ждём.
const WAIT: Duration = Duration::from_secs(90);

/// Есть ли кому судить: картинку видит только этот мозг.
pub(super) fn available(order: &[Backend]) -> bool {
    order.contains(&Backend::Claude)
}

/// Спросить судью.
pub(in super::super) fn ask(text: &str, shots: &[&[u8]]) -> Option<String> {
    talk(REFEREE_SYSTEM, text, shots)
}

/// Спросить наставника.
pub(super) fn advise(text: &str, shots: &[&[u8]]) -> Option<String> {
    talk(MENTOR_SYSTEM, text, shots)
}

/// Один вопрос. `None`: не ответил, лимит или вернулся хозяин.
fn talk(system: &str, text: &str, shots: &[&[u8]]) -> Option<String> {
    let config = ClaudeCli::new(ClaudeCliConfig {
        brief: true,
        ..ClaudeCliConfig::default()
    })
    .cli_config(system);
    let mut session = CliSession::spawn(&config).ok()?;
    session.send_jpegs(text, shots).ok()?;
    let until = Instant::now() + WAIT;
    let mut reply = String::new();
    while Instant::now() < until && !stopped() {
        match session.recv_timeout(Duration::from_millis(100)) {
            Ok(BrainEvent::Text(t)) => reply.push_str(&t),
            Ok(BrainEvent::Done(s)) if !s.is_error => {
                eprintln!("(судья урока{})", crate::setup::tokens::asked(&s));
                return (!reply.trim().is_empty()).then_some(reply);
            }
            Ok(BrainEvent::Done(_) | BrainEvent::Closed) => return None,
            Ok(_) | Err(BrainError::Timeout) => {}
            Err(_) => return None,
        }
    }
    None
}
