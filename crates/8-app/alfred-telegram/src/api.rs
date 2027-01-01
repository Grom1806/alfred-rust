//! Методы бота: `getUpdates` и `sendMessage`.

use std::time::Duration;

use serde::Deserialize;

use crate::error::TgError;
use crate::http::Transport;

/// Одно входящее сообщение хозяина (или чужого: решает [`crate::pairing`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// Номер обновления: следующий запрос просит всё после него.
    pub id: i64,
    /// Чат, откуда пришло.
    pub chat: i64,
    /// Личный чат (не группа и не канал).
    pub private: bool,
    /// Текст; у фото, стикеров и т. п. его нет.
    pub text: Option<String>,
    /// Когда отправлено, секунды Unix по часам Телеграма.
    pub date: i64,
}

#[derive(Deserialize)]
struct Envelope<T> {
    ok: bool,
    result: Option<T>,
}

#[derive(Deserialize)]
struct RawUpdate {
    update_id: i64,
    message: Option<RawMessage>,
}

#[derive(Deserialize)]
struct RawMessage {
    chat: RawChat,
    text: Option<String>,
    #[serde(default)]
    date: i64,
}

#[derive(Deserialize)]
struct RawChat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

/// Разбор ответа `getUpdates`. Обновления без сообщения пропускаются, но номер сохраняется.
fn parse_updates(body: &[u8]) -> Result<Vec<RawUpdate>, TgError> {
    let env: Envelope<Vec<RawUpdate>> =
        serde_json::from_slice(body).map_err(|_| TgError::Protocol)?;
    match (env.ok, env.result) {
        (true, Some(r)) => Ok(r),
        _ => Err(TgError::Protocol),
    }
}

/// Бот поверх транспорта.
pub struct Api<T: Transport> {
    transport: T,
}

impl<T: Transport> Api<T> {
    /// Бот поверх `transport`.
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }

    /// Ждёт обновления до `wait_s` секунд (long polling). `offset` подтверждает всё до него.
    /// Для обновлений без сообщения возвращается запись с `chat == 0`, чтобы сдвинуть смещение.
    ///
    /// # Errors
    /// Сеть, не-200, разбор.
    pub fn get_updates(&self, offset: i64, wait_s: u32) -> Result<Vec<Update>, TgError> {
        let body = format!(
            "{{\"offset\":{offset},\"timeout\":{wait_s},\"allowed_updates\":[\"message\"]}}"
        );
        let patience = Duration::from_secs(u64::from(wait_s) + 10);
        let raw = self.transport.call("getUpdates", &body, patience)?;
        Ok(parse_updates(&raw)?
            .into_iter()
            .map(|u| match u.message {
                Some(m) => Update {
                    id: u.update_id,
                    chat: m.chat.id,
                    private: m.chat.kind == "private",
                    text: m.text,
                    date: m.date,
                },
                None => Update {
                    id: u.update_id,
                    chat: 0,
                    private: false,
                    text: None,
                    date: 0,
                },
            })
            .collect())
    }

    /// Отправляет текст (до предела Телеграма: делит [`crate::split`] выше по стеку).
    ///
    /// # Errors
    /// Сеть, не-200.
    pub fn send_message(&self, chat: i64, text: &str) -> Result<(), TgError> {
        let body = serde_json::json!({ "chat_id": chat, "text": text }).to_string();
        self.transport
            .call("sendMessage", &body, Duration::from_secs(20))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_messages_and_keeps_offset_for_other_updates() {
        let body = r#"{"ok":true,"result":[
            {"update_id":10,"message":{"chat":{"id":5,"type":"private"},"text":"привет"}},
            {"update_id":11,"edited_message":{}},
            {"update_id":12,"message":{"chat":{"id":-7,"type":"group"}}}]}"#;
        let ups = parse_updates(body.as_bytes()).unwrap();
        assert_eq!(ups.len(), 3);
        assert!(parse_updates(b"{\"ok\":false}").is_err());
        assert!(parse_updates(b"<html>").is_err());
    }
}
