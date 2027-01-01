//! OpenAI-совместимый потоковый чат: `POST {base}/chat/completions`, `stream=true`.
//!
//! Подходит для любого API и локального сервера: Ollama (`http://127.0.0.1:11434/v1`),
//! LM Studio (`http://127.0.0.1:1234/v1`), бесплатных облаков. Ключ берётся из переменной
//! окружения, имя которой дано в настройках; сам ключ нигде не хранится и не логируется.

use std::time::Duration;

use alfred_claude::{BrainEvent, ErrorKind, TurnStats};
use serde_json::{Value, json};

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::ModelError;
use crate::http::Url;
use crate::sse::SseEvent;
use crate::stream::{Decoder, HttpCall, SseHandle, error_done};

/// Настройки OpenAI-совместимого провайдера.
#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    /// Имя для журнала.
    pub name: String,
    /// Базовый адрес, например `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    /// Модель.
    pub model: String,
    /// Имя переменной окружения с ключом; `None` для локальных серверов.
    pub api_key_env: Option<String>,
    /// Уровень доверия (`Local` или `FreeCloud`, реже `PaidKey`).
    pub trust: Trust,
    /// Окно контекста.
    pub ctx_tokens: u32,
    /// Предел выходных токенов; план короткий.
    pub max_tokens: u32,
}

impl OpenAiConfig {
    /// Локальный сервер без ключа.
    #[must_use]
    pub fn local(base_url: &str, model: &str) -> Self {
        Self {
            name: format!("local:{model}"),
            base_url: base_url.to_owned(),
            model: model.to_owned(),
            api_key_env: None,
            trust: Trust::Local,
            ctx_tokens: 8192,
            max_tokens: 400,
        }
    }
}

/// Провайдер `OpenAiCompatible`.
pub struct OpenAiCompatible {
    cfg: OpenAiConfig,
    handle: SseHandle,
}

impl OpenAiCompatible {
    /// Создаёт провайдера; сеть не трогается до `start`.
    #[must_use]
    pub fn new(cfg: OpenAiConfig) -> Self {
        Self {
            cfg,
            handle: SseHandle::default(),
        }
    }

    /// Тело запроса (вынесено для тестов).
    pub(crate) fn body(&self, req: &BrainRequest) -> String {
        json!({
            "model": self.cfg.model,
            "stream": true,
            "stream_options": {"include_usage": true},
            "max_tokens": req.max_tokens.unwrap_or(self.cfg.max_tokens),
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.opening()},
            ],
        })
        .to_string()
    }
}

impl Brain for OpenAiCompatible {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        let url = Url::parse(&self.cfg.base_url)?;
        let mut headers = Vec::new();
        if let Some(var) = &self.cfg.api_key_env {
            let key = std::env::var(var)
                .ok()
                .filter(|k| !k.is_empty() && !k.contains(['\r', '\n']))
                .ok_or_else(|| ModelError::MissingKey(var.as_str().into()))?;
            headers.push(("Authorization".to_owned(), format!("Bearer {key}")));
        }
        let call = HttpCall {
            url,
            path: "/chat/completions",
            headers,
            body: self.body(req),
        };
        self.handle.launch(call, OpenAiDecoder::default())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        self.handle.next(timeout)
    }

    fn interrupt(&mut self) {
        self.handle.interrupt();
    }

    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: self.cfg.name.as_str().into(),
            trust: self.cfg.trust,
            ctx_tokens: self.cfg.ctx_tokens,
        }
    }
}

/// Разбор потока `chat.completion.chunk`.
#[derive(Default)]
pub(crate) struct OpenAiDecoder {
    usage: (u64, u64),
    got_text: bool,
}

impl OpenAiDecoder {
    fn done(&self) -> BrainEvent {
        BrainEvent::Done(TurnStats {
            input_tokens: self.usage.0,
            output_tokens: self.usage.1,
            ..TurnStats::default()
        })
    }
}

impl Decoder for OpenAiDecoder {
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<BrainEvent>) {
        let data = ev.data.trim();
        if data == "[DONE]" {
            out.push(self.done());
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(err) = v.get("error") {
            let t = err.get("type").and_then(Value::as_str).unwrap_or("");
            let code = err.get("code").and_then(Value::as_str).unwrap_or("");
            let kind = if t.contains("rate") || code.contains("rate") || code == "429" {
                ErrorKind::RateLimited
            } else if t.contains("auth") || code.contains("api_key") {
                ErrorKind::Auth
            } else {
                ErrorKind::Other
            };
            out.push(error_done(kind));
            return;
        }
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            let n = |k| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            self.usage = (n("prompt_tokens"), n("completion_tokens"));
        }
        let text = v
            .pointer("/choices/0/delta/content")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty());
        if let Some(t) = text {
            self.got_text = true;
            out.push(BrainEvent::TextDelta(t.to_owned()));
        }
    }

    fn eof(&mut self, out: &mut Vec<BrainEvent>) {
        // Часть серверов закрывает поток без [DONE]: текст уже получен, ход считаем законченным.
        out.push(if self.got_text {
            self.done()
        } else {
            error_done(ErrorKind::Other)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testserver::serve;

    fn collect(b: &mut dyn Brain) -> Vec<BrainEvent> {
        let mut v = Vec::new();
        while let Some(e) = b.next_event(Duration::from_secs(3)) {
            let end = matches!(e, BrainEvent::Done(_) | BrainEvent::Closed);
            v.push(e);
            if end {
                break;
            }
        }
        v
    }

    fn chunk(text: &str) -> Vec<u8> {
        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n").into_bytes()
    }

    #[test]
    fn an_interrupted_turn_ends_at_once() {
        let (base, _seen) = serve("HTTP/1.1 200 OK", vec![chunk("open ")]);
        let mut b = OpenAiCompatible::new(OpenAiConfig::local(&format!("{base}/v1"), "qwen"));
        assert!(b.start(&BrainRequest::new("sys", "hi")).is_ok());
        b.interrupt();
        b.interrupt();
        assert_eq!(b.next_event(Duration::ZERO), Some(BrainEvent::Closed));
        assert_eq!(b.next_event(Duration::ZERO), None);
    }

    #[test]
    fn streams_deltas_split_mid_line_and_done() {
        let mut p1 = chunk("open ");
        let tail = p1.split_off(20);
        let pieces = vec![
            p1,
            tail,
            chunk("notepad\\n"),
            b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":3}}\n\n"
                .to_vec(),
            b"data: [DONE]\n\n".to_vec(),
        ];
        let (base, seen) = serve("HTTP/1.1 200 OK", pieces);
        let mut cfg = OpenAiConfig::local(&format!("{base}/v1"), "qwen");
        cfg.api_key_env = None;
        let mut b = OpenAiCompatible::new(cfg);
        let req = BrainRequest::new("sys", "hi");
        assert!(b.start(&req).is_ok());
        let ev = collect(&mut b);
        let text: String = ev
            .iter()
            .filter_map(|e| match e {
                BrainEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "open notepad\n");
        let Some(BrainEvent::Done(s)) = ev.last() else {
            unreachable!("нет Done: {ev:?}");
        };
        assert!(!s.is_error);
        assert_eq!((s.input_tokens, s.output_tokens), (11, 3));
        let r = seen
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        assert!(r.starts_with("POST /v1/chat/completions"));
        assert!(r.contains("\"stream\":true") && !r.contains("Authorization"));
    }

    #[test]
    fn http_429_is_rate_limited() {
        let (base, _) = serve("HTTP/1.1 429 Too Many Requests", vec![b"{}".to_vec()]);
        let mut b = OpenAiCompatible::new(OpenAiConfig::local(&base, "m"));
        assert!(b.start(&BrainRequest::new("s", "u")).is_ok());
        let ev = collect(&mut b);
        assert!(matches!(
            ev.last(),
            Some(BrainEvent::Done(TurnStats {
                error_kind: Some(ErrorKind::RateLimited),
                ..
            }))
        ));
    }

    #[test]
    fn missing_key_env_is_auth_error_without_network() {
        let mut cfg = OpenAiConfig::local("http://127.0.0.1:1", "m");
        cfg.api_key_env = Some("ALFRED_TEST_NO_SUCH_KEY_VAR".into());
        let mut b = OpenAiCompatible::new(cfg);
        let e = b.start(&BrainRequest::new("s", "u"));
        assert!(matches!(e, Err(ModelError::MissingKey(_))));
        assert_eq!(e.err().map(|e| e.kind()), Some(ErrorKind::Auth));
    }

    #[test]
    fn decoder_error_object() {
        let mut d = OpenAiDecoder::default();
        let mut out = Vec::new();
        d.event(
            &SseEvent {
                event: None,
                data: "{\"error\":{\"type\":\"rate_limit_error\"}}".into(),
            },
            &mut out,
        );
        assert!(matches!(
            out[0],
            BrainEvent::Done(TurnStats {
                error_kind: Some(ErrorKind::RateLimited),
                ..
            })
        ));
    }
}
