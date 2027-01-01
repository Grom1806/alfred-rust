//! Второй распознаватель: тот же отрезок речи целиком, параллельно основному.
//!
//! Основной (`GigaAM`) идёт потоком и отдаёт финал сразу после конца фразы. Второй мнением
//! (whisper.cpp по HTTP) получает весь отрезок после конца фразы и работает в своём потоке:
//! основной путь его не ждёт. Кто хочет сравнить, забирает [`Pending`] и ждёт не дольше
//! своего предела; не успел, значит второго мнения нет.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use crate::numbers::whole_numbers;

/// Ответ второго распознавателя, который ещё может прийти.
pub struct Pending {
    rx: Receiver<Option<Box<str>>>,
    started: Instant,
    wanted: Option<Box<dyn Fn() + Send>>,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("started", &self.started)
            .finish_non_exhaustive()
    }
}

impl Pending {
    /// Пара: отправитель для рабочего потока и ожидание для вызывающего.
    #[must_use]
    pub fn channel() -> (Sender<Option<Box<str>>>, Self) {
        let (tx, rx) = channel();
        (
            tx,
            Self {
                rx,
                started: Instant::now(),
                wanted: None,
            },
        )
    }

    /// Сказать распознавателю, что ответа ждут: фразу без него не поняли.
    #[cfg(feature = "second-ear")]
    #[must_use]
    pub(crate) fn when_wanted(mut self, tell: impl Fn() + Send + 'static) -> Self {
        self.wanted = Some(Box::new(tell));
        self
    }

    /// Уже готовый ответ (для тестов и простых реализаций).
    #[must_use]
    pub fn ready(text: Option<&str>) -> Self {
        let (tx, p) = Self::channel();
        let _ = tx.send(text.map(Into::into));
        p
    }

    /// Сколько прошло с отправки отрезка.
    #[must_use]
    pub fn age(&self) -> Duration {
        self.started.elapsed()
    }

    /// Ждать ответ не дольше `limit`. `None` — не успел, ошибка или тишина.
    #[must_use]
    pub fn wait(&self, limit: Duration) -> Option<Box<str>> {
        if let Some(tell) = &self.wanted {
            tell();
        }
        match self.rx.recv_timeout(limit) {
            Ok(t) => t
                .filter(|t| !t.trim().is_empty())
                .map(|t| whole_numbers(&t).into()),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }
}

/// Второй распознаватель целых отрезков.
pub trait SecondRecognizer: Send {
    /// Отдать отрезок (PCM 16 бит, моно, 16 кГц) в работу. Не блокирует: работа идёт в своём потоке.
    fn submit(&mut self, pcm: &[i16]) -> Pending;
}

/// Наибольший ответ сервера, который читаем (защита от мусора).
const MAX_REPLY: u64 = 1 << 20;
/// Граница multipart: фиксированная строка, которой нет в звуке по построению (WAV не текст).
const BOUNDARY: &str = "----alfredear7Zq3Vx";

/// whisper.cpp сервер: `POST /inference`, поля `file` (WAV), `language`, `prompt`,
/// `response_format=json`; ответ `{"text": "..."}`. Только обычный HTTP: сервер локальный.
#[derive(Debug, Clone)]
pub struct WhisperHttp {
    addr: SocketAddr,
    host: Box<str>,
    path: Box<str>,
    language: Box<str>,
    prompt: Box<str>,
    timeout: Duration,
}

impl WhisperHttp {
    /// Клиент для адреса вида `http://127.0.0.1:8080` или `http://127.0.0.1:8080/inference`.
    /// `None`, если адрес не `http://` или не разрешился.
    #[must_use]
    pub fn from_url(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("http://")?;
        let (hostport, path) = rest
            .find('/')
            .map_or((rest, "/inference"), |i| (&rest[..i], &rest[i..]));
        // `localhost` в Windows даёт сначала `::1`, а сервер whisper слушает `127.0.0.1`.
        let addr = hostport
            .to_socket_addrs()
            .ok()?
            .min_by_key(std::net::SocketAddr::is_ipv6)?;
        Some(Self {
            addr,
            host: hostport.into(),
            path: path.into(),
            language: "ru".into(),
            prompt: "".into(),
            timeout: Duration::from_secs(5),
        })
    }

    /// Язык (код whisper, по умолчанию `ru`).
    #[must_use]
    pub fn with_language(mut self, lang: &str) -> Self {
        self.language = lang.into();
        self
    }

    /// Подсказка модели: слова, которые она должна писать как надо (названия программ, имена).
    #[must_use]
    pub fn with_prompt(mut self, prompt: &str) -> Self {
        self.prompt = prompt.into();
        self
    }

    /// Предел одного запроса целиком.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Тело запроса: multipart с WAV.
    fn body(&self, pcm: &[i16]) -> Vec<u8> {
        let mut b = Vec::with_capacity(pcm.len() * 2 + 512);
        let mut field = |name: &str, value: &str| {
            let _ = write!(
                b,
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
        };
        field("response_format", "json");
        field("temperature", "0.0");
        field("language", &self.language);
        if !self.prompt.is_empty() {
            field("prompt", &self.prompt);
        }
        let _ = write!(
            b,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"utt.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        );
        b.extend_from_slice(&wav(pcm));
        let _ = write!(b, "\r\n--{BOUNDARY}--\r\n");
        b
    }

    /// Один запрос, блокирующий; зовётся из рабочего потока.
    fn request(&self, pcm: &[i16]) -> Option<Box<str>> {
        let body = self.body(pcm);
        let mut s = TcpStream::connect_timeout(&self.addr, Duration::from_millis(500)).ok()?;
        s.set_read_timeout(Some(self.timeout)).ok()?;
        s.set_write_timeout(Some(self.timeout)).ok()?;
        let head = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: multipart/form-data; boundary={BOUNDARY}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.path,
            self.host,
            body.len()
        );
        s.write_all(head.as_bytes()).ok()?;
        s.write_all(&body).ok()?;
        let mut reply = Vec::new();
        s.take(MAX_REPLY).read_to_end(&mut reply).ok()?;
        text_of_reply(&reply)
    }
}

impl SecondRecognizer for WhisperHttp {
    fn submit(&mut self, pcm: &[i16]) -> Pending {
        let (tx, pending) = Pending::channel();
        let me = self.clone();
        let pcm = pcm.to_vec();
        // Поток на фразу: фраз мало, держать пул ради них дороже.
        std::thread::spawn(move || {
            let _ = tx.send(me.request(&pcm));
        });
        pending
    }
}

/// WAV: PCM 16 бит, моно, 16 кГц.
fn wav(pcm: &[i16]) -> Vec<u8> {
    let data = u32::try_from(pcm.len() * 2).unwrap_or(u32::MAX);
    let mut w = Vec::with_capacity(44 + pcm.len() * 2);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16_u32.to_le_bytes());
    w.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1_u16.to_le_bytes()); // моно
    w.extend_from_slice(&16_000_u32.to_le_bytes());
    w.extend_from_slice(&32_000_u32.to_le_bytes()); // байт в секунду
    w.extend_from_slice(&2_u16.to_le_bytes()); // выравнивание
    w.extend_from_slice(&16_u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

/// Текст из HTTP-ответа: статус 200 и поле `text` в JSON.
fn text_of_reply(reply: &[u8]) -> Option<Box<str>> {
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&reply[..split]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?;
    if status.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    let chunked = lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let raw = &reply[split + 4..];
    let body = if chunked { dechunk(raw)? } else { raw.to_vec() };
    json_text(std::str::from_utf8(&body).ok()?)
}

/// Склеить тело с `Transfer-Encoding: chunked`.
fn dechunk(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = raw.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&raw[..eol]).ok()?.trim(), 16).ok()?;
        raw = &raw[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(raw.get(..size)?);
        raw = raw.get(size + 2..)?;
    }
}

/// Значение строкового поля `"text"` верхнего уровня; разбирает экранирование JSON.
fn json_text(json: &str) -> Option<Box<str>> {
    let i = json.find("\"text\"")? + "\"text\"".len();
    let rest = json[i..].trim_start().strip_prefix(':')?.trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => match chars.next()? {
                'n' | 't' | 'r' => out.push(' '),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn json_text_handles_escapes_and_spaces() {
        assert_eq!(
            json_text(r#"{"text": " Открой \"блокнот\"\n"}"#).as_deref(),
            Some("Открой \"блокнот\"")
        );
        assert_eq!(
            json_text(r#"{"text":"\u043f\u0440\u0438\u0432\u0435\u0442"}"#).as_deref(),
            Some("привет")
        );
        assert_eq!(json_text(r#"{"text":"  "}"#), None);
        assert_eq!(json_text("{}"), None);
        assert_eq!(json_text(r#"{"text":"оборвано"#), None);
    }

    #[test]
    fn reply_parsing_status_and_chunked() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n{\"text\":\"\xd0\xb4\xd0\xb0\"}";
        assert_eq!(text_of_reply(ok).as_deref(), Some("да"));
        let bad = b"HTTP/1.1 500 Internal\r\n\r\n{\"text\":\"x\"}";
        assert_eq!(text_of_reply(bad), None);
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"text\"\r\n7\r\n:\"abc\"}\r\n0\r\n\r\n";
        assert_eq!(text_of_reply(chunked).as_deref(), Some("abc"));
        assert_eq!(text_of_reply("мусор".as_bytes()), None);
    }

    #[test]
    fn wav_header_is_valid() {
        let w = wav(&[1, -1, 2]);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(w.len(), 44 + 6);
    }

    #[test]
    fn url_parsing() {
        assert!(WhisperHttp::from_url("http://127.0.0.1:8080").is_some());
        let w = WhisperHttp::from_url("http://127.0.0.1:9/inference").unwrap();
        assert_eq!(&*w.path, "/inference");
        assert!(WhisperHttp::from_url("https://127.0.0.1:8080").is_none());
        assert!(WhisperHttp::from_url("ftp://x").is_none());
        assert!(WhisperHttp::from_url("").is_none());
    }

    /// Поддельный сервер whisper.cpp: читает запрос, отвечает JSON.
    fn fake_server(answer: &'static str) -> (SocketAddr, std::thread::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0_u8; 4096];
            // Читаем, пока не пришла закрывающая граница multipart.
            let end = format!("--{BOUNDARY}--\r\n");
            while !got.ends_with(end.as_bytes()) {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let body = format!("{{\"text\":\"{answer}\"}}");
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            got
        });
        (addr, h)
    }

    #[test]
    fn submit_round_trip_sends_wav_and_fields() {
        let (addr, server) = fake_server("открой блокнот");
        let mut w = WhisperHttp::from_url(&format!("http://{addr}"))
            .unwrap()
            .with_prompt("Блокнот, Хром");
        let p = w.submit(&[100, -100, 50]);
        assert_eq!(
            p.wait(Duration::from_secs(5)).as_deref(),
            Some("открой блокнот")
        );
        let req = server.join().unwrap();
        let text = String::from_utf8_lossy(&req);
        assert!(text.starts_with("POST /inference HTTP/1.1"));
        assert!(text.contains("name=\"response_format\"\r\n\r\njson"));
        assert!(text.contains("name=\"language\"\r\n\r\nru"));
        assert!(text.contains("name=\"prompt\"\r\n\r\nБлокнот, Хром"));
        assert!(text.contains("filename=\"utt.wav\""));
        assert!(req.windows(4).any(|w| w == b"RIFF"));
    }

    #[test]
    fn dead_server_gives_none_quickly() {
        // Порт, на котором никто не слушает: соединение отказывает сразу.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        let mut w = WhisperHttp::from_url(&format!("http://{addr}")).unwrap();
        let p = w.submit(&[1, 2, 3]);
        assert_eq!(p.wait(Duration::from_secs(3)), None);
    }

    #[test]
    fn pending_ready_and_timeout() {
        assert_eq!(
            Pending::ready(Some("да")).wait(Duration::ZERO).as_deref(),
            Some("да")
        );
        assert_eq!(Pending::ready(None).wait(Duration::ZERO), None);
        let (_tx, p) = Pending::channel();
        assert_eq!(p.wait(Duration::from_millis(10)), None);
    }
}
