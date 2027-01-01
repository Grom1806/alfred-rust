//! Клавиша вызова: занять её и сказать хозяину, если не вышло.

use std::sync::mpsc::channel;

use super::env_nonempty;
use crate::speech::voice::VoiceOpts;

/// Клавиша вызова по умолчанию.
const CALL_KEY: &str = "Ctrl+Alt+A";

/// Занять клавишу вызова. Не вышло: сказать хозяину почему, голос работает и без неё.
pub(super) fn call_key(
    opts: &VoiceOpts,
    say: &crate::commands::tasks::Deliver,
) -> Option<std::sync::mpsc::Receiver<()>> {
    let name = opts
        .call_key
        .clone()
        .or_else(|| env_nonempty("ALFRED_CALL_KEY"))
        .unwrap_or_else(|| CALL_KEY.to_owned());
    if name.eq_ignore_ascii_case("off") {
        return None;
    }
    let (tx, rx) = channel();
    let why = match alfred_windows::listen_call_key(&name, move || tx.send(()).is_ok()) {
        Ok(()) => {
            eprintln!("клавиша вызова: {name}");
            return Some(rx);
        }
        Err(alfred_windows::CallKeyError::Busy) => "занята другой программой",
        Err(alfred_windows::CallKeyError::Unfit) => {
            "не подходит, нужны две из Ctrl, Alt, Shift и буква или одна из F13–F24"
        }
        Err(alfred_windows::CallKeyError::Refused) => "не принята системой",
    };
    eprintln!("клавиша вызова {name}: {why}; другая задаётся через --call-key");
    say(&format!("Клавиша вызова {name} {why}."));
    None
}
