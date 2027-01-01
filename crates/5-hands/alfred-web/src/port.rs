//! Файл `DevToolsActivePort` в профиле Chrome: первая строка порт, вторая путь к браузерному сокету.

use crate::error::WebError;

/// Куда подключаться по CDP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugEndpoint {
    /// Порт на 127.0.0.1.
    pub port: u16,
    /// Путь вида `/devtools/browser/<uuid>`.
    pub path: Box<str>,
}

impl DebugEndpoint {
    /// Полный адрес WebSocket (только локальный).
    pub fn ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}{}", self.port, self.path)
    }
}

/// Разобрать содержимое файла `DevToolsActivePort`.
pub fn parse_devtools_active_port(content: &str) -> Result<DebugEndpoint, WebError> {
    let mut lines = content.lines().map(str::trim);
    let port: u16 = lines
        .next()
        .and_then(|l| l.parse().ok())
        .filter(|p| *p != 0)
        .ok_or(WebError::Protocol("DevToolsActivePort: порт"))?;
    let path = lines
        .next()
        .filter(|p| {
            p.starts_with("/devtools/browser/")
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'))
        })
        .ok_or(WebError::Protocol("DevToolsActivePort: путь"))?;
    Ok(DebugEndpoint {
        port,
        path: path.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_port_and_path() {
        let e = parse_devtools_active_port("9222\n/devtools/browser/ab12-cd34\n").unwrap();
        assert_eq!(e.port, 9222);
        assert_eq!(e.ws_url(), "ws://127.0.0.1:9222/devtools/browser/ab12-cd34");
        assert!(parse_devtools_active_port("51234\r\n/devtools/browser/x\r\n").is_ok());
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "abc\n/devtools/browser/x",
            "0\n/devtools/browser/x",
            "9222\n",
            "9222\n/other/x",
            "9222\n/devtools/browser/x y",
            "9222\n/devtools/browser/../x?a",
            "99999\n/devtools/browser/x",
        ] {
            assert!(parse_devtools_active_port(bad).is_err(), "{bad:?}");
        }
    }
}
