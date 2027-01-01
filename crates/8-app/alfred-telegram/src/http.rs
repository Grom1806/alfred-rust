//! Минимальный блокирующий HTTPS-клиент к `api.telegram.org`.
//!
//! HTTP/1.0 с `Connection: close`: сервер не шлёт chunked, тело читается до конца соединения.
//! Без сжатия и редиректов. Адрес с токеном собирается в момент запроса и нигде не хранится.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::error::TgError;
use crate::token::Token;

const HOST: &str = "api.telegram.org";
/// Предел ответа: обновления приходят небольшими пачками.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Предел заголовков ответа.
const MAX_HEAD: usize = 16 * 1024;

/// Как вызвать метод бота. Типаж позволяет подменить сеть в проверках.
pub trait Transport {
    /// POST `method` с JSON-телом; возвращает тело ответа при коде 200.
    ///
    /// # Errors
    /// Сеть, не-200, ответ не по протоколу.
    fn call(&self, method: &str, body: &str, patience: Duration) -> Result<Vec<u8>, TgError>;
}

/// Настоящий HTTPS.
#[derive(Debug)]
pub struct Https {
    token: Token,
}

impl Https {
    /// Клиент для бота с этим токеном.
    #[must_use]
    pub const fn new(token: Token) -> Self {
        Self { token }
    }
}

fn io_err(e: &std::io::Error) -> TgError {
    // Только вид ошибки: текст системы может содержать адрес.
    TgError::Io(format!("{:?}", e.kind()))
}

impl Transport for Https {
    fn call(&self, method: &str, body: &str, patience: Duration) -> Result<Vec<u8>, TgError> {
        if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(TgError::Protocol);
        }
        let addr = (HOST, 443)
            .to_socket_addrs()
            .map_err(|e| io_err(&e))?
            .next()
            .ok_or_else(|| TgError::Io("нет адреса".into()))?;
        let tcp =
            TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| io_err(&e))?;
        tcp.set_nodelay(true).map_err(|e| io_err(&e))?;
        tcp.set_read_timeout(Some(patience))
            .map_err(|e| io_err(&e))?;
        tcp.set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| io_err(&e))?;
        let connector =
            native_tls::TlsConnector::new().map_err(|_| TgError::Io("TLS не готов".into()))?;
        let mut tls = connector
            .connect(HOST, tcp)
            .map_err(|_| TgError::Io("TLS не установлен".into()))?;
        let mut head = format!(
            "POST /bot{}/{method} HTTP/1.0\r\nHost: {HOST}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.token.as_str(),
            body.len()
        )
        .into_bytes();
        head.extend_from_slice(body.as_bytes());
        tls.write_all(&head).map_err(|e| io_err(&e))?;
        // Заголовок с токеном больше не нужен.
        head.fill(0);
        let mut raw = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            match tls.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&chunk[..n]);
                    if raw.len() > MAX_BODY + MAX_HEAD {
                        return Err(TgError::TooLarge);
                    }
                }
                // Закрытие без close_notify после полного ответа бывает; решит разбор.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(io_err(&e)),
            }
        }
        parse_response(&raw)
    }
}

/// Отделяет тело от заголовков и проверяет код 200.
fn parse_response(raw: &[u8]) -> Result<Vec<u8>, TgError> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(TgError::Protocol)?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| TgError::Protocol)?;
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or(TgError::Protocol)?;
    if lines.any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:")) {
        return Err(TgError::Protocol);
    }
    if status != 200 {
        return Err(TgError::Status(status));
    }
    Ok(raw[end + 4..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_head_and_checks_status() {
        let ok = parse_response(b"HTTP/1.0 200 OK\r\nA: b\r\n\r\n{\"ok\":true}").unwrap();
        assert_eq!(ok, b"{\"ok\":true}");
        assert!(matches!(
            parse_response(b"HTTP/1.0 502 Bad\r\n\r\nx"),
            Err(TgError::Status(502))
        ));
        assert!(matches!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"),
            Err(TgError::Protocol)
        ));
        assert!(matches!(parse_response(b"junk"), Err(TgError::Protocol)));
    }
}
