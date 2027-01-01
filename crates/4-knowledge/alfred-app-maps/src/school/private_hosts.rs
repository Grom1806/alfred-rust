//! Личные сайты по узлу адреса; и по разделу; списки лежат данными в
//! `private_hosts.txt` и `private_paths.txt`.

use std::collections::HashMap;
use std::sync::LazyLock;

/// Насколько страница личная.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Personal {
    /// Обычная.
    No,
    /// Работа хозяина (документ, чат с ИИ, настройки): мозг видит её, когда хозяин о ней просит.
    OnRequest,
    /// Соцсеть: так же, а сообщения в ней как [`Personal::Chats`].
    Social,
    /// Почта и переписка.
    Chats,
    /// Банк, деньги, госуслуги.
    Bank,
    /// Вход, ключи и пароли.
    Secrets,
}

pub(super) type List = HashMap<&'static str, Personal>;

fn list(text: &'static str) -> List {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            for (mark, kind) in [
                ('?', Personal::OnRequest),
                ('~', Personal::Social),
                ('+', Personal::Chats),
                ('$', Personal::Bank),
                ('-', Personal::No),
            ] {
                if let Some(name) = l.strip_prefix(mark) {
                    return (name, kind);
                }
            }
            (l, Personal::Secrets)
        })
        .collect()
}

pub(super) static HOSTS: LazyLock<List> = LazyLock::new(|| list(include_str!("private_hosts.txt")));
pub(super) static PATHS: LazyLock<List> = LazyLock::new(|| list(include_str!("private_paths.txt")));

/// Личный ли узел (`online.example-bank.de`, `docs.google.com`): он сам, сайт, чей он поддомен,
/// или отдельная часть имени вроде `mail`. Порт и `www.` не мешают. Решает самое личное.
#[must_use]
pub fn host_privacy(host: &str) -> Personal {
    let low = host.to_lowercase();
    let name = low.split(':').next().unwrap_or("").trim_end_matches('.');
    let mut found = Personal::No;
    let mut portal = false;
    let mut tail = Some(name);
    while let Some(t) = tail {
        if let Some(kind) = HOSTS.get(t).filter(|_| t.contains('.')) {
            found = found.max(*kind);
            portal |= *kind == Personal::No;
        }
        tail = t.split_once('.').map(|(_, r)| r);
    }
    let word = |w: &str| {
        if super::rules::bank_name(w) {
            Personal::Bank
        } else {
            HOSTS.get(w).copied().unwrap_or(Personal::No)
        }
    };
    let labels: Vec<&str> = name.split('.').collect();
    let sections = labels.len().saturating_sub(2);
    for (i, label) in labels.iter().enumerate() {
        let section = i < sections;
        if section || !portal {
            found = found.max(word(label));
        }
        // Имя сайта через дефис это название, а не раздел: `signal-iduna.de` страхует. Банк и так
        // остаётся банком (`deutsche-bank.de`).
        for part in label.split('-') {
            if section || super::rules::bank_name(part) {
                found = found.max(word(part));
            }
        }
    }
    found
}

/// Закрыт ли узел, пока хозяин о странице не просил.
#[must_use]
pub fn private_host(host: &str) -> bool {
    host_privacy(host) != Personal::No
}

/// Сообщения в соцсети: разделы, которые на другом сайте обычные.
const MESSAGES: &[&str] = &[
    "im",
    "al_im.php",
    "direct",
    "messaging",
    "msg",
    "chat",
    "chats",
];
/// Разделы настроек, где лежат ключи и пароли.
const SECRETS: &[&str] = &[
    "security",
    "sicherheit",
    "password",
    "passwords",
    "passwort",
    "token",
    "tokens",
    "key",
    "keys",
    "apikey",
    "apikeys",
    "secret",
    "secrets",
    "credentials",
    "recovery",
    "codes",
    "api",
];

/// Открыта ли в соцсети переписка: `vk.com/im`, `vk.com/gim123`, `instagram.com/direct/t/1`.
#[must_use]
pub fn messages_path(url: &str) -> bool {
    let low = url.to_lowercase();
    let numbered = |part: &str| {
        ["im", "gim", "write"].iter().any(|p| {
            part.strip_prefix(p)
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '-'))
        })
    };
    low.split(['/', '?', '&', '=', '#'])
        .any(|part| MESSAGES.contains(&part) || numbered(part))
}

/// Личный ли раздел сайта: учётная запись, заказы, карта пациента. `url` со схемой или без неё.
/// Длинные части адреса это названия статей: «bank-account-rules-2026» личным не считается.
#[must_use]
pub fn path_privacy(url: &str) -> Personal {
    personal_part(url, false)
}

/// То же для чтения открытой страницы: урок внутри учебного кабинета
/// (`/dashboard/courses/12/lesson/3`) не личный. Учётная запись, заказы, сообщения и прочие
/// разделы закрыты и рядом с уроком.
#[must_use]
pub fn page_privacy(url: &str) -> Personal {
    personal_part(url, true)
}

/// Закрыт ли раздел, пока хозяин о странице не просил.
#[must_use]
pub fn private_path(url: &str) -> bool {
    path_privacy(url) != Personal::No
}

/// Разделы, за которыми может стоять урок.
const LOBBY: &[&str] = &["dashboard", "my", "profile"];
/// Части адреса, за которыми стоит учёба.
const STUDY: &[&str] = &[
    "course",
    "courses",
    "lesson",
    "lessons",
    "lecture",
    "lectures",
    "assignment",
    "assignments",
    "exercise",
    "exercises",
    "quiz",
    "урок",
    "уроки",
];

/// Что закрыто и рядом с уроком, если он внутри кабинета: деньги, разговоры, другие ученики.
const NEVER: &[(&str, Personal)] = &[
    ("payment", Personal::Bank),
    ("payments", Personal::Bank),
    ("pay", Personal::Bank),
    ("chat", Personal::Chats),
    ("chats", Personal::Chats),
    ("participants", Personal::Chats),
    ("members", Personal::Chats),
    ("users", Personal::Chats),
    ("people", Personal::Chats),
    ("grades", Personal::Chats),
];

/// Страница оплаты: `/checkout/payment`, `/pay`. Статья «pay-gap-in-2026» не о том.
#[must_use]
pub fn pay_path(url: &str) -> bool {
    let low = url.to_lowercase();
    let rest = low.split_once("://").map_or(low.as_str(), |(_, r)| r);
    let way = rest.split(['?', '#']).next().unwrap_or("");
    way.split('/').skip(1).any(|part| {
        let words: Vec<&str> = part.split(['-', '_', '.']).collect();
        let money = |w: &&str| NEVER.contains(&(w, Personal::Bank));
        words.len() <= 2 && words.iter().any(money)
    })
}

/// Идёт ли на странице попытка теста: `/quiz/7/attempt`, `/quiz/attempt.php`, `/quizzes/7/take`.
/// Статья `/first-attempt` не о том; разбор после сдачи (`review.php?attempt=7`) тоже.
#[must_use]
pub fn exam_path(url: &str) -> bool {
    let low = url.to_lowercase();
    let rest = low.split_once("://").map_or(low.as_str(), |(_, r)| r);
    let way = rest.split(['?', '#']).next().unwrap_or("");
    let mut test = false;
    way.split('/').skip(1).any(|part| {
        let name = part.split('.').next().unwrap_or("");
        let taken = matches!(name, "attempt" | "attempts" | "startattempt")
            || test && matches!(name, "take" | "start");
        test |= ["quiz", "quizzes", "test", "tests", "exam", "exams"].contains(&name);
        taken
    })
}

fn personal_part(url: &str, lessons: bool) -> Personal {
    let low = url.to_lowercase();
    let rest = low.split_once("://").map_or(low.as_str(), |(_, r)| r);
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let name = host.split(':').next().unwrap_or("");
    let labels: Vec<&str> = name.split('.').collect();
    // Сам сайт и его зона не раздел: `meine.tk.de` личный из-за первой части.
    let sub = &labels[..labels.len().saturating_sub(2)];
    let words = |part: &'_ str| -> Vec<String> {
        part.split(['-', '_', '.', '+'])
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let listed = |name: &str| PATHS.get(name).copied().unwrap_or(Personal::No);
    let personal = |part: &str| {
        let words = words(part);
        let near = if words.len() <= 2 {
            words.iter().map(|w| listed(w)).max()
        } else {
            None
        };
        listed(part)
            .max(listed(&format!("={part}")))
            .max(near.unwrap_or(Personal::No))
    };
    // Урок ищется только в самом пути: в `?next=/courses` может стоять что угодно.
    let end = path.find(['?', '#']).unwrap_or(path.len());
    let (way, query) = path.split_at(end);
    let way: Vec<&str> = way.split(['/', '&', '=']).collect();
    let lobby = |i: usize| {
        lessons && LOBBY.contains(&way[i]) && way[i + 1..].iter().any(|p| STUDY.contains(p))
    };
    let inside = (0..way.len()).any(lobby);
    let never = |part: &str| {
        part.split(['-', '_', '.'])
            .filter_map(|w| NEVER.iter().find(|(n, _)| *n == w))
            .map(|(_, kind)| *kind)
            .max()
            .unwrap_or(Personal::No)
    };
    let rest = || {
        query
            .split(['/', '?', '&', '=', '#'])
            .chain(sub.iter().copied())
    };
    let found = (0..way.len())
        .map(|i| match way[i] {
            _ if lobby(i) => Personal::No,
            part if inside => personal(part).max(never(part)),
            part => personal(part),
        })
        .chain(rest().map(personal))
        .max()
        .unwrap_or(Personal::No);
    // Ключи и пароли в настройках это уже не просто настройки.
    let secret = |part: &str| words(part).iter().any(|w| SECRETS.contains(&w.as_str()));
    if found != Personal::No && way.iter().copied().chain(rest()).any(secret) {
        return Personal::Secrets;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{Personal, exam_path, page_privacy, private_host, private_path};

    #[test]
    fn money_mail_and_accounts_are_private() {
        for h in [
            "n26.com",
            "www.ing.de",
            "dkb.de",
            "comdirect.de",
            "klarna.com",
            "vtb.ru",
            "lk.gosuslugi.ru",
            "elster.de",
            "m.vk.com",
            "ok.ru",
            "facebook.com",
            "web.max.ru",
            "proton.me",
            "icloud.com",
            "navigator.web.de",
            "navigator.gmx.net",
            "lightmailer-bs.web.de",
            "3c-bap.gmx.net",
            "mail.gmx.com",
            "email.t-online.de",
            "e.mail.ru",
            "cloud.mail.ru",
            "outlook.live.com",
            "web-mail.uni.example",
            "deutsche-bank.de",
            "docs.google.com",
            "accounts.google.com",
            "passport.yandex.ru",
            "binance.com",
            "mail.shop.example",
            "commerzbank.de",
            "vk.com:443",
            "vk.com.",
        ] {
            assert!(private_host(h), "{h}");
        }
        for h in [
            "shop.example",
            "id.wikipedia.org",
            "notvk.com",
            "book.ru",
            "max.example",
            "vk.com.example.org",
            "127.0.0.1:8103",
            "www.google.com",
            // Новости и погода порталов это не почта, а страховая не мессенджер.
            "news.mail.ru",
            "pogoda.mail.ru",
            "web.de",
            "www.gmx.net",
            "www.t-online.de",
            "www.signal-iduna.de",
            "pay-tv.example",
        ] {
            assert!(!private_host(h), "{h}");
        }
    }

    #[test]
    fn account_and_order_pages_are_private_and_articles_are_not() {
        for u in [
            "tk.de/meine",
            "meine.tk.de/start",
            "amazon.de/gp/css/order-history?ref_=nav",
            "https://shop.example/my/",
            "example.ru/lk",
        ] {
            assert!(private_path(u), "{u}");
        }
        for u in [
            "habr.com/ru/articles/1/",
            "news.example.com/bank-account-rules-2026",
            "blog.example.com/my-trip",
            "my.com/news",
        ] {
            assert!(!private_path(u), "{u}");
        }
    }

    #[test]
    fn a_lesson_inside_the_study_lobby_is_readable() {
        for u in [
            "edu.example/dashboard/courses/12/lesson/3",
            "https://edu.example/my/courses/4?page=2",
        ] {
            assert!(private_path(u), "{u}");
            assert_eq!(page_privacy(u), Personal::No, "{u}");
        }
        for u in [
            "edu.example/dashboard",
            "edu.example/courses/12/dashboard",
            "edu.example/dashboard?next=/courses/12",
            "edu.example/account/courses/12",
            "edu.example/dashboard/courses/12/messages",
            "edu.example/dashboard/courses/12?tab=orders",
            "edu.example/my/courses/12/participants",
            "edu.example/dashboard/courses/12/chat",
        ] {
            assert_ne!(page_privacy(u), Personal::No, "{u}");
        }
    }

    #[test]
    fn a_running_test_is_told_from_an_article_and_a_review() {
        for u in [
            "edu.example/my/quiz/7/attempt",
            "https://edu.example/mod/quiz/attempt.php?attempt=9",
            "edu.example/courses/3/quizzes/7/take",
        ] {
            assert!(exam_path(u), "{u}");
        }
        for u in [
            "blog.example/first-attempt",
            "edu.example/mod/quiz/review.php?attempt=9",
            "edu.example/courses/3/quizzes/7",
        ] {
            assert!(!exam_path(u), "{u}");
        }
    }
}
