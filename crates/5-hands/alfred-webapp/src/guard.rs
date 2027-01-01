//! Где Альфреду можно учиться. Чужие сайты, магазины и учётные записи хозяина без его слова не
//! трогаются: по умолчанию разрешена только своя машина.

use alfred_web::parse_http;

/// Как далеко можно заходить на сайте.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Нельзя ничего.
    None,
    /// Можно открывать страницы и читать (обход), ничего не меняя. Своя машина по умолчанию.
    Read,
    /// Можно пробовать на пробных данных: заполнять и сохранять. Только площадка, названная хозяином.
    Practice,
}

/// Разрешения на сайты: учебные площадки и сайты, на которые хозяин сказал «читай».
#[derive(Debug, Clone, Default)]
pub struct Guard {
    read: Vec<String>,
    practice: Vec<String>,
}

/// Источник адреса в одном виде: `схема://хост:порт`, регистр не важен. `None`: не http(s).
#[must_use]
pub fn origin_of(url: &str) -> Option<String> {
    let key = parse_http(url).ok()?.page_key();
    let end = key.match_indices('/').nth(2).map_or(key.len(), |x| x.0);
    Some(key[..end].to_lowercase())
}

/// Хост сайта в том виде, как его хранит книга сайтов (`location.host`: порт только нестандартный).
#[must_use]
pub fn host_of(url: &str) -> Option<String> {
    let origin = origin_of(url)?;
    let (scheme, rest) = origin.split_once("://")?;
    let default = if scheme == "https" { ":443" } else { ":80" };
    Some(rest.strip_suffix(default).unwrap_or(rest).to_owned())
}

impl Guard {
    /// Только своя машина.
    #[must_use]
    pub fn local_only() -> Self {
        Self::default()
    }

    /// Хозяин разрешил читать этот сайт (хост). Менять на нём Альфред всё равно не будет.
    #[must_use]
    pub fn allow_read(mut self, host: &str) -> Self {
        let h = host.trim().to_lowercase();
        if !h.is_empty() && !self.read.contains(&h) {
            self.read.push(h);
        }
        self
    }

    /// Хозяин назвал эту площадку (`хост:порт`) учебной: на ней можно пробовать и сохранять.
    /// Остальное местное (его сайты в разработке, панели программ, роутер) не выше чтения.
    #[must_use]
    pub fn allow_practice(mut self, origin: &str) -> Self {
        if let Some(o) = origin_of(origin).or_else(|| origin_of(&format!("http://{origin}")))
            && !self.practice.contains(&o)
        {
            self.practice.push(o);
        }
        self
    }

    /// Что можно на этом адресе.
    #[must_use]
    pub fn reach(&self, url: &str) -> Reach {
        let Ok(u) = parse_http(url) else {
            return Reach::None;
        };
        let host = u.host().to_lowercase();
        let origin = origin_of(url).unwrap_or_default();
        if self.practice.contains(&origin) && is_local(&host) {
            Reach::Practice
        } else if is_local(&host) || self.read.contains(&host) {
            Reach::Read
        } else {
            Reach::None
        }
    }
}

/// Своя машина: петля, `localhost` и учебные имена `.test` и `.localhost`.
fn is_local(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']);
    h == "localhost"
        || h == "::1"
        || h.ends_with(".localhost")
        || h.to_ascii_lowercase().ends_with(".test")
        || h.parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_key_drops_default_ports_only() {
        assert_eq!(
            host_of("https://Shop.example/wp-admin/").as_deref(),
            Some("shop.example")
        );
        assert_eq!(
            host_of("http://127.0.0.1:8101/a").as_deref(),
            Some("127.0.0.1:8101")
        );
        assert_eq!(host_of("ftp://x"), None);
    }

    #[test]
    fn only_local_practices_and_owner_grants_read_never_practice() {
        let g = Guard::local_only()
            .allow_read("shop.example.com")
            .allow_practice("127.0.0.1:8080");
        assert_eq!(g.reach("http://127.0.0.1:8080/admin"), Reach::Practice);
        // другой порт той же машины: может быть настоящая программа хозяина
        assert_eq!(g.reach("http://127.0.0.1:9090/admin"), Reach::Read);
        assert_eq!(g.reach("http://localhost/x"), Reach::Read);
        assert_eq!(g.reach("https://wp.test/"), Reach::Read);
        assert_eq!(
            origin_of("HTTP://LocalHost/a"),
            origin_of("http://localhost:80/b")
        );
        assert_eq!(g.reach("https://shop.example.com/admin"), Reach::Read);
        assert_eq!(g.reach("https://evil.com/?h=localhost"), Reach::None);
        assert_eq!(g.reach("https://localhost.evil.com/"), Reach::None);
        assert_eq!(g.reach("file:///etc/passwd"), Reach::None);
    }
}
