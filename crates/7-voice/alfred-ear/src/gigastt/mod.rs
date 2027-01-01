//! Распознаватель `GigaAM` через локальный сервер `gigastt` по WebSocket (без TLS).
//!
//! # Протокол `ws://127.0.0.1:9876/v1/ws` (версия 1.3)
//!
//! Подтверждено документацией (`docs/api.md`, `asyncapi.yaml`, `protocol/mod.rs` репозитория
//! ekhodzitsky/gigastt) и замерами хозяина:
//! - сразу после рукопожатия сервер шлёт текст `{"type":"ready","sample_rate":48000,..}`;
//!   пока модель грузится, апгрейд отвечает HTTP 503;
//! - клиент: необязательный текст `{"type":"configure","sample_rate":16000,..}` строго до первого
//!   звука (иначе `configure_too_late`); по умолчанию сервер ждёт **48 кГц**, поэтому 16 кГц
//!   объявляем всегда;
//! - звук: бинарные кадры PCM16 little-endian, моно, до 512 `КиБ`;
//! - конец звука: текст `{"type":"stop"}`; сервер дорешивает буфер, шлёт `final` и закрывает сокет;
//! - сервер: `{"type":"partial"|"final","text","committed","tentative","timestamp",..}`, где
//!   `text = committed + tentative` — гипотеза всей фразы с начала; `{"type":"error","code",..}`.
//!
//! Принято на веру (в доках явно не сказано): `endpoint_mode:"manual"` отключает автоконцы по
//! тишине (конец подаёт наш VAD); `final` после `stop` приходит перед закрытием.
//! Следствие из доков: после `stop` сессия закончена, поэтому **одна фраза = одно соединение**.
//! Соединение открывается лениво на первом звуке; [`GigasttRecognizer::warm`] открывает заранее.
//!
//! # Рычаги частоты частичного текста
//! Шаг энкодера 0,8 с, окно 2,5 с и левый контекст 1,5 с зашиты в протокол и клиентом не
//! настраиваются (поэтому ≈0,85 с между частичными). Рычагов в `configure` нет: `endpoint_*`,
//! `min_silence_ms` и `commit_policy` влияют на концы фраз и фиксацию текста, не на частоту.
//! Единственный путь быстрее — потоковые профили v4 (FP32 CPU, будущий контекст 160/320/640 мс,
//! только 16 кГц, обязательный `stop`), которые включаются при запуске сервера, не клиентом.

mod server;
#[cfg(test)]
mod tests;

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Deserialize;
use tungstenite_plain::protocol::Role;
use tungstenite_plain::{Bytes, Message, WebSocket};

use crate::{EarError, Recognizer};

pub use server::{GigaVersion, GigasttServer, GigasttServerConfig, serve_args};

/// Сообщение о настройке: 16 кГц и ручной конец фразы (его подаёт наш VAD).
const CONFIGURE: &str = r#"{"type":"configure","sample_rate":16000,"endpoint_mode":"manual"}"#;
const STOP: &str = r#"{"type":"stop"}"#;
/// Больше полумегабайта (16,4 с) одним сообщением сервер не берёт и рвёт связь, а фраза, начатая заново,
/// подаётся вся сразу. Столько байт это 4 с звука.
const MESSAGE: usize = 128 * 1024;

/// Настройки распознавателя.
#[derive(Debug, Clone, Copy)]
pub struct GigasttConfig {
    /// Адрес локального сервера (по умолчанию `127.0.0.1:9876`).
    pub addr: SocketAddr,
    /// Предел на соединение, рукопожатие и `ready`.
    pub connect_timeout: Duration,
    /// Сколько ждать финал после `stop`.
    pub final_timeout: Duration,
}

impl GigasttConfig {
    /// Настройки по умолчанию для сервера на `addr`.
    pub const fn new(addr: SocketAddr) -> Self {
        Self {
            addr,
            connect_timeout: Duration::from_secs(2),
            final_timeout: Duration::from_secs(1),
        }
    }
}

/// Сообщение сервера: берём только нужные поля, текст заимствуем из буфера.
#[derive(Deserialize)]
struct ServerMsg<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(default, borrow)]
    text: std::borrow::Cow<'a, str>,
}

/// Чем кончилась фраза на стороне сервера.
#[derive(Debug)]
enum Outcome {
    Pending,
    Final(Box<str>),
    /// Сокет закрыт или сервер прислал ошибку, финала нет.
    Closed,
}

#[derive(Debug)]
struct Inner {
    partial: String,
    outcome: Outcome,
}

/// Общее состояние читающего потока и вызывающего.
#[derive(Debug)]
struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Shared {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                partial: String::new(),
                outcome: Outcome::Pending,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_closed(&self) -> bool {
        matches!(self.lock().outcome, Outcome::Closed)
    }
}

/// Запись в сокет под замком: ответы на ping читающего потока не должны вклиниваться в кадр.
#[derive(Debug, Clone)]
struct SharedWriter(Arc<Mutex<TcpStream>>);

impl Read for SharedWriter {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Целиком под одним замком: кадр не перемешается с чужим.
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush()
    }
}

/// Читающая сторона: читает свой клон сокета, пишет (pong, close) через общий замок.
struct Duplex {
    read: TcpStream,
    write: SharedWriter,
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.write.flush()
    }
}

/// Живое соединение одной фразы.
struct Conn {
    writer: WebSocket<SharedWriter>,
    socket: TcpStream,
    shared: Arc<Shared>,
    reader: Option<JoinHandle<()>>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        // Закрытие сокета будит читающий поток, иначе он висел бы в `read`.
        let _ = self.socket.shutdown(Shutdown::Both);
        if let Some(h) = self.reader.take() {
            let _ = h.join();
        }
    }
}

fn backend(what: &'static str) -> EarError {
    EarError::Backend(what)
}

impl Conn {
    fn open(cfg: &GigasttConfig) -> Result<Self, EarError> {
        let tcp = TcpStream::connect_timeout(&cfg.addr, cfg.connect_timeout)
            .map_err(|_| backend("gigastt: нет соединения"))?;
        let _ = tcp.set_nodelay(true);
        tcp.set_read_timeout(Some(cfg.connect_timeout))
            .and_then(|()| tcp.set_write_timeout(Some(cfg.connect_timeout)))
            .map_err(|_| backend("gigastt: сокет"))?;
        let socket = tcp.try_clone().map_err(|_| backend("gigastt: сокет"))?;
        let read = tcp.try_clone().map_err(|_| backend("gigastt: сокет"))?;
        let write = SharedWriter(Arc::new(Mutex::new(tcp)));

        let url = format!("ws://{}/v1/ws", cfg.addr);
        let (mut ws, _) = tungstenite_plain::client(
            url.as_str(),
            Duplex {
                read,
                write: write.clone(),
            },
        )
        .map_err(|_| backend("gigastt: рукопожатие"))?;

        // Звук принимается только после `ready`.
        loop {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    let ready = serde_json::from_str::<ServerMsg<'_>>(t.as_str())
                        .is_ok_and(|m| m.kind == "ready");
                    if ready {
                        break;
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return Err(backend("gigastt: нет ready")),
                Ok(_) => {}
            }
        }
        // Дальше читающий поток спит в `read` без таймера: покой бесплатный.
        socket
            .set_read_timeout(None)
            .map_err(|_| backend("gigastt: сокет"))?;

        let mut writer = WebSocket::from_raw_socket(write, Role::Client, None);
        writer
            .send(Message::text(CONFIGURE))
            .map_err(|_| backend("gigastt: configure"))?;

        let shared = Arc::new(Shared::new());
        let for_thread = Arc::clone(&shared);
        let reader = thread::Builder::new()
            .name("gigastt-reader".into())
            .spawn(move || read_loop(&mut ws, &for_thread))
            .map_err(|_| backend("gigastt: поток"))?;
        Ok(Self {
            writer,
            socket,
            shared,
            reader: Some(reader),
        })
    }
}

/// Читающий поток: обновляет гипотезу, ловит финал, по выходу помечает сокет закрытым.
fn read_loop(ws: &mut WebSocket<Duplex>, shared: &Shared) {
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => {
                let Ok(msg) = serde_json::from_str::<ServerMsg<'_>>(t.as_str()) else {
                    continue;
                };
                let mut inner = shared.lock();
                match msg.kind {
                    "partial" => {
                        inner.partial.clear();
                        inner.partial.push_str(&msg.text);
                    }
                    "final" => {
                        inner.outcome = Outcome::Final(msg.text.as_ref().into());
                        shared.changed.notify_all();
                    }
                    "error" => {
                        if matches!(inner.outcome, Outcome::Pending) {
                            inner.outcome = Outcome::Closed;
                        }
                        shared.changed.notify_all();
                    }
                    _ => {}
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let mut inner = shared.lock();
    if matches!(inner.outcome, Outcome::Pending) {
        inner.outcome = Outcome::Closed;
    }
    shared.changed.notify_all();
}

/// Потоковый распознаватель поверх локального сервера `gigastt`.
pub struct GigasttRecognizer {
    cfg: GigasttConfig,
    conn: Option<Conn>,
    /// Переиспользуемый буфер байтов кадра.
    bytes: Vec<u8>,
    /// Копия последней гипотезы: `partial()` отдаёт ссылку на неё.
    view: String,
    /// Звук в этой фразе уже уходил на сервер.
    sent: bool,
    /// Связь оборвалась посреди фразы: до `reset`/`finalize` звук не принимается.
    broken: bool,
    /// Серверу уже сказано дочитать фразу: от соединения ждём только финала.
    stopped: bool,
}

impl std::fmt::Debug for GigasttRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GigasttRecognizer")
            .field("addr", &self.cfg.addr)
            .field("connected", &self.conn.is_some())
            .finish_non_exhaustive()
    }
}

impl GigasttRecognizer {
    /// Создать распознаватель и сразу проверить сервер (соединение держится для первой фразы).
    pub fn connect(cfg: GigasttConfig) -> Result<Self, EarError> {
        let mut r = Self {
            cfg,
            conn: None,
            bytes: Vec::new(),
            view: String::new(),
            sent: false,
            broken: false,
            stopped: false,
        };
        r.warm()?;
        Ok(r)
    }

    /// Открыть соединение заранее, чтобы первый звук не платил за рукопожатие.
    pub fn warm(&mut self) -> Result<(), EarError> {
        if self.conn.is_none() {
            self.conn = Some(Conn::open(&self.cfg)?);
        }
        Ok(())
    }

    fn clear_phrase(&mut self) {
        self.conn = None;
        self.view.clear();
        self.sent = false;
        self.broken = false;
        self.stopped = false;
    }
}

impl Recognizer for GigasttRecognizer {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        if self.broken {
            return Err(backend("gigastt: связь потеряна"));
        }
        if pcm.is_empty() {
            return Ok(());
        }
        if self.conn.as_ref().is_some_and(|c| c.shared.is_closed()) {
            if self.sent {
                self.conn = None;
                self.broken = true;
                return Err(backend("gigastt: связь потеряна"));
            }
            // Простаивающее соединение закрыл сервер (таймаут): открываем новое.
            self.conn = None;
        }
        self.warm()?;
        self.bytes.clear();
        self.bytes.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
        let Some(conn) = self.conn.as_mut() else {
            return Err(backend("gigastt: нет соединения"));
        };
        let mut parts = self.bytes.chunks(MESSAGE);
        if parts.any(|part| {
            let part = Message::binary(Bytes::copy_from_slice(part));
            conn.writer.send(part).is_err()
        }) {
            self.conn = None;
            self.broken = true;
            return Err(backend("gigastt: запись"));
        }
        self.sent = true;
        Ok(())
    }

    fn partial(&mut self) -> Option<&str> {
        if let Some(conn) = &self.conn {
            let inner = conn.shared.lock();
            self.view.clear();
            self.view.push_str(match &inner.outcome {
                Outcome::Final(text) if !text.is_empty() => text,
                _ => &inner.partial,
            });
        }
        (!self.view.is_empty()).then_some(self.view.as_str())
    }

    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        if self.broken {
            self.clear_phrase();
            return Err(backend("gigastt: связь потеряна"));
        }
        let Some(mut conn) = self.conn.take().filter(|_| self.sent) else {
            self.clear_phrase();
            return Ok(None);
        };
        if !self.stopped && conn.writer.send(Message::text(STOP)).is_err() {
            self.clear_phrase();
            return Err(backend("gigastt: stop"));
        }
        let shared = Arc::clone(&conn.shared);
        let guard = shared.lock();
        let (mut inner, _) = shared
            .changed
            .wait_timeout_while(guard, self.cfg.final_timeout, |i| {
                matches!(i.outcome, Outcome::Pending)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let result = match std::mem::replace(&mut inner.outcome, Outcome::Closed) {
            Outcome::Final(t) => Ok((!t.is_empty()).then_some(t)),
            // Финала нет (таймаут или обрыв): последняя гипотеза лучше, чем потерянная фраза.
            Outcome::Pending | Outcome::Closed => {
                if inner.partial.is_empty() {
                    Err(backend("gigastt: нет финала"))
                } else {
                    Ok(Some(inner.partial.as_str().into()))
                }
            }
        };
        drop(inner);
        drop(conn);
        self.clear_phrase();
        result
    }

    fn reset(&mut self) {
        self.clear_phrase();
    }

    /// Сервер разбирает звук кусками по 0,8 с, поэтому конец фразы приходит на 0,1–0,9 с позже
    /// самих слов. `stop` разбирает остаток сразу, но кончает соединение.
    fn read_up(&mut self) -> Option<bool> {
        if self.broken || !self.sent {
            return None;
        }
        let conn = self.conn.as_mut()?;
        if !self.stopped {
            conn.writer.send(Message::text(STOP)).ok()?;
            self.stopped = true;
        }
        match conn.shared.lock().outcome {
            Outcome::Pending => Some(false),
            Outcome::Final(_) => Some(true),
            Outcome::Closed => None,
        }
    }
}
