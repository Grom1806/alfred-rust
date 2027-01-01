//! Локальный сервер плагина и отправка задания.
//!
//! Защита: только `127.0.0.1`; `Origin` как у интерфейса плагина; первым сообщением плагин
//! называет свой id из манифеста и ключ, который хозяин один раз вставил в окно плагина. Команды
//! идут только от Альфреда; от плагина принимаются лишь отчёты и PNG.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite_plain::handshake::server::{ErrorResponse, Request, Response};
use tungstenite_plain::protocol::WebSocketConfig;
use tungstenite_plain::{Error as WsError, Message, WebSocket};

use crate::ops::{Op, Spec};

/// Порт, записанный в манифесте плагина.
pub const PORT: u16 = 47_821;
/// id из `manifest.json`.
pub const PLUGIN_ID: &str = "alfred-figma-driver";
/// Самое большое сообщение плагина (PNG крупного макета).
const MAX_MESSAGE: usize = 32 * 1024 * 1024;
const MAX_HELLO: usize = 1024;
const HANDSHAKE: Duration = Duration::from_secs(3);
const TICK: Duration = Duration::from_millis(100);
/// Сколько тишины от плагина во время задания считается обрывом.
const IDLE: Duration = Duration::from_secs(20);
/// Предел на всё задание.
const JOB: Duration = Duration::from_mins(3);
const MAX_PENDING: usize = 4;

/// Сообщение плагина.
#[derive(Debug)]
pub enum Frame {
    /// JSON.
    Text(String),
    /// PNG.
    Binary(Vec<u8>),
}

/// Соединение с плагином; в тестах поддельное.
pub trait Socket {
    /// Отправить текст.
    ///
    /// # Errors
    /// [`JobError::Lost`].
    fn send(&mut self, text: String) -> Result<(), JobError>;
    /// Следующее сообщение; `None` — пока тихо (вызов ждёт недолго).
    ///
    /// # Errors
    /// [`JobError::Lost`].
    fn recv(&mut self) -> Result<Option<Frame>, JobError>;
}

/// Почему задание не выполнено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JobError {
    /// Плагин не подключён.
    #[error("плагин не подключён")]
    Offline,
    /// Соединение оборвалось.
    #[error("связь с плагином оборвалась")]
    Lost,
    /// Плагин молчит.
    #[error("плагин не ответил вовремя")]
    Timeout,
    /// Хозяин отменил.
    #[error("остановлено")]
    Cancelled,
}

/// Итог задания.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Сколько операций выполнено.
    pub done: usize,
    /// Неудачные операции: номер и причина от плагина.
    pub failed: Vec<(usize, String)>,
    /// PNG от `export_png`.
    pub pngs: Vec<Vec<u8>>,
}

/// Отправить задание и собрать отчёты по операциям.
///
/// # Errors
/// [`JobError`].
pub fn run_job(
    socket: &mut dyn Socket,
    job: u64,
    spec: &Spec,
    cancelled: &dyn Fn() -> bool,
) -> Result<Outcome, JobError> {
    let message = json!({"type": "job", "job": job, "name": spec.name, "ops": spec.ops});
    socket.send(message.to_string())?;
    let exports = spec
        .ops
        .iter()
        .filter(|o| matches!(o, Op::ExportPng(_)))
        .count();
    let mut out = Outcome::default();
    let started = Instant::now();
    let mut heard = started;
    loop {
        if cancelled() {
            let _ = socket.send(json!({"type": "cancel", "job": job}).to_string());
            return Err(JobError::Cancelled);
        }
        if heard.elapsed() > IDLE || started.elapsed() > JOB {
            return Err(JobError::Timeout);
        }
        match socket.recv()? {
            None => {}
            Some(Frame::Binary(png)) => {
                heard = Instant::now();
                if out.pngs.len() < exports && png.starts_with(b"\x89PNG") {
                    out.pngs.push(png);
                }
            }
            Some(Frame::Text(text)) => {
                let v: Value = serde_json::from_str(&text).unwrap_or_default();
                // Хвосты прошлых заданий не считаются.
                if v["job"].as_u64() != Some(job) {
                    continue;
                }
                heard = Instant::now();
                match v["type"].as_str() {
                    Some("op") if v["ok"].as_bool() == Some(true) => out.done += 1,
                    Some("op") => {
                        let i = v["i"].as_u64().and_then(|i| usize::try_from(i).ok());
                        let why = v["error"].as_str().unwrap_or_default();
                        if out.failed.len() < spec.ops.len() {
                            out.failed
                                .push((i.unwrap_or_default(), why.chars().take(200).collect()));
                        }
                    }
                    Some("done") => return Ok(out),
                    _ => {}
                }
            }
        }
    }
}

struct Ws(WebSocket<TcpStream>);

impl Socket for Ws {
    fn send(&mut self, text: String) -> Result<(), JobError> {
        self.0.send(Message::text(text)).map_err(|_| JobError::Lost)
    }

    fn recv(&mut self) -> Result<Option<Frame>, JobError> {
        match self.0.read() {
            Ok(Message::Text(t)) => Ok(Some(Frame::Text(t.as_str().to_owned()))),
            Ok(Message::Binary(b)) => Ok(Some(Frame::Binary(b.to_vec()))),
            Ok(Message::Close(_)) => Err(JobError::Lost),
            Ok(_) => Ok(None),
            Err(WsError::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(_) => Err(JobError::Lost),
        }
    }
}

#[derive(Default)]
struct Shared {
    plugin: Mutex<Option<Ws>>,
    arrived: Condvar,
    pending: AtomicUsize,
}

/// Сервер плагина: держит одно соединение (новое заменяет прежнее).
pub struct Hub {
    shared: Arc<Shared>,
    addr: SocketAddr,
    jobs: AtomicU64,
}

impl Hub {
    /// Слушать `127.0.0.1:port` (0 — любой свободный, для тестов).
    ///
    /// # Errors
    /// Порт занят.
    pub fn listen(port: u16, token: String) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared::default());
        let accept = Arc::clone(&shared);
        let token: Arc<str> = token.into();
        std::thread::Builder::new()
            .name("figma-plugin".to_owned())
            .spawn(move || {
                for tcp in listener.incoming().flatten() {
                    if accept.pending.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
                        accept.pending.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let (shared, token) = (Arc::clone(&accept), Arc::clone(&token));
                    std::thread::spawn(move || {
                        if let Some(ws) = welcome(tcp, &token) {
                            *shared.plugin.lock().unwrap_or_else(PoisonError::into_inner) =
                                Some(ws);
                            shared.arrived.notify_all();
                        }
                        shared.pending.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            })?;
        Ok(Self {
            shared,
            addr,
            jobs: AtomicU64::new(1),
        })
    }

    /// Адрес сервера.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Подключён ли живой плагин; ждёт подключения не дольше `wait`.
    pub fn connected(&self, wait: Duration) -> bool {
        let guard = self
            .shared
            .plugin
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (mut guard, _) = self
            .shared
            .arrived
            .wait_timeout_while(guard, wait, |p| p.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        let alive = guard.as_mut().is_some_and(ping);
        if !alive {
            *guard = None;
        }
        alive
    }

    /// Выполнить задание в подключённом плагине.
    ///
    /// # Errors
    /// [`JobError`].
    pub fn run(&self, spec: &Spec, cancelled: &dyn Fn() -> bool) -> Result<Outcome, JobError> {
        let mut guard = self
            .shared
            .plugin
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let socket = guard.as_mut().ok_or(JobError::Offline)?;
        let job = self.jobs.fetch_add(1, Ordering::SeqCst);
        let done = run_job(socket, job, spec, cancelled);
        if matches!(done, Err(JobError::Lost | JobError::Timeout)) {
            *guard = None;
        }
        done
    }
}

fn ping(socket: &mut Ws) -> bool {
    if socket.send(r#"{"type":"ping"}"#.to_owned()).is_err() {
        return false;
    }
    let started = Instant::now();
    while started.elapsed() < HANDSHAKE {
        match socket.recv() {
            Ok(Some(Frame::Text(t))) if t.contains(r#""pong""#) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

/// Обычная веб-страница называет свой адрес; интерфейс плагина — `null`.
fn origin_ok(origin: Option<&str>) -> bool {
    matches!(origin, Some("null" | "https://www.figma.com"))
}

fn hello_ok(text: &str, token: &str) -> bool {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let given = v["token"].as_str().unwrap_or_default().as_bytes();
    // Сравнение без раннего выхода.
    let same = given.len() == token.len()
        && given
            .iter()
            .zip(token.bytes())
            .fold(0, |acc, (a, b)| acc | (a ^ b))
            == 0;
    v["type"] == "hello" && v["plugin"] == PLUGIN_ID && !token.is_empty() && same
}

// Отказ рукопожатия — это HTTP-ответ: тип задаёт библиотека.
#[allow(clippy::result_large_err)]
fn check_origin(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    let origin = request
        .headers()
        .get("origin")
        .and_then(|o| o.to_str().ok());
    if origin_ok(origin) {
        Ok(response)
    } else {
        let mut refuse = ErrorResponse::new(None);
        *refuse.status_mut() = tungstenite_plain::http::StatusCode::FORBIDDEN;
        Err(refuse)
    }
}

fn welcome(tcp: TcpStream, token: &str) -> Option<Ws> {
    tcp.set_read_timeout(Some(HANDSHAKE)).ok()?;
    tcp.set_write_timeout(Some(HANDSHAKE)).ok()?;
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_HELLO))
        .max_frame_size(Some(MAX_HELLO));
    let mut ws = tungstenite_plain::accept_hdr_with_config(tcp, check_origin, Some(limits)).ok()?;
    let Ok(Message::Text(hello)) = ws.read() else {
        return None;
    };
    if !hello_ok(&hello, token) {
        let _ = ws.send(Message::text(r#"{"type":"denied"}"#));
        let _ = ws.close(None);
        let _ = ws.flush();
        return None;
    }
    ws.set_config(|c| {
        c.max_message_size = Some(MAX_MESSAGE);
        c.max_frame_size = Some(MAX_MESSAGE);
    });
    ws.get_ref().set_read_timeout(Some(TICK)).ok()?;
    ws.send(Message::text(r#"{"type":"ready"}"#)).ok()?;
    Some(Ws(ws))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// Отвечает как плагин: по отчёту на операцию, PNG и `done`.
    #[derive(Default)]
    struct Fake {
        sent: Vec<String>,
        replies: VecDeque<Frame>,
    }

    impl Socket for Fake {
        fn send(&mut self, text: String) -> Result<(), JobError> {
            let v: Value = serde_json::from_str(&text).unwrap();
            let ops = v["ops"].as_array().map_or(0, Vec::len);
            for i in 0..ops {
                let report = json!({"type":"op","job":v["job"],"i":i,"ok":true});
                self.replies.push_back(Frame::Text(report.to_string()));
            }
            self.replies
                .push_back(Frame::Binary(b"\x89PNG....".to_vec()));
            let done = json!({"type":"done","job":v["job"]});
            self.replies.push_back(Frame::Text(done.to_string()));
            self.sent.push(text);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Frame>, JobError> {
            Ok(self.replies.pop_front())
        }
    }

    #[test]
    fn brain_spec_goes_to_the_plugin_and_back() {
        // Пример из подсказки мозгу обязан проходить ту же проверку.
        assert!(crate::parse_reply(alfred_plan::DESIGN_EXAMPLE).is_ok());

        let spec = crate::sample().unwrap();
        let mut plugin = Fake::default();
        let out = run_job(&mut plugin, 7, &spec, &|| false).unwrap();
        assert_eq!((out.done, out.failed.len()), (spec.ops.len(), 0));
        assert_eq!(out.pngs.len(), 1);
        let sent: Value = serde_json::from_str(&plugin.sent[0]).unwrap();
        let back: Vec<Op> = serde_json::from_value(sent["ops"].clone()).unwrap();
        assert_eq!(back, spec.ops);
    }

    #[test]
    fn only_the_local_plugin_with_the_key_is_let_in() {
        let hub = Hub::listen(0, "k".repeat(32)).unwrap();
        assert_eq!(hub.addr().ip(), Ipv4Addr::LOCALHOST);
        let hello = |token: &str| json!({"type":"hello","plugin":PLUGIN_ID,"token":token});
        assert!(hello_ok(&hello("abc").to_string(), "abc"));
        assert!(!hello_ok(&hello("abd").to_string(), "abc"));
        assert!(!hello_ok(&hello("").to_string(), ""));
        assert!(origin_ok(Some("null")));
        assert!(!origin_ok(Some("https://evil.example")) && !origin_ok(None));
    }

    #[test]
    fn plugin_has_no_way_to_run_code() {
        for source in [
            include_str!("../../../../drivers/figma-alfred/code.js"),
            include_str!("../../../../drivers/figma-alfred/ui.html"),
        ] {
            for bad in ["eval(", "Function(", "importScripts", "innerHTML"] {
                assert!(!source.contains(bad), "{bad}");
            }
        }
        let manifest: Value = serde_json::from_str(include_str!(
            "../../../../drivers/figma-alfred/manifest.json"
        ))
        .unwrap();
        assert_eq!(manifest["id"], PLUGIN_ID);
        let access = &manifest["networkAccess"];
        assert_eq!(access["allowedDomains"], json!(["none"]));
        assert_eq!(
            access["devAllowedDomains"],
            json!([format!("ws://localhost:{PORT}")])
        );
    }
}
