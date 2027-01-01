//! `alfred --telegram`: ходы приходят из Телеграма, ответы уходят туда же.
//!
//! Токен читается самой программой: переменная `ALFRED_TG_TOKEN`, иначе ключ `telegram` старого
//! Альфреда в Диспетчере учётных данных. Печатается только источник, значение никогда.

use std::cell::RefCell;
use std::io::{self, Write};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use alfred_telegram::pairing::new_code;
use alfred_telegram::{Api, Bridge, ChatStore, Https, Pairing, Token, TokenSource, Transport};

use crate::commands::repl::{self, Opts};

/// Токен и его источник: сначала окружение, потом хранилище старого Альфреда.
fn find_token(env: Option<String>) -> Option<(String, TokenSource)> {
    if let Some(v) = env.filter(|v| !v.trim().is_empty()) {
        return Some((v, TokenSource::Env));
    }
    #[cfg(windows)]
    if let Ok(Some(secret)) = alfred_windows::old_alfred_key("telegram") {
        return Some((secret.expose().to_owned(), TokenSource::OldAlfredKeyring));
    }
    None
}

/// Общий буфер: сюда пишет ход, отсюда читает мост.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Фразы из Телеграма. Ответ прошлого хода уходит хозяину перед ожиданием следующей фразы.
struct Inbox<T: Transport> {
    bridge: Bridge<T>,
    out: Shared,
    awaiting_reply: bool,
}

impl<T: Transport> Iterator for Inbox<T> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        loop {
            if self.awaiting_reply {
                self.awaiting_reply = false;
                let text = std::mem::take(&mut *self.out.0.borrow_mut());
                let text = String::from_utf8_lossy(&text);
                self.bridge.send(if text.trim().is_empty() {
                    "Готово."
                } else {
                    &text
                });
            }
            let line = self.bridge.recv()?;
            // Слово «выход» гасит текстовый режим на ПК; из Телеграма им нельзя выключить Альфреда.
            if line.trim().eq_ignore_ascii_case("выход") {
                self.bridge
                    .send("Выключить мост можно только на компьютере.");
                continue;
            }
            self.awaiting_reply = true;
            return Some(line);
        }
    }
}

/// Запуск моста.
pub(crate) fn run(opts: &Opts) -> ExitCode {
    let Some((raw, source)) = find_token(std::env::var("ALFRED_TG_TOKEN").ok()) else {
        eprintln!(
            "телеграм: токена нет (нужна переменная ALFRED_TG_TOKEN или ключ telegram старого Альфреда)"
        );
        return ExitCode::FAILURE;
    };
    let token = Token::new(&raw);
    drop(raw);
    let Ok(token) = token else {
        eprintln!(
            "телеграм: токен из источника «{}» не похож на токен бота",
            source.label()
        );
        return ExitCode::FAILURE;
    };
    eprintln!("телеграм: токен взят из: {}", source.label());
    let Some(data) = crate::setup::data::process_data_dir() else {
        eprintln!("телеграм: нет папки данных, привязку некуда сохранить");
        return ExitCode::FAILURE;
    };
    let store = ChatStore::in_dir(&data);
    let pairing = store
        .load()
        .map_or_else(|| Pairing::waiting(&new_code()), Pairing::bound);
    let bridge = Bridge::new(
        Api::new(Https::new(token)),
        pairing,
        store,
        Arc::new(AtomicBool::new(false)),
        Box::new(|line| eprintln!("телеграм: {line}")),
    );
    match bridge.pending_code() {
        Some(code) => {
            // Код только в этом окне: оно у хозяина перед глазами.
            let _ = crate::setup::out::print_line(&format!(
                "телеграм: чат не привязан. Отправьте боту код {code} (не больше 5 неверных попыток подряд)"
            ));
        }
        None => eprintln!("телеграм: слушаю привязанный чат"),
    }
    let out = Shared::default();
    let inbox = Inbox {
        bridge,
        out: out.clone(),
        awaiting_reply: false,
    };
    repl::run_with(inbox, &mut out.clone(), opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_token_wins_and_blank_is_missing() {
        assert_eq!(
            find_token(Some("1:abc".into())).map(|t| t.1),
            Some(TokenSource::Env)
        );
        #[cfg(not(windows))]
        assert!(find_token(Some("  ".into())).is_none());
    }
}
