//! Минимальный блокирующий HTTP/1.1 клиент для потокового POST: ровно то, что нужно SSE.
//!
//! Без keep-alive (`Connection: close`), без редиректов, без сжатия. Разбор ответа
//! «проталкиваемый»: куски байт подаются как придут, поэтому таймаут чтения посреди
//! строки или фрагмента ничего не теряет.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use crate::error::ModelError;

/// Разобранный базовый адрес.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Url {
    pub(crate) tls: bool,
    pub(crate) host: String,
    pub(crate) port: u16,
    /// Путь без хвостового `/`, может быть пустым.
    pub(crate) path: String,
}

impl Url {
    /// Разбирает `http(s)://host[:port][/path]`. Имя пользователя в адресе запрещено.
    pub(crate) fn parse(s: &str) -> Result<Self, ModelError> {
        let (tls, rest) = if let Some(r) = s.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = s.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(ModelError::BadUrl);
        };
        let (auth, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
        if auth.is_empty() || auth.contains('@') || path.contains(['\r', '\n', ' ']) {
            return Err(ModelError::BadUrl);
        }
        let default = if tls { 443 } else { 80 };
        let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
            let (h, tail) = v6.split_once(']').ok_or(ModelError::BadUrl)?;
            let port = match tail.strip_prefix(':') {
                Some(p) => p.parse().map_err(|_| ModelError::BadUrl)?,
                None if tail.is_empty() => default,
                None => return Err(ModelError::BadUrl),
            };
            (h, port)
        } else if let Some((h, p)) = auth.rsplit_once(':') {
            (h, p.parse().map_err(|_| ModelError::BadUrl)?)
        } else {
            (auth, default)
        };
        if host.is_empty() {
            return Err(ModelError::BadUrl);
        }
        Ok(Self {
            tls,
            host: host.to_owned(),
            port,
            path: path.trim_end_matches('/').to_owned(),
        })
    }

    /// Адрес с добавленным путём `suffix` (начинается с `/`).
    pub(crate) fn join(&self, suffix: &str) -> String {
        format!("{}{suffix}", self.path)
    }
}

/// Соединение: открытое или поверх TLS.
pub(crate) enum Conn {
    Plain(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

/// Подключиться к первому ответившему адресу имени. `localhost` в Windows даёт сначала `::1`, а
/// локальные серверы (LM Studio, Ollama) слушают `127.0.0.1`: по одному первому адресу они
/// выглядели бы выключенными. Поэтому сначала IPv4.
fn dial(url: &Url, wait: Duration) -> Result<TcpStream, ModelError> {
    let mut addrs: Vec<_> = (url.host.as_str(), url.port).to_socket_addrs()?.collect();
    addrs.sort_by_key(std::net::SocketAddr::is_ipv6);
    let mut last = ModelError::BadUrl;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, wait) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last = e.into(),
        }
    }
    Err(last)
}

impl Conn {
    /// Подключается; чтение с шагом `step`, чтобы отмена замечалась быстро.
    pub(crate) fn connect(url: &Url, step: Duration) -> Result<Self, ModelError> {
        Self::connect_within(url, step, Duration::from_secs(5), Duration::from_secs(10))
    }

    /// То же со своими пределами: `dial_wait` на каждый адрес, `tls_wait` на рукопожатие.
    fn connect_within(
        url: &Url,
        step: Duration,
        dial_wait: Duration,
        tls_wait: Duration,
    ) -> Result<Self, ModelError> {
        let tcp = dial(url, dial_wait)?;
        tcp.set_nodelay(true)?;
        tcp.set_write_timeout(Some(tls_wait))?;
        if !url.tls {
            tcp.set_read_timeout(Some(step))?;
            return Ok(Self::Plain(tcp));
        }
        tcp.set_read_timeout(Some(tls_wait))?;
        let connector = native_tls::TlsConnector::new()
            .map_err(|e| ModelError::Io(std::io::Error::other(e)))?;
        let tls = connector
            .connect(&url.host, tcp)
            .map_err(|e| ModelError::Io(std::io::Error::other(e.to_string())))?;
        tls.get_ref().set_read_timeout(Some(step))?;
        Ok(Self::Tls(Box::new(tls)))
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

/// Собирает запрос POST с JSON-телом; `accept` это вид ответа. Заголовки без переводов строк
/// (проверяет вызывающий).
pub(crate) fn build_post(
    url: &Url,
    path: &str,
    accept: &str,
    headers: &[(impl AsRef<str>, impl AsRef<str>)],
    body: &str,
) -> Vec<u8> {
    let mut r = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: {accept}\r\nConnection: close\r\nContent-Length: {}\r\n",
        url.join(path),
        url.host,
        body.len()
    );
    for (k, v) in headers {
        r.push_str(k.as_ref());
        r.push_str(": ");
        r.push_str(v.as_ref());
        r.push_str("\r\n");
    }
    r.push_str("\r\n");
    r.push_str(body);
    r.into_bytes()
}

/// Ответ открытой службы длиннее не бывает.
const MAX_FETCH: usize = 256 * 1024;
/// Как часто [`fetch`] и [`post`] смотрят на срок и отмену.
const STEP: Duration = Duration::from_millis(100);

/// Короткий GET к открытой службе без ключа: тело ответа 200 целиком. Перенаправления не
/// выполняются, `cancelled` спрашивается несколько раз в секунду.
///
/// # Errors
/// Сеть, другой код ответа, не успели за `wait` или ответ слишком длинный.
pub fn fetch(
    address: &str,
    wait: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, ModelError> {
    let url = Url::parse(address)?;
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        url.path, url.host
    );
    exchange(&url, request.as_bytes(), wait, cancelled)
}

/// То же с телом JSON. Ответ приходит как JSON или как события SSE: что из двух, решает служба.
///
/// # Errors
/// Как у [`fetch`].
pub fn post(
    address: &str,
    headers: &[(&str, &str)],
    body: &str,
    wait: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, ModelError> {
    let url = Url::parse(address)?;
    let request = build_post(
        &url,
        "",
        "application/json, text/event-stream",
        headers,
        body,
    );
    exchange(&url, &request, wait, cancelled)
}

fn exchange(
    url: &Url,
    request: &[u8],
    wait: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, ModelError> {
    let late = || ModelError::Io(std::io::ErrorKind::TimedOut.into());
    let started = Instant::now();
    // Имя, соединение и TLS ждут системных сроков, до четверти минуты и без отмены: в своём потоке,
    // который доживёт сам, а хозяин своё «стоп» получит сразу.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let to = url.clone();
    let quick = Duration::from_millis(1500);
    std::thread::Builder::new()
        .name("fetch-connect".into())
        .spawn(move || {
            let _ = tx.send(Conn::connect_within(&to, STEP, quick, quick));
        })?;
    let mut conn = loop {
        match rx.recv_timeout(STEP) {
            Ok(conn) => break conn?,
            Err(RecvTimeoutError::Timeout) if started.elapsed() <= wait && !cancelled() => {}
            Err(_) => return Err(late()),
        }
    };
    conn.write_all(request)?;
    let (mut parser, mut body, mut buf) = (ResponseParser::new(), Vec::new(), [0_u8; 8192]);
    while !parser.is_end() {
        if started.elapsed() > wait || cancelled() || body.len() > MAX_FETCH {
            return Err(late());
        }
        match conn.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => parser.feed(&buf[..n], &mut body)?,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    if parser.status() != Some(200) {
        return Err(ModelError::BadUrl);
    }
    String::from_utf8(body).map_err(|e| ModelError::Io(std::io::Error::other(e)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Head,
    Identity,
    ChunkSize,
    ChunkData(usize),
    ChunkCrlf(u8),
    End,
}

/// Проталкиваемый разбор ответа: статус, заголовки, тело (обычное или chunked).
#[derive(Debug)]
pub(crate) struct ResponseParser {
    phase: Phase,
    head: Vec<u8>,
    line: Vec<u8>,
    status: Option<u16>,
    chunked: bool,
}

/// Предел заголовков ответа.
const MAX_HEAD: usize = 16 * 1024;

impl ResponseParser {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::Head,
            head: Vec::new(),
            line: Vec::new(),
            status: None,
            chunked: false,
        }
    }

    /// Код ответа, когда заголовки уже прочитаны.
    pub(crate) fn status(&self) -> Option<u16> {
        self.status
    }

    /// Тело закончилось по протоколу (последний фрагмент chunked).
    pub(crate) fn is_end(&self) -> bool {
        self.phase == Phase::End
    }

    /// Подаёт байты; байты тела дописываются в `out`.
    pub(crate) fn feed(&mut self, mut data: &[u8], out: &mut Vec<u8>) -> Result<(), ModelError> {
        while !data.is_empty() {
            match self.phase {
                Phase::Head => {
                    let before = self.head.len();
                    self.head.extend_from_slice(data);
                    let Some(end) = find(&self.head, b"\r\n\r\n") else {
                        if self.head.len() > MAX_HEAD {
                            return Err(ModelError::BadUrl);
                        }
                        return Ok(());
                    };
                    let consumed = end + 4 - before;
                    self.parse_head(end)?;
                    self.head.clear();
                    data = &data[consumed..];
                }
                Phase::Identity => {
                    out.extend_from_slice(data);
                    return Ok(());
                }
                Phase::End => return Ok(()),
                Phase::ChunkSize => {
                    let Some(i) = data.iter().position(|&b| b == b'\n') else {
                        self.line.extend_from_slice(data);
                        if self.line.len() > 64 {
                            return Err(ModelError::BadUrl);
                        }
                        return Ok(());
                    };
                    self.line.extend_from_slice(&data[..i]);
                    data = &data[i + 1..];
                    let size = parse_chunk_size(&self.line)?;
                    self.line.clear();
                    self.phase = if size == 0 {
                        Phase::End
                    } else {
                        Phase::ChunkData(size)
                    };
                }
                Phase::ChunkData(left) => {
                    let n = left.min(data.len());
                    out.extend_from_slice(&data[..n]);
                    data = &data[n..];
                    self.phase = if left == n {
                        Phase::ChunkCrlf(2)
                    } else {
                        Phase::ChunkData(left - n)
                    };
                }
                Phase::ChunkCrlf(k) => {
                    let n = usize::from(k).min(data.len());
                    data = &data[n..];
                    // n <= 2, приведение безопасно.
                    #[allow(clippy::cast_possible_truncation)]
                    let left = k - n as u8;
                    self.phase = if left == 0 {
                        Phase::ChunkSize
                    } else {
                        Phase::ChunkCrlf(left)
                    };
                }
            }
        }
        Ok(())
    }

    fn parse_head(&mut self, end: usize) -> Result<(), ModelError> {
        let text = String::from_utf8_lossy(&self.head[..end]).into_owned();
        let mut lines = text.split("\r\n");
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .ok_or(ModelError::BadUrl)?;
        self.status = Some(status);
        self.chunked = lines.any(|l| {
            l.split_once(':').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("transfer-encoding")
                    && v.trim().eq_ignore_ascii_case("chunked")
            })
        });
        self.phase = if self.chunked {
            Phase::ChunkSize
        } else {
            Phase::Identity
        };
        Ok(())
    }
}

fn parse_chunk_size(line: &[u8]) -> Result<usize, ModelError> {
    let s = std::str::from_utf8(line).map_err(|_| ModelError::BadUrl)?;
    let hex = s.split(';').next().unwrap_or("").trim();
    usize::from_str_radix(hex, 16).map_err(|_| ModelError::BadUrl)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_variants() {
        let u = Url::parse("http://127.0.0.1:11434/v1/").unwrap_or_else(|_| unreachable!());
        assert_eq!(
            (u.tls, u.host.as_str(), u.port, u.path.as_str()),
            (false, "127.0.0.1", 11434, "/v1")
        );
        let u = Url::parse("https://api.example.com").unwrap_or_else(|_| unreachable!());
        assert_eq!((u.tls, u.port, u.path.as_str()), (true, 443, ""));
        assert!(Url::parse("ftp://x").is_err());
        assert!(Url::parse("http://user@x/").is_err());
        assert!(Url::parse("http://:80/").is_err());
    }

    #[test]
    fn a_silent_service_does_not_outlast_the_deadline() {
        // Соединение принято, а TLS молчит.
        let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|_| unreachable!());
        let port = quiet.local_addr().map_or(0, |a| a.port());
        let started = Instant::now();
        let got = fetch(
            &format!("https://127.0.0.1:{port}/x"),
            Duration::from_millis(300),
            &|| false,
        );
        assert!(got.is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    fn feed_all(p: &mut ResponseParser, parts: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in parts {
            p.feed(c, &mut out).unwrap_or_else(|_| unreachable!());
        }
        out
    }

    #[test]
    fn identity_body_split_head() {
        let mut p = ResponseParser::new();
        let out = feed_all(&mut p, &[b"HTTP/1.1 200 OK\r\nA: b\r", b"\n\r\nhel", b"lo"]);
        assert_eq!(p.status(), Some(200));
        assert_eq!(out, b"hello");
    }

    #[test]
    fn chunked_body_in_odd_pieces() {
        let mut p = ResponseParser::new();
        let out = feed_all(
            &mut p,
            &[
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r",
                b"\nhel",
                b"lo\r",
                b"\n6;x=1\r\n world\r\n0\r\n\r\n",
            ],
        );
        assert_eq!(out, b"hello world");
        assert!(p.is_end());
    }

    #[test]
    fn request_has_length_and_headers() {
        let u = Url::parse("http://h:1/v1").unwrap_or_else(|_| unreachable!());
        let headers = [("X-A", "1")];
        let r = build_post(&u, "/chat/completions", "text/plain", &headers, "{}");
        let s = String::from_utf8_lossy(&r).into_owned();
        assert!(s.starts_with("POST /v1/chat/completions HTTP/1.1\r\nHost: h\r\n"));
        assert!(s.contains("Accept: text/plain\r\n"));
        assert!(s.contains("Content-Length: 2\r\n") && s.contains("X-A: 1\r\n"));
        assert!(s.ends_with("\r\n\r\n{}"));
    }

    #[test]
    fn a_posted_question_brings_the_body_and_a_refusal_is_an_error() {
        for (status, ok) in [("200 OK", true), ("429 Too Many Requests", false)] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|_| unreachable!());
            let port = l.local_addr().map_or(0, |a| a.port());
            let service = std::thread::spawn(move || {
                let (mut conn, _) = l.accept().unwrap_or_else(|_| unreachable!());
                let (mut seen, mut buf) = (Vec::new(), [0_u8; 1024]);
                while !seen.ends_with(b"{\"q\":1}") {
                    let n = conn.read(&mut buf).unwrap_or(0);
                    assert!(n > 0, "запрос пришёл не весь");
                    seen.extend_from_slice(&buf[..n]);
                }
                let _ = write!(conn, "HTTP/1.1 {status}\r\n\r\nнашлось");
            });
            let address = format!("http://127.0.0.1:{port}/search");
            let got = post(&address, &[], "{\"q\":1}", Duration::from_secs(5), &|| {
                false
            });
            assert_eq!(got.ok().as_deref(), ok.then_some("нашлось"));
            assert!(service.join().is_ok());
        }
    }
}
