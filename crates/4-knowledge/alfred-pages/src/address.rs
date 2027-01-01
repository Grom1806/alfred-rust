//! Какой адрес можно запомнить. Разрешено только перечисленное: ключ, одноразовый код и имя
//! человека бывают в любом куске адреса, и узнать их все нельзя.
//!
//! Имя обычными буквами (`/ivan-petrov`) отсюда не видно, поэтому файл не покидает этот ПК.

use std::fmt::Write as _;

/// Байт в адресе; буква кириллицы в нём занимает шесть.
const MAX_URL: usize = 600;
/// Слово в куске пути. Немецкие составные слова длинные, случайная строка обычно длиннее.
const MAX_WORD: usize = 30;
/// Цифр в номере: длиннее уже телефон или номер человека.
const MAX_DIGITS: usize = 8;

/// После этих слов в адресе идут ключ, код или чей-то номер.
const PERSONAL: &[&str] = &[
    "invite",
    "invites",
    "invitation",
    "einladung",
    "join",
    "token",
    "tokens",
    "reset",
    "verify",
    "verification",
    "confirm",
    "confirmation",
    "activate",
    "auth",
    "oauth",
    "authorize",
    "login",
    "logon",
    "logout",
    "signin",
    "signup",
    "sign",
    "sso",
    "saml",
    "magic",
    "share",
    "shared",
    "key",
    "keys",
    "secret",
    "password",
    "passwort",
    "session",
    "sessions",
    "user",
    "users",
    "profile",
    "profiles",
    "student",
    "students",
    "schueler",
    "teacher",
    "teachers",
    "lehrer",
    "member",
    "members",
    "account",
    "accounts",
    "u",
    "person",
    "people",
    "personen",
    "r",
];
/// Открыть такой адрес значит что-то сделать: начать попытку теста, записаться на курс или уйти с
/// него. Общие действия («удалить», «отправить») отсекает проверка чтения у вызывающего.
const ACTS: &[&str] = &[
    "begin",
    "take",
    "retake",
    "resume",
    "launch",
    "abgeben",
    "einreichen",
    "teilnehmen",
    "starten",
    "versuch",
    "начать",
    "сдать",
    "записаться",
    "отписаться",
];
/// То же в любом месте слова: `startattempt`, `unenrolself`.
const ACT_PARTS: &[&str] = &[
    "attempt",
    "enrol",
    "beitret",
    "austret",
    "einschreib",
    "ausschreib",
];
/// Окончания обычных страниц: `view.php`.
const PAGES: &[&str] = &["html", "htm", "php", "asp", "aspx", "jsp"];
/// Параметры, без которых раздел не открыть. Значение у них только число.
const NUMBERS: &[&str] = &[
    "id", "p", "page", "section", "topic", "cat", "category", "course", "lesson", "chapter", "unit",
];
/// По этим словам видно страницу входа.
const LOGIN: &[&str] = &[
    "login",
    "logon",
    "signin",
    "sign-in",
    "sign_in",
    "sso",
    "saml",
    "saml2",
    "auth",
    "oauth",
    "oauth2",
    "anmelden",
    "anmeldung",
    "вход",
    "войти",
];

/// Снять `%`-кодирование один раз. Двойное честному адресу не нужно.
fn decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' {
            let pair = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok())?;
            if !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(pair, 16).ok()?);
            rest = &tail[2..];
        } else {
            out.push(b);
            rest = tail;
        }
    }
    String::from_utf8(out).ok().filter(|t| !t.contains('%'))
}

fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// Слово из букв одного регистра.
fn word(w: &str) -> bool {
    !w.is_empty()
        && w.chars().count() <= MAX_WORD
        && w.chars().all(char::is_alphabetic)
        && (w.chars().all(|c| !c.is_uppercase()) || w.chars().all(|c| !c.is_lowercase()))
}

fn number(w: &str) -> bool {
    (1..=MAX_DIGITS).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit())
}

/// Номер рядом со словом: `klasse-10`.
fn short(w: &str) -> bool {
    (1..=2).contains(&w.len()) && number(w)
}

fn acts(low: &str) -> bool {
    ACT_PARTS.iter().any(|p| low.contains(p)) || low.split('-').any(|w| ACTS.contains(&w))
}

/// Кусок пути: число или слова через дефис, и ни одного личного или действия.
fn plain(piece: &str) -> bool {
    number(piece) || {
        let low = piece.to_lowercase();
        let one_case = low == piece || piece.to_uppercase() == piece;
        one_case
            && !acts(&low.replace('-', ""))
            && !acts(&low)
            && low
                .split('-')
                .all(|w| (word(w) || short(w)) && !PERSONAL.contains(&w))
            && !PERSONAL.contains(&low.replace('-', "").as_str())
    }
}

/// Имя сайта. Числовой, домашний и служебный адрес не годится, поддомен проверяется как путь.
fn host(name: &str) -> Option<String> {
    let name = name.strip_suffix(":443").unwrap_or(name);
    let name = idna::domain_to_ascii(name).ok()?;
    let labels: Vec<&str> = name.split('.').collect();
    let (zone, rest) = labels.split_last()?;
    let (own, sub) = rest.split_last()?;
    let clean = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let zone_ok = zone.starts_with("xn--") || zone.bytes().all(|b| b.is_ascii_lowercase());
    let house = ["local", "localhost", "lan", "home", "internal", "arpa"].contains(zone);
    let sub_ok = sub
        .iter()
        .all(|l| plain(l.trim_end_matches(|c: char| c.is_ascii_digit())) || l.starts_with("xn--"));
    (clean(zone) && zone_ok && !house && clean(own) && sub_ok).then_some(name)
}

/// Адрес страницы браузера в том виде, в каком его можно запомнить. Без схемы его пишет строка
/// браузера: считаем `https`. `None`: запоминать нельзя.
#[must_use]
pub fn keepable(url: &str) -> Option<String> {
    let url = url.trim();
    let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '@' | '"');
    if url.len() > MAX_URL || url.contains(odd) {
        return None;
    }
    let rest = match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => rest,
        Some(_) => return None,
        None => url,
    };
    let (rest, anchor) = rest.split_once('#').unwrap_or((rest, ""));
    // Одно короткое слово это место на странице, всё прочее может быть ключом.
    if !anchor.is_empty() && (!word(anchor) || !plain(anchor)) {
        return None;
    }
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (name, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut out = format!("https://{}/", host(name)?);
    let path = decoded(path)?;
    let mut pieces = path.trim_end_matches('/').split('/').peekable();
    let mut clean = Vec::new();
    while let Some(piece) = pieces.next() {
        if piece.is_empty() && clean.is_empty() && pieces.peek().is_none() {
            break;
        }
        let last = pieces.peek().is_none();
        let stem = piece
            .rsplit_once('.')
            .filter(|(_, end)| last && PAGES.contains(end))
            .map_or(piece, |(stem, _)| stem);
        if !plain(stem) {
            return None;
        }
        clean.push(encoded(piece));
    }
    out.push_str(&clean.join("/"));
    if path.ends_with('/') && !clean.is_empty() {
        out.push('/');
    }
    let mut lead = '?';
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=')?;
        if !NUMBERS.contains(&key) || !number(value) {
            return None;
        }
        let _ = write!(out, "{lead}{key}={value}");
        lead = '&';
    }
    if !anchor.is_empty() {
        let _ = write!(out, "#{}", encoded(anchor));
    }
    (out.len() <= MAX_URL).then_some(out)
}

/// Сайт запомненного адреса, как его прочитает человек.
#[must_use]
pub fn site_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let name = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let name = idna::domain_to_unicode(&name.to_lowercase()).0;
    name.strip_prefix("www.").unwrap_or(&name).to_owned()
}

/// Та ли это страница: схему, `www.`, последнюю черту и якорь браузер пишет по-разному.
#[must_use]
pub fn same_page(kept: &str, now: &str) -> bool {
    let key = |url: &str| {
        let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
        let rest = rest.split('#').next().unwrap_or(rest).to_owned();
        let (rest, query) = rest.split_once('?').unwrap_or((&rest, ""));
        let path = rest.split_once('/').map_or("", |(_, p)| p);
        let path = decoded(path)?;
        Some((
            site_of(rest),
            path.trim_end_matches('/').to_owned(),
            query.to_owned(),
        ))
    };
    key(kept).zip(key(now)).is_some_and(|(a, b)| a == b)
}

/// Похож ли адрес на страницу входа.
#[must_use]
pub fn asks_login(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r).to_lowercase();
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    rest.split(['/', '.']).any(|w| LOGIN.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::{keepable, same_page};

    #[test]
    fn a_section_is_kept_and_anything_like_a_key_or_a_person_is_not() {
        for (url, kept) in [
            (
                "https://lernen.example/mathe/klasse-10/",
                "https://lernen.example/mathe/klasse-10/",
            ),
            (
                "www.kurs.example.org/course/view.php?id=123",
                "https://www.kurs.example.org/course/view.php?id=123",
            ),
            (
                "https://school.example/уроки/дроби",
                "https://school.example/%D1%83%D1%80%D0%BE%D0%BA%D0%B8/%D0%B4%D1%80%D0%BE%D0%B1%D0%B8",
            ),
            (
                "https://school.example/algebra#task",
                "https://school.example/algebra#task",
            ),
            (
                "https://school.example/mod/quiz/view.php?id=5",
                "https://school.example/mod/quiz/view.php?id=5",
            ),
            ("https://school.example", "https://school.example/"),
        ] {
            assert_eq!(keepable(url).as_deref(), Some(kept), "{url}");
        }
        for url in [
            "https://school.example/course#access_token=abcdef",
            "https://school.example/course#/lesson/5",
            "https://school.example/course%23token",
            "https://school.example/r/Ab3xK9",
            "https://school.example/r/ab3xk9",
            "https://school.example/r/AbcXyz",
            "https://school.example/invite/klasse",
            "https://school.example/sign-in/course",
            "https://school.example/users/ivan",
            "https://school.example/course/491512345678",
            "https://school.example/person/5",
            "https://school.example/r/xkqzv",
            "https://school.example/quiz/startattempt.php",
            "https://school.example/mod/quiz/attempt.php?id=5",
            "https://school.example/quiz/start-attempt",
            "https://school.example/quiz/5/begin",
            "https://school.example/course/unenrol.php?id=1",
            "https://school.example/enroll/5",
            "https://school.example/kurs/beitreten",
            "https://school.example/course?id=abc",
            "https://school.example/course?q=дроби",
            "https://school.example/course?sid=5",
            "https://school.example/course%2540mail",
            "https://school.example/ivan@mail.example",
            "https://ivan:pass@school.example/course",
            "https://a8f3k2.school.example/course",
            "http://school.example/course",
            "https://localhost/course",
            "https://192.168.0.5/course",
            "https://nas.local/course",
            "https://school.example:8443/course",
            "https://school.example//course",
            "https://school.example/course;id=5",
        ] {
            assert_eq!(keepable(url), None, "{url}");
        }
    }

    #[test]
    fn the_same_page_is_known_however_the_browser_writes_it() {
        let kept = "https://www.school.example/%D0%B4%D1%80%D0%BE%D0%B1%D0%B8/";
        assert!(same_page(kept, "school.example/дроби"));
        assert!(!same_page(kept, "school.example/дроби?id=5"));
        assert!(!same_page(kept, "other.example/дроби"));
        assert!(!same_page(kept, "school.example/"));
    }
}
