//! Карта сайтов: Альфред запоминает, что есть на каждой странице, и потом нажимает и заполняет
//! по карте за один вызов, не перебирая страницу заново.
//!
//! Откуда берётся карта: когда открытая хозяином страница устоялась, ОДИН `Runtime.evaluate`
//! (`BiDi` `script.evaluate` у Firefox) обходит интерактивные элементы и возвращает роль, имя,
//! устойчивый селектор, шаблон ссылки и место в меню. Выбран скрипт, а не
//! `Accessibility.getFullAXTree`: тот отдаёт всё дерево страницы (тысячи узлов, сотни КБ JSON),
//! а скрипт сам режет выдачу по числу элементов и по бюджету времени и одинаково работает в
//! обоих протоколах.
//!
//! Что НЕ хранится никогда: значения полей, содержимое паролей и платёжных полей (только роль),
//! куки, текст страницы. Подписи элементов чужие: короткие, очищенные, нужны только для
//! сопоставления со словами хозяина и не становятся командами.
//!
//! Хранение: одна строка JSONL на источник, общий предел размера, вытеснение давно не
//! использованных. Сопоставление слов хозяина с подписями фонетическое (`alfred-fuzzy`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use alfred_fuzzy::{Matcher, phonetic_key};
use serde::{Deserialize, Serialize};

use crate::serp::{token_score, tokens};
use crate::url::parse_http;

/// Предел размера файла карт, байт: старейшие источники вытесняются.
const FILE_CAP: usize = 1_500_000;
/// Предел размера одного источника в файле, байт.
const ORIGIN_CAP: usize = 48_000;
/// Сколько источников держим в памяти.
const MAX_ORIGINS: usize = 200;
/// Сколько шаблонов страниц на источник.
const MAX_PAGES: usize = 12;
/// Сколько элементов на страницу.
pub(crate) const MAX_ELEMS: usize = 150;
/// Сколько выученных путей на источник.
const MAX_PATHS: usize = 24;
/// Длинее пути («меню, потом пункт») не учим.
pub(crate) const MAX_STEPS: usize = 3;
/// Подпись элемента длиннее обрезается.
const MAX_NAME: usize = 60;
/// Страницу не обходим повторно чаще, чем раз в это время.
const DEBOUNCE: Duration = Duration::from_secs(30);
/// Файл переписываем не чаще этого (и при закрытии).
const SAVE_EVERY: Duration = Duration::from_secs(15);
/// Незавершённый поиск пути живёт столько.
const TRAIL_TTL: Duration = Duration::from_secs(90);
/// Бюджет обхода страницы, мс; два превышения подряд на источнике отключают обход там.
pub(crate) const BUDGET_MS: u32 = 30;
/// Ниже такой похожести подпись не считается тем, что сказал хозяин.
const MIN_SCORE: f32 = 0.85;
/// Если второй кандидат почти так же хорош, угадывать нельзя: пусть решит живой поиск.
const AMBIG_GAP: f32 = 0.02;

/// Сколько посещённых адресов помним.
const MAX_VISITS: usize = 300;
/// Параметры, значения которых безопасно хранить: номер видео и статьи, не токены.
const KEEP_PARAMS: &[&str] = &["v", "id", "p", "page"];
/// Путь с этими словами не запоминаем: выдача поиска, вход, оплата, токены.
const SKIP_PATHS: &[&str] = &[
    "search", "results", "login", "signin", "logout", "auth", "oauth", "password", "token",
    "checkout", "payment", "pay", "account",
];

/// Посещённый адрес: без параметров (кроме номера), заголовок, сколько раз и когда в последний.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Visit {
    u: Box<str>,
    t: Box<str>,
    n: u32,
    s: u64,
}

/// Адрес для истории: http(s), без якоря, без параметров кроме номера ([`KEEP_PARAMS`]), не выдача
/// поиска и не вход. `None` — такой адрес не запоминаем.
fn visit_url(url: &str) -> Option<String> {
    parse_http(url).ok()?;
    let url = url.trim().split('#').next()?;
    let (head, query) = url.split_once('?').unwrap_or((url, ""));
    let path = head
        .split_once("://")?
        .1
        .split_once('/')
        .map_or("", |x| x.1);
    let lower = path.to_lowercase();
    if lower
        .split(['/', '-', '_', '.'])
        .any(|seg| SKIP_PATHS.contains(&seg))
    {
        return None;
    }
    let mut out = head.to_owned();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            kv.split_once('=').is_some_and(|(k, v)| {
                KEEP_PARAMS.contains(&k)
                    && !v.is_empty()
                    && v.len() <= 40
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
        })
        .collect();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    (out.len() <= 300).then_some(out)
}

/// Элемент карты: `[роль, имя, селектор, шаблон ссылки, место, видим]`. Кортеж, чтобы строка
/// JSON была короткой.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Elem(
    pub Box<str>,
    pub Box<str>,
    pub Box<str>,
    pub Box<str>,
    pub Box<str>,
    pub u8,
);

impl Elem {
    fn role(&self) -> &str {
        &self.0
    }
    fn name(&self) -> &str {
        &self.1
    }
    fn sel(&self) -> &str {
        &self.2
    }
    fn group(&self) -> &str {
        &self.4
    }
    fn visible(&self) -> bool {
        self.5 != 0
    }
    /// Поле ввода (то, что заполняют), а не нажимаемое.
    fn is_field(&self) -> bool {
        matches!(
            self.role(),
            "input" | "select" | "textbox" | "searchbox" | "combobox"
        )
    }
}

/// Карта одной страницы (шаблона пути).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Page {
    p: Box<str>,
    t: u64,
    e: Vec<Elem>,
    /// Фонетические ключи имён, считаются при загрузке.
    #[serde(skip)]
    keys: Vec<Box<str>>,
}

impl Page {
    fn rekey(&mut self) {
        self.keys = self.e.iter().map(|e| key_of(e.name())).collect();
    }
}

/// Всё известное об источнике.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Origin {
    o: Box<str>,
    t: u64,
    pg: Vec<Page>,
    /// Выученные пути: `[слова хозяина, шаг, шаг, ...]`.
    lp: Vec<Vec<Box<str>>>,
    /// Обход тяжёл: подряд превысил бюджет раз.
    #[serde(skip)]
    slow: u8,
}

/// Результат обхода страницы скриптом.
#[derive(Deserialize)]
struct Collected {
    o: String,
    p: String,
    e: Vec<(String, String, String, String, String, u8)>,
    #[serde(default)]
    ms: f64,
}

/// Найденный по карте элемент: селектор и имя, которое скрипт должен сверить на странице.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub sel: Box<str>,
    pub name: Box<str>,
    /// Обычная ссылка, а не кнопка.
    pub link: bool,
}

/// Что ищем: нажимаемое или поле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    Click,
    Field,
}

/// Начатый поиск пути: хозяин просил нажать то, чего на странице не было.
#[derive(Debug)]
struct Trail {
    origin: Box<str>,
    want: Box<str>,
    steps: Vec<Box<str>>,
    at: Instant,
}

/// Карты всех сайтов браузера. Без пути хранится только в памяти (тесты).
#[derive(Debug, Default)]
pub struct SiteBook {
    origins: HashMap<Box<str>, Origin>,
    file: Option<PathBuf>,
    dirty: bool,
    saved: Option<Instant>,
    seen: HashMap<Box<str>, Instant>,
    trail: Option<Trail>,
    matcher: Matcher,
    debounce: Option<Duration>,
    visits: Vec<Visit>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn key_of(name: &str) -> Box<str> {
    let mut k = String::with_capacity(name.len());
    phonetic_key(name, &mut k);
    k.into()
}

/// Очистка чужой подписи: без управляющих символов, одним пробелом, не длиннее предела.
pub(crate) fn clean_label(raw: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in raw.chars() {
        if out.chars().count() >= MAX_NAME {
            break;
        }
        if c.is_control() || c.is_whitespace() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        out.push(c);
    }
    out
}

/// Источник и шаблон пути из адреса: `https://x.com`, `/watch?v=*`. Только http(s).
pub(crate) fn origin_and_pattern(url: &str) -> Option<(String, String)> {
    parse_http(url).ok()?;
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    let origin = format!("{}://{}", scheme.to_lowercase(), auth.to_lowercase());
    Some((origin, pattern(tail)))
}

/// Номер, длинный идентификатор или слаг с цифрами: часть пути, которая у каждой страницы своя.
fn volatile(seg: &str) -> bool {
    !seg.is_empty()
        && (seg.chars().all(|c| c.is_ascii_digit())
            || seg.len() >= 24
            || (seg.len() >= 8 && seg.chars().any(|c| c.is_ascii_digit())))
}

/// Шаблон «путь + имена параметров»: изменчивые сегменты и все значения заменены на `*`.
/// Значения параметров не сохраняются никогда (в них бывают токены).
pub(crate) fn pattern(tail: &str) -> String {
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let mut out: String = path
        .split('/')
        .map(|s| if volatile(s) { "*" } else { s })
        .collect::<Vec<_>>()
        .join("/");
    if out.is_empty() {
        out.push('/');
    }
    let mut keys: Vec<&str> = query
        .split('&')
        .filter_map(|kv| kv.split('=').next())
        .filter(|k| !k.is_empty() && k.len() <= 20)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    for (i, k) in keys.iter().take(4).enumerate() {
        out.push(if i == 0 { '?' } else { '&' });
        out.push_str(k);
        out.push_str("=*");
    }
    out.chars().take(80).collect()
}

/// Шаблон ссылки: на тот же источник только путь, на чужой только хост.
fn href_pattern(origin: &str, href: &str) -> String {
    let Some((o, p)) = origin_and_pattern(href) else {
        return String::new();
    };
    if o == origin {
        p
    } else {
        o.split_once("://").map_or(o.clone(), |x| x.1.to_owned())
    }
}

/// Селектор из страницы чужой: в карту идёт только безопасная короткая запись.
fn sel_ok(s: &str) -> bool {
    s.chars().count() <= 120
        && s.chars()
            .all(|c| c.is_alphanumeric() || " #.:-_[]=\">()*".contains(c))
}

/// Дешёвая оценка без расстояния: точное совпадение или слова хозяина внутри подписи.
fn cheap(want: &str, key: &str) -> f32 {
    if key.is_empty() || want.is_empty() {
        0.0
    } else if key == want {
        1.0
    } else if want.chars().count() >= 3 && key.contains(want) {
        0.9
    } else {
        0.0
    }
}

fn score(m: &mut Matcher, want: &str, key: &str) -> f32 {
    let c = cheap(want, key);
    if c > 0.0 || key.is_empty() || want.is_empty() {
        return c;
    }
    m.similarity_at_least(want, key, MIN_SCORE)
}

mod book;

#[cfg(test)]
mod tests;
