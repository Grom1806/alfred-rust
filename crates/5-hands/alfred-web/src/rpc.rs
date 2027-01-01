//! Маленький синхронный клиент JSON-RPC для CDP: счётчик id, таймаут на вызов, очередь событий.
//!
//! Отдельный читающий поток не нужен: вызов сам читает сокет, пока не придёт его ответ,
//! а чужие события складывает в ограниченную очередь. Покой бесплатный: без вызова крейт спит.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::WebError;

/// Предел очереди событий: старые выбрасываются, память не растёт.
const MAX_EVENTS: usize = 512;

/// Двусторонний текстовый канал (WebSocket или подделка в тестах).
pub trait Transport {
    /// Отправить текстовый кадр.
    fn send(&mut self, text: &str) -> Result<(), WebError>;
    /// Принять кадр, ждать не дольше `timeout`; `Ok(None)` — ничего не пришло.
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WebError>;
}

/// Событие CDP (только имя и сессия: содержимое событий нам не нужно).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Сессия вкладки или `None` для событий браузера.
    pub session: Option<Box<str>>,
    /// Имя, например `Page.loadEventFired`.
    pub method: Box<str>,
}

/// Граница протокола: вызовы и ожидание событий. Контроллер зависит от неё, а не от сокета.
pub trait Cdp {
    /// Вызвать метод и дождаться ответа не дольше `timeout`.
    fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, WebError>;
    /// Дождаться события; `Ok(false)` — не пришло за `timeout`.
    fn wait_event(
        &mut self,
        session: Option<&str>,
        method: &str,
        timeout: Duration,
    ) -> Result<bool, WebError>;
    /// Забыть накопленные события (перед новой навигацией).
    fn clear_events(&mut self);
}

#[derive(Deserialize)]
struct Incoming {
    id: Option<u64>,
    result: Option<Value>,
    error: Option<RpcError>,
    method: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
}

/// Клиент поверх [`Transport`].
pub struct RpcClient<T: Transport> {
    transport: T,
    next_id: u64,
    events: VecDeque<Event>,
}

impl<T: Transport> RpcClient<T> {
    /// Создать клиент.
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            next_id: 1,
            events: VecDeque::new(),
        }
    }

    fn push_event(&mut self, ev: Event) {
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(ev);
    }

    /// Разобрать кадр: `Some` — это ответ на наш `want`.
    fn handle(&mut self, text: &str, want: u64) -> Option<Result<Value, WebError>> {
        let msg: Incoming = serde_json::from_str(text).ok()?;
        if let Some(id) = msg.id {
            if id != want {
                return None; // запоздалый ответ на прежний, уже просроченный вызов
            }
            return Some(match msg.error {
                Some(e) => Err(WebError::Cdp(e.code)),
                None => Ok(msg.result.unwrap_or(Value::Null)),
            });
        }
        if let Some(method) = msg.method {
            self.push_event(Event {
                session: msg.session_id.map(Into::into),
                method: method.into(),
            });
        }
        None
    }
}

impl<T: Transport> Cdp for RpcClient<T> {
    fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, WebError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = Value::from(s);
        }
        self.transport.send(&msg.to_string())?;
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(WebError::Timeout("ответ CDP"));
            }
            if let Some(text) = self.transport.recv(deadline - now)?
                && let Some(done) = self.handle(&text, id)
            {
                return done;
            }
        }
    }

    fn wait_event(
        &mut self,
        session: Option<&str>,
        method: &str,
        timeout: Duration,
    ) -> Result<bool, WebError> {
        let matches = |e: &Event| e.method.as_ref() == method && e.session.as_deref() == session;
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(pos) = self.events.iter().position(matches) {
                self.events.remove(pos);
                return Ok(true);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            if let Some(text) = self.transport.recv(deadline - now)? {
                // id 0 не встречается: ответов здесь не ждём, нужны только события
                let _ = self.handle(&text, 0);
            }
        }
    }

    fn clear_events(&mut self) {
        self.events.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Подделка сокета: заготовленные входящие кадры и журнал отправленного.
    #[derive(Default)]
    struct FakeTransport {
        incoming: VecDeque<String>,
        sent: Vec<String>,
    }

    impl Transport for FakeTransport {
        fn send(&mut self, text: &str) -> Result<(), WebError> {
            self.sent.push(text.to_owned());
            Ok(())
        }
        fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WebError> {
            if let Some(m) = self.incoming.pop_front() {
                return Ok(Some(m));
            }
            std::thread::sleep(timeout.min(Duration::from_millis(2)));
            Ok(None)
        }
    }

    fn client(frames: &[&str]) -> RpcClient<FakeTransport> {
        let t = FakeTransport {
            incoming: frames.iter().map(|s| (*s).to_owned()).collect(),
            sent: Vec::new(),
        };
        RpcClient::new(t)
    }

    const T: Duration = Duration::from_millis(50);

    #[test]
    fn matches_id_skips_stale_and_queues_events() {
        let mut c = client(&[
            r#"{"id":99,"result":{"stale":true}}"#,
            r#"{"method":"Page.loadEventFired","sessionId":"S1","params":{}}"#,
            r#"{"id":1,"result":{"ok":1}}"#,
        ]);
        let r = c.call(None, "Browser.getVersion", json!({}), T).unwrap();
        assert_eq!(r["ok"], 1);
        assert!(c.wait_event(Some("S1"), "Page.loadEventFired", T).unwrap());
        // событие потреблено
        assert!(!c.wait_event(Some("S1"), "Page.loadEventFired", T).unwrap());
    }

    #[test]
    fn ids_increment_and_session_is_sent() {
        let mut c = client(&[r#"{"id":1,"result":{}}"#, r#"{"id":2,"result":{}}"#]);
        c.call(None, "A.a", json!({}), T).unwrap();
        c.call(Some("S"), "B.b", json!({"x":1}), T).unwrap();
        let s0: Value = serde_json::from_str(&c.transport.sent[0]).unwrap();
        let s1: Value = serde_json::from_str(&c.transport.sent[1]).unwrap();
        assert_eq!((s0["id"].clone(), s1["id"].clone()), (json!(1), json!(2)));
        assert!(s0.get("sessionId").is_none());
        assert_eq!(s1["sessionId"], "S");
    }

    #[test]
    fn error_reply_keeps_only_code() {
        let mut c = client(&[r#"{"id":1,"error":{"code":-32000,"message":"secret page"}}"#]);
        let e = c.call(None, "X.y", json!({}), T).unwrap_err();
        assert_eq!(e, WebError::Cdp(-32000));
        assert!(!e.to_string().contains("secret"));
    }

    #[test]
    fn times_out_without_reply() {
        let mut c = client(&[]);
        let e = c
            .call(None, "X.y", json!({}), Duration::from_millis(20))
            .unwrap_err();
        assert!(matches!(e, WebError::Timeout(_)));
    }

    #[test]
    fn garbage_frames_ignored() {
        let mut c = client(&["not json", r#"{"id":1,"result":null}"#]);
        assert_eq!(c.call(None, "X.y", json!({}), T).unwrap(), Value::Null);
    }

    #[test]
    fn wait_event_reads_socket_and_filters_session() {
        let mut c = client(&[
            r#"{"method":"Page.loadEventFired","sessionId":"OTHER"}"#,
            r#"{"method":"Page.loadEventFired","sessionId":"S"}"#,
        ]);
        assert!(c.wait_event(Some("S"), "Page.loadEventFired", T).unwrap());
        c.clear_events();
        assert!(
            !c.wait_event(
                Some("OTHER"),
                "Page.loadEventFired",
                Duration::from_millis(10)
            )
            .unwrap()
        );
    }

    #[test]
    fn event_queue_is_bounded() {
        let mut c = RpcClient::new(FakeTransport::default());
        for _ in 0..(MAX_EVENTS + 50) {
            c.push_event(Event {
                session: None,
                method: "A.b".into(),
            });
        }
        assert_eq!(c.events.len(), MAX_EVENTS);
    }
}
