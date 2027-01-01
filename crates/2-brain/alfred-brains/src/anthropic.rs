//! Платный ключ Anthropic: потоковый Messages API (`POST /v1/messages`, `stream=true`).
//!
//! Подтверждено документацией (platform.claude.com/docs/en/build-with-claude/streaming):
//! события `message_start` (usage входа), `content_block_start`, `content_block_delta`
//! (`text_delta`), `content_block_stop`, `message_delta` (накопленный `output_tokens`),
//! `message_stop`, `ping`, `error`. Заголовки `x-api-key` и `anthropic-version: 2023-06-01`
//! на странице стриминга не названы; приняты по общей документации API (ПРЕДПОЛОЖЕНО).
//! Провайдер только запасной: роутер ставит его последним, включает его хозяин настройкой.

use std::time::Duration;

use alfred_claude::{BrainEvent, ErrorKind, TurnStats};
use serde_json::{Value, json};

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::ModelError;
use crate::http::Url;
use crate::sse::SseEvent;
use crate::stream::{Decoder, HttpCall, SseHandle, error_done};

/// Настройки Anthropic API.
#[derive(Debug, Clone)]
pub struct AnthropicConfig {
    /// Базовый адрес (по умолчанию `https://api.anthropic.com`).
    pub base_url: String,
    /// Модель.
    pub model: String,
    /// Имя переменной окружения с ключом.
    pub api_key_env: String,
    /// Предел выходных токенов.
    pub max_tokens: u32,
}

impl AnthropicConfig {
    /// Настройки по умолчанию для модели; ключ из `ANTHROPIC_API_KEY`.
    #[must_use]
    pub fn new(model: &str) -> Self {
        Self {
            base_url: "https://api.anthropic.com".into(),
            model: model.to_owned(),
            api_key_env: "ANTHROPIC_API_KEY".into(),
            max_tokens: 320,
        }
    }
}

/// Тело запроса. Системный промпт идёт блоком с `cache_control: ephemeral`: он одинаков от хода к
/// ходу (руки и протокол), а всё переменное (экран, память, фраза) лежит в `messages` после него.
/// Кэш префикса так читается за малую долю цены входа; если префикс короче минимума модели,
/// API молча не кэширует и ошибки нет. Предел `max_tokens` небольшой: план короткий.
fn request_body(cfg: &AnthropicConfig, req: &BrainRequest) -> String {
    json!({
        "model": cfg.model,
        "max_tokens": req.max_tokens.unwrap_or(cfg.max_tokens),
        "stream": true,
        "system": [{
            "type": "text",
            "text": req.system,
            "cache_control": {"type": "ephemeral"},
        }],
        "messages": [{"role": "user", "content": req.opening()}],
    })
    .to_string()
}

/// Провайдер `AnthropicApi`.
pub struct AnthropicApi {
    cfg: AnthropicConfig,
    handle: SseHandle,
}

impl AnthropicApi {
    /// Создаёт провайдера; сеть не трогается до `start`.
    #[must_use]
    pub fn new(cfg: AnthropicConfig) -> Self {
        Self {
            cfg,
            handle: SseHandle::default(),
        }
    }
}

impl Brain for AnthropicApi {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        let url = Url::parse(&self.cfg.base_url)?;
        let var = &self.cfg.api_key_env;
        let key = std::env::var(var)
            .ok()
            .filter(|k| !k.is_empty() && !k.contains(['\r', '\n']))
            .ok_or_else(|| ModelError::MissingKey(var.as_str().into()))?;
        let body = request_body(&self.cfg, req);
        let call = HttpCall {
            url,
            path: "/v1/messages",
            headers: vec![
                ("x-api-key".into(), key),
                ("anthropic-version".into(), "2023-06-01".into()),
            ],
            body,
        };
        self.handle.launch(call, AnthropicDecoder::default())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        self.handle.next(timeout)
    }

    fn interrupt(&mut self) {
        self.handle.interrupt();
    }

    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: format!("anthropic:{}", self.cfg.model).into(),
            trust: Trust::PaidKey,
            ctx_tokens: 200_000,
        }
    }
}

/// Разбор событий Messages API. Тип берётся из JSON (`type`), строка `event:` не нужна.
#[derive(Default)]
pub(crate) struct AnthropicDecoder {
    stats: TurnStats,
}

impl Decoder for AnthropicDecoder {
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<BrainEvent>) {
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
            return;
        };
        let n = |p: &str| v.pointer(p).and_then(Value::as_u64);
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                self.stats.input_tokens = n("/message/usage/input_tokens").unwrap_or(0);
                self.stats.cache_read_tokens =
                    n("/message/usage/cache_read_input_tokens").unwrap_or(0);
                self.stats.cache_creation_tokens =
                    n("/message/usage/cache_creation_input_tokens").unwrap_or(0);
            }
            "content_block_delta" => {
                if v.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta")
                    && let Some(t) = v.pointer("/delta/text").and_then(Value::as_str)
                {
                    out.push(BrainEvent::TextDelta(t.to_owned()));
                }
            }
            "message_delta" => {
                if let Some(o) = n("/usage/output_tokens") {
                    self.stats.output_tokens = o;
                }
            }
            "message_stop" => out.push(BrainEvent::Done(self.stats)),
            "error" => {
                let kind = match v
                    .pointer("/error/type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                {
                    "overloaded_error" => ErrorKind::Overloaded,
                    "rate_limit_error" => ErrorKind::RateLimited,
                    "authentication_error" | "permission_error" => ErrorKind::Auth,
                    _ => ErrorKind::Other,
                };
                out.push(error_done(kind));
            }
            // ping, content_block_start/stop и неизвестные события безопасно пропускаются.
            _ => {}
        }
    }

    fn eof(&mut self, out: &mut Vec<BrainEvent>) {
        out.push(error_done(ErrorKind::Other));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testserver::serve;

    fn ev(data: &str) -> SseEvent {
        SseEvent {
            event: None,
            data: data.into(),
        }
    }

    #[test]
    fn full_event_sequence() {
        let mut d = AnthropicDecoder::default();
        let mut out = Vec::new();
        for data in [
            r#"{"type":"message_start","message":{"usage":{"input_tokens":25,"output_tokens":1,"cache_read_input_tokens":4}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"open "}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"x"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"notepad"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":15}}"#,
            r#"{"type":"message_stop"}"#,
        ] {
            d.event(&ev(data), &mut out);
        }
        assert_eq!(out[0], BrainEvent::TextDelta("open ".into()));
        assert_eq!(out[1], BrainEvent::TextDelta("notepad".into()));
        let BrainEvent::Done(s) = &out[2] else {
            unreachable!()
        };
        assert_eq!(
            (s.input_tokens, s.output_tokens, s.cache_read_tokens),
            (25, 15, 4)
        );
        assert!(!s.is_error);
    }

    #[test]
    fn stable_system_prefix_is_cached_and_variable_parts_come_after_it() {
        let cfg = AnthropicConfig::new("m");
        let a: Value =
            serde_json::from_str(&request_body(&cfg, &BrainRequest::new("SYS", "фраза 1")))
                .unwrap_or(Value::Null);
        let b: Value =
            serde_json::from_str(&request_body(&cfg, &BrainRequest::new("SYS", "фраза 2")))
                .unwrap_or(Value::Null);
        assert_eq!(
            a.pointer("/system/0/cache_control/type")
                .and_then(Value::as_str),
            Some("ephemeral")
        );
        assert_eq!(
            a.pointer("/system/0/text").and_then(Value::as_str),
            Some("SYS")
        );
        // Префикс (system) побайтно один и тот же, различается только сообщение.
        assert_eq!(a.get("system"), b.get("system"));
        assert_ne!(
            a.pointer("/messages/0/content"),
            b.pointer("/messages/0/content")
        );
        assert_eq!(a.get("max_tokens").and_then(Value::as_u64), Some(320));
    }

    #[test]
    fn error_event_kinds() {
        for (t, k) in [
            ("overloaded_error", ErrorKind::Overloaded),
            ("rate_limit_error", ErrorKind::RateLimited),
            ("authentication_error", ErrorKind::Auth),
            ("api_error", ErrorKind::Other),
        ] {
            let mut d = AnthropicDecoder::default();
            let mut out = Vec::new();
            d.event(
                &ev(&format!(
                    r#"{{"type":"error","error":{{"type":"{t}","message":"m"}}}}"#
                )),
                &mut out,
            );
            assert!(matches!(&out[0], BrainEvent::Done(s) if s.error_kind == Some(k)));
        }
    }

    #[test]
    fn end_to_end_with_fake_server_and_headers() {
        let pieces = vec![
            b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\n\n".to_vec(),
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"done\"}}\n\n".to_vec(),
            b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_vec(),
        ];
        let (base, seen) = serve("HTTP/1.1 200 OK", pieces);
        // set_var небезопасен в edition 2024, поэтому «ключом» служит уже заданная PATH:
        // сервер поддельный, настоящий ключ и сеть не участвуют.
        let mut cfg = AnthropicConfig::new("m");
        cfg.base_url = base;
        cfg.api_key_env = "PATH".into();
        let mut b = AnthropicApi::new(cfg);
        assert!(b.start(&BrainRequest::new("sys", "u")).is_ok());
        let mut got = String::new();
        let mut finished = false;
        while let Some(e) = b.next_event(Duration::from_secs(3)) {
            match e {
                BrainEvent::TextDelta(t) => got.push_str(&t),
                BrainEvent::Done(s) => {
                    finished = !s.is_error && s.input_tokens == 5;
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(got, "done");
        assert!(finished);
        let r = seen
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default()
            .to_lowercase();
        assert!(
            r.starts_with("post /v1/messages")
                && r.contains("x-api-key: ")
                && r.contains("anthropic-version: 2023-06-01")
        );
    }
}
