//! Адрес сайта или отправителя: от него зависит, предлагать ли код.

use std::fmt;

use alfred_app_maps::{secret_guard, title_guards};
use alfred_domain::Guard;

/// Начала адреса, под которыми сайты держат вход. Другой поддомен может принадлежать чужому
/// человеку: `кто-то.blogspot.com` пишет не хозяин `blogspot.com`.
const DOORS: &[&str] = &[
    "www", "m", "login", "signin", "logon", "accounts", "account", "auth", "id", "sso", "secure",
    "my", "app", "web",
];

/// Узел строчными латинскими буквами: `github.com`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site(Box<str>);

/// Схема, под которой карману называют программу: `app://steam.exe`.
const APP: &str = "app";
/// Сайтов с таким окончанием нет.
const EXE: &str = ".exe";

impl Site {
    /// Программа на этом ПК, а не сайт.
    #[must_use]
    pub fn is_app(&self) -> bool {
        self.0.ends_with(EXE)
    }

    /// Как назвать хозяину: `github.com`, `steam`.
    #[must_use]
    pub fn shown(&self) -> &str {
        self.0.strip_suffix(EXE).unwrap_or(&self.0)
    }

    /// Сайт страницы или программа (`app://steam.exe`). Только `https` и своя машина: по `http` введённое видно по дороге.
    #[must_use]
    pub fn of_page(url: &str) -> Option<Self> {
        let (scheme, rest) = url.trim().split_once("://")?;
        if scheme == APP {
            return Self::host(rest).filter(Self::is_app);
        }
        let place = rest.split(['/', '?', '#', '\\']).next()?;
        let place = place.rsplit('@').next()?;
        let host = match place.rsplit_once(':') {
            Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
            _ => place,
        };
        let local = matches!(host, "localhost" | "127.0.0.1");
        let safe =
            scheme.eq_ignore_ascii_case("https") || (local && scheme.eq_ignore_ascii_case("http"));
        if local && safe {
            return Some(Self(host.into()));
        }
        safe.then(|| Self::host(host))?
    }

    /// Сайт отправителя письма: `GitHub <noreply@github.com>`. Имя перед адресом пишет кто угодно,
    /// поэтому оно не в счёт.
    #[must_use]
    pub fn of_sender(from: &str) -> Option<Self> {
        let address = from.rsplit_once('<').map_or(from, |(_, a)| a);
        let address = address.trim().trim_end_matches('>');
        Self::host(address.rsplit_once('@')?.1)
    }

    fn host(host: &str) -> Option<Self> {
        let low = host.trim_end_matches('.').to_ascii_lowercase();
        let plain = low
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        (plain && low.len() <= 253 && low.contains('.') && !low.split('.').any(str::is_empty))
            .then(|| Self(low.into_boxed_str()))
    }

    /// Узел текстом.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Один ли это хозяин: письмо от `email.github.com` подходит к `github.com`, письмо от
    /// `google.com` к `accounts.google.com`, но не к `sites.google.com`.
    pub(crate) fn wrote_for(&self, page: &Self) -> bool {
        let under = |long: &str, short: &str| {
            long.strip_suffix(short)
                .and_then(|sub| sub.strip_suffix('.'))
                .map(str::to_owned)
        };
        let (from, page) = (page_root(self.as_str()), page_root(page.as_str()));
        from == page || under(from, page).is_some()
    }

    /// Один ли это сайт для хозяина: `www.dhl.de` и `accounts.dhl.de`, но не `shop.dhl.de`.
    #[must_use]
    pub fn same_home(&self, other: &Self) -> bool {
        page_root(self.as_str()) == page_root(other.as_str())
    }

    /// Назван ли сайт в тексте письма: «Steam» и `store.steampowered.com`. Имя пишет кто угодно,
    /// поэтому это только порядок, что предложить первым, а не доказательство.
    #[must_use]
    pub fn named_in(&self, text: &str) -> bool {
        const SHORT: usize = 4;
        let host = page_root(self.as_str());
        let main = host.split('.').max_by_key(|p| p.len()).unwrap_or(host);
        let low = text.to_lowercase();
        low.split(|c: char| !c.is_alphanumeric()).any(|w| {
            let long = w.chars().count() >= SHORT && main.len() >= SHORT;
            w == main || (long && (main.starts_with(w) || w.starts_with(main)))
        })
    }

    /// Деньги ли это, по адресу и подписи рядом (заголовок страницы, тема письма).
    pub(crate) fn is_money(&self, title: &str) -> bool {
        about_money(self.as_str()) || title_guards(title).contains(&Guard::Bank)
    }
}

/// Банк или платёжный сервис по имени.
pub(crate) fn about_money(name: &str) -> bool {
    secret_guard(&name.to_lowercase()) == Some(Guard::Bank)
        || title_guards(name).contains(&Guard::Bank)
}

/// Узел без «двери» спереди: `accounts.google.com` это `google.com`.
fn page_root(host: &str) -> &str {
    match host.split_once('.') {
        Some((door, rest)) if DOORS.contains(&door) && rest.contains('.') && !is_zone(rest) => rest,
        _ => host,
    }
}

/// Общая зона вроде `co.uk` или `com.br`: в ней `login.co.uk` и `amazon.co.uk` чужие друг другу.
fn is_zone(host: &str) -> bool {
    const SECOND: &[&str] = &[
        "co", "com", "net", "org", "gov", "edu", "ac", "ne", "or", "msk", "spb",
    ];
    host.split_once('.')
        .is_some_and(|(second, top)| top.len() == 2 && SECOND.contains(&second))
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Site;

    #[test]
    fn a_code_fits_only_the_site_that_sent_it() {
        for (from, page, fits) in [
            ("GitHub <noreply@github.com>", "https://github.com/x", true),
            ("a@email.github.com", "https://github.com", true),
            (
                "no@accounts.google.com",
                "https://accounts.google.com/v3",
                true,
            ),
            ("no@google.com", "https://accounts.google.com:443/", true),
            ("no@google.com", "https://sites.google.com/view/x", false),
            ("no@github.com", "https://github.com.evil.example/", false),
            ("no@github.com", "https://github.com@evil.example/", false),
            ("no@github.com", "https://evilgithub.com/", false),
            ("no@amazon.co.uk", "https://login.co.uk/", false),
            ("no@dhl.de", "https://login.dhl.de/", true),
            ("no@amazon.co.uk", "https://www.amazon.co.uk/", true),
            ("github.com <x@evil.example>", "https://github.com/", false),
        ] {
            let sender = Site::of_sender(from);
            let page = Site::of_page(page);
            let got = sender.zip(page).map(|(s, p)| s.wrote_for(&p));
            assert_eq!(got, Some(fits), "{from}");
        }
        for url in [
            "http://github.com",
            "app://github.com",
            "https://gıthub.com",
            "file:///c:/a",
            "https://",
        ] {
            assert_eq!(Site::of_page(url), None, "{url}");
        }
    }

    #[test]
    fn the_doors_of_one_site_are_one_home() {
        for (one, other, same) in [
            ("https://www.dhl.de/", "https://accounts.dhl.de/x", true),
            ("https://dhl.de/", "https://shop.dhl.de/", false),
            ("https://login.co.uk/", "https://amazon.co.uk/", false),
        ] {
            let sites = Site::of_page(one).zip(Site::of_page(other));
            assert_eq!(sites.map(|(a, b)| a.same_home(&b)), Some(same), "{other}");
        }
    }

    #[test]
    fn a_letter_names_the_open_site() {
        for (page, text, named) in [
            (
                "https://store.steampowered.com/login",
                "Steam Support",
                true,
            ),
            ("https://www.amazon.co.uk/", "Amazon.co.uk", true),
            ("https://login.dhl.de/", "DHL", true),
            ("https://github.com/", "Steam, Вход, 14:33", false),
            ("app://steam.exe", "Steam Support", true),
            ("app://discord.exe", "Steam Support", false),
        ] {
            let got = Site::of_page(page).map(|s| s.named_in(text));
            assert_eq!(got, Some(named), "{text}");
        }
    }
}
