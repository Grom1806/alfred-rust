//! Безопасные адреса: только http/https, ключ «источник + путь», адреса поиска.

use std::fmt::Write;

use crate::error::WebError;

const MAX_URL: usize = 2048;
const MAX_QUERY: usize = 500;

/// Разобранный http(s)-адрес (только то, что нужно для сравнения вкладок).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpUrl {
    https: bool,
    host: Box<str>,
    port: u16,
    path: Box<str>,
}

impl HttpUrl {
    /// Хост в нижнем регистре.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Ключ вкладки: источник (схема, хост, порт) и путь без запроса и якоря.
    pub fn page_key(&self) -> String {
        let path = self.path.trim_end_matches('/');
        format!(
            "{}://{}:{}{}",
            if self.https { "https" } else { "http" },
            self.host,
            self.port,
            path
        )
    }
}

/// Разобрать адрес; всё, кроме http/https, отклоняется (`javascript:`, `file:`, `data:` и т.д.).
pub fn parse_http(raw: &str) -> Result<HttpUrl, WebError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(WebError::BadInput("пустой адрес"));
    }
    if raw.len() > MAX_URL {
        return Err(WebError::TooLong);
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(WebError::UnsafeUrl("пробелы или управляющие символы"));
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(WebError::UnsafeUrl("не http/https"));
    };
    let https = if scheme.eq_ignore_ascii_case("https") {
        true
    } else if scheme.eq_ignore_ascii_case("http") {
        false
    } else {
        return Err(WebError::UnsafeUrl("не http/https"));
    };
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(auth_end);
    if authority.contains('@') {
        return Err(WebError::UnsafeUrl("логин в адресе"));
    }
    let (host, port) = split_host_port(authority, https)?;
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = &tail[..path_end];
    Ok(HttpUrl {
        https,
        host: host.to_ascii_lowercase().into(),
        port,
        path: if path.is_empty() { "/" } else { path }.into(),
    })
}

fn split_host_port(authority: &str, https: bool) -> Result<(&str, u16), WebError> {
    let default = if https { 443 } else { 80 };
    let (host, port_str) = if authority.starts_with('[') {
        let end = authority
            .find(']')
            .ok_or(WebError::UnsafeUrl("адрес хоста"))?;
        let after = &authority[end + 1..];
        (&authority[..=end], after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return Err(WebError::UnsafeUrl("пустой хост"));
    }
    let port = match port_str {
        None => default,
        Some(p) => p.parse().map_err(|_| WebError::UnsafeUrl("порт"))?,
    };
    Ok((host, port))
}

/// Поисковая система.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchEngine {
    /// Google (по умолчанию).
    #[default]
    Google,
    /// Поиск по `YouTube`.
    YouTube,
    /// Яндекс.
    Yandex,
    /// Bing.
    Bing,
    /// `DuckDuckGo`.
    DuckDuckGo,
}

/// Адрес результатов поиска. Запрос кодируется, пустой и слишком длинный отклоняются.
pub fn search_url(engine: SearchEngine, query: &str) -> Result<String, WebError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(WebError::BadInput("пустой запрос"));
    }
    if query.chars().count() > MAX_QUERY {
        return Err(WebError::TooLong);
    }
    if query.chars().any(char::is_control) {
        return Err(WebError::BadInput("запрос"));
    }
    let base = match engine {
        SearchEngine::Google => "https://www.google.com/search?q=",
        SearchEngine::YouTube => "https://www.youtube.com/results?search_query=",
        SearchEngine::Yandex => "https://yandex.ru/search/?text=",
        SearchEngine::Bing => "https://www.bing.com/search?q=",
        SearchEngine::DuckDuckGo => "https://duckduckgo.com/?q=",
    };
    let mut out = String::with_capacity(base.len() + query.len() * 3);
    out.push_str(base);
    for b in query.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_schemes_refused() {
        for u in [
            "javascript:alert(1)",
            "file:///C:/x",
            "data:text/html,hi",
            "ftp://x.org/",
            "chrome://settings",
            "about:blank",
            "blob:https://a.com/1",
            "JaVaScRiPt://x",
        ] {
            assert!(matches!(parse_http(u), Err(WebError::UnsafeUrl(_))), "{u}");
        }
    }

    #[test]
    fn rejects_userinfo_spaces_and_empty_host() {
        assert!(parse_http("https://user:pw@evil.com/").is_err());
        assert!(parse_http("https://a.com/ b").is_err());
        assert!(parse_http("https:///x").is_err());
        assert!(parse_http("https://a.com:99999/").is_err());
        assert!(parse_http("").is_err());
    }

    #[test]
    fn page_key_ignores_query_fragment_case_and_default_port() {
        let a = parse_http("HTTPS://Example.COM/a/b/?x=1#top").unwrap();
        let b = parse_http("https://example.com:443/a/b").unwrap();
        assert_eq!(a.page_key(), b.page_key());
        let c = parse_http("https://example.com/a/c").unwrap();
        assert_ne!(a.page_key(), c.page_key());
        let http = parse_http("http://example.com/a/b").unwrap();
        assert_ne!(a.page_key(), http.page_key());
        assert_eq!(
            parse_http("https://a.com").unwrap().page_key(),
            "https://a.com:443"
        );
        assert_eq!(
            parse_http("https://a.com/").unwrap().page_key(),
            "https://a.com:443"
        );
    }

    #[test]
    fn ipv6_host() {
        let u = parse_http("http://[::1]:8080/x").unwrap();
        assert_eq!(u.page_key(), "http://[::1]:8080/x");
    }

    #[test]
    fn search_urls_encoded() {
        assert_eq!(
            search_url(SearchEngine::Google, "погода в Москве").unwrap(),
            "https://www.google.com/search?q=%D0%BF%D0%BE%D0%B3%D0%BE%D0%B4%D0%B0%20%D0%B2%20%D0%9C%D0%BE%D1%81%D0%BA%D0%B2%D0%B5"
        );
        assert_eq!(
            search_url(SearchEngine::YouTube, "a&b=c").unwrap(),
            "https://www.youtube.com/results?search_query=a%26b%3Dc"
        );
        assert!(
            search_url(SearchEngine::Yandex, "x y")
                .unwrap()
                .starts_with("https://yandex.ru/search/?text=x%20y")
        );
        assert!(search_url(SearchEngine::Google, "  ").is_err());
        assert!(search_url(SearchEngine::Google, &"a".repeat(501)).is_err());
    }

    #[test]
    fn search_urls_pass_safety() {
        let u = search_url(SearchEngine::Google, "x").unwrap();
        assert!(parse_http(&u).is_ok());
    }
}
