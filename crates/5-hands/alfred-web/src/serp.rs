//! Результаты поиска: что Chrome выдал на странице Google, `YouTube`, Яндекса, Bing или `DuckDuckGo`.
//!
//! Один `Runtime.evaluate` ([`crate::scripts::serp`]) возвращает упорядоченный список: заголовок,
//! хост, адрес, короткое описание и тип (обычный, видео, новость, реклама). Реклама по умолчанию
//! отбрасывается. Всё здесь чужое ([`ForeignText`]): данные для хозяина и выбора, не команды.
//! Выбор («второй», «с википедии») идёт по списку на странице, в браузере ничего не помнится.

use alfred_fuzzy::{Matcher, phonetic_key};
use serde::Deserialize;

use crate::error::WebError;
use crate::foreign::ForeignText;
use crate::url::parse_http;

/// Сколько результатов забираем со страницы (с рекламой): хватает на первый экран.
pub(crate) const MAX_RAW: usize = 24;
/// Длиннее заголовок обрезается.
const TITLE_MAX: usize = 110;
/// Длиннее описание обрезается.
const SNIPPET_MAX: usize = 160;
/// Фонетическое сходство слов хозяина с хостом или словом заголовка.
const MIN_SIM: f32 = 0.85;

/// Тип результата.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    /// Обычная ссылка.
    Organic,
    /// Видео.
    Video,
    /// Новость.
    News,
    /// Реклама: по умолчанию не попадает в список.
    Ad,
}

/// Один результат поиска. Все тексты чужие.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerpItem {
    /// Заголовок.
    pub title: ForeignText,
    /// Хост без `www.` (для показа и выбора «с википедии»).
    pub host: ForeignText,
    /// Адрес http(s), проверенный.
    pub href: ForeignText,
    /// Короткое описание (может быть пустым).
    pub snippet: ForeignText,
    /// Тип.
    pub kind: ResultKind,
}

/// Список результатов и страница, на которой он снят.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerpPage {
    /// Адрес страницы выдачи.
    pub url: ForeignText,
    /// Результаты по порядку, без рекламы.
    pub items: Vec<SerpItem>,
}

/// Какой результат выбрал хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick<'a> {
    /// По номеру с единицы.
    Nth(usize),
    /// По номеру среди видео («первое видео»).
    NthVideo(usize),
    /// По словам: хост или слова заголовка («с википедии»).
    Words(&'a str),
}

/// Ответ скрипта.
#[derive(Deserialize)]
pub(crate) struct Raw {
    u: String,
    #[serde(default)]
    r: String,
    i: Vec<(String, String, String, String)>,
}

/// Очистить чужую строку: один пробел, без управляющих, не длиннее предела (с многоточием).
fn tidy(raw: &str, max: usize) -> String {
    let mut out = String::new();
    let mut gap = false;
    let mut n = 0;
    for c in raw.chars() {
        if c.is_control() || c.is_whitespace() {
            gap = !out.is_empty();
            continue;
        }
        if n >= max {
            out.push('…');
            break;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        out.push(c);
        n += 1;
    }
    out
}

/// Разобрать ответ скрипта: плохие адреса отбрасываются, реклама тоже. Первое: страница догружена.
pub(crate) fn parse(raw: &str) -> Result<(bool, SerpPage), WebError> {
    let raw: Raw =
        serde_json::from_str(raw).map_err(|_| WebError::Protocol("результаты поиска"))?;
    let mut items = Vec::with_capacity(raw.i.len().min(MAX_RAW));
    for (title, href, snippet, kind) in raw.i.iter().take(MAX_RAW) {
        let kind = match kind.as_str() {
            "ad" => continue,
            "video" => ResultKind::Video,
            "news" => ResultKind::News,
            _ => ResultKind::Organic,
        };
        let Ok(url) = parse_http(href) else { continue };
        let title = tidy(title, TITLE_MAX);
        if title.is_empty() {
            continue;
        }
        let host = url.host();
        items.push(SerpItem {
            title: ForeignText::new(title),
            host: ForeignText::new(host.strip_prefix("www.").unwrap_or(host)),
            href: ForeignText::new(href.trim()),
            snippet: ForeignText::new(tidy(snippet, SNIPPET_MAX)),
            kind,
        });
    }
    let url = ForeignText::new(raw.u.as_str());
    Ok((raw.r == "complete", SerpPage { url, items }))
}

/// Слова хозяина без пунктуации и коротких связок.
pub(crate) fn tokens(words: &str) -> Vec<String> {
    words
        .split(|c: char| !c.is_alphanumeric() && c != '.' && c != '-')
        .map(|w| w.trim_matches(['.', '-']).to_lowercase())
        .filter(|w| w.chars().count() >= 2)
        .collect()
}

fn key(word: &str) -> String {
    let mut k = String::with_capacity(word.len());
    phonetic_key(word, &mut k);
    k
}

/// Звучат ли слова одинаково: «википедия» и `wikipedia`, «хабра» и `habr`.
fn sounds_like(m: &mut Matcher, a: &str, b: &str) -> bool {
    let (a, b) = (key(a), key(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    a == b
        || (short.chars().count() >= 4 && long.starts_with(short.as_str()))
        || m.similarity_at_least(&a, &b, MIN_SIM) > 0.0
}

/// Тот ли это сайт: сам хост или его поддомен. `x.com` это не `netflix.com`.
pub(crate) fn on_site(host: &str, site: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
}

/// Насколько слово хозяина подходит: 3 — хост, 1 — слово текста, 0 — никак.
/// `text` уже в нижнем регистре.
pub(crate) fn token_score(m: &mut Matcher, token: &str, host: &str, text: &str) -> u32 {
    let named = if token.contains('.') {
        on_site(host, token)
    } else {
        host.contains(token)
    };
    if named || host.split('.').any(|l| sounds_like(m, token, l)) {
        return 3;
    }
    let plain = token.chars().count() >= 3 && text.contains(token);
    let word = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .any(|w| sounds_like(m, token, w));
    u32::from(plain || word)
}

/// Индекс выбранного результата. Не нашли: `ElementNotFound`.
pub(crate) fn choose(items: &[SerpItem], pick: &Pick<'_>) -> Result<usize, WebError> {
    match *pick {
        Pick::Nth(n) => n
            .checked_sub(1)
            .filter(|&i| i < items.len())
            .ok_or(WebError::ElementNotFound),
        Pick::NthVideo(n) => items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.kind == ResultKind::Video)
            .nth(n.saturating_sub(1))
            .map(|(i, _)| i)
            .ok_or(WebError::ElementNotFound),
        Pick::Words(words) => {
            let toks = tokens(words);
            if toks.is_empty() {
                return Err(WebError::BadInput("результат"));
            }
            let mut m = Matcher::new();
            let mut best: Option<(u32, usize)> = None;
            for (i, it) in items.iter().enumerate() {
                let host = it.host.expose().to_lowercase();
                let text = it.title.expose().to_lowercase();
                let score: u32 = toks
                    .iter()
                    .map(|t| token_score(&mut m, t, &host, &text))
                    .sum();
                // При равенстве выигрывает более высокий результат.
                if score > 0 && best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, i));
                }
            }
            best.map(|(_, i)| i).ok_or(WebError::ElementNotFound)
        }
    }
}

/// Сжатый список для мозга: «1. Заголовок (хост)», не длиннее `budget` символов. Чужой текст:
/// только в помеченный блок данных.
#[must_use]
pub fn digest(items: &[SerpItem], budget: usize) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        let tag = match it.kind {
            ResultKind::Video => " [видео]",
            ResultKind::News => " [новость]",
            _ => "",
        };
        let line = format!(
            "{}. {} ({}){tag}",
            i + 1,
            tidy(it.title.expose(), 70),
            it.host.expose()
        );
        let sep = if out.is_empty() { 0 } else { 3 };
        if out.chars().count() + sep + line.chars().count() > budget {
            break;
        }
        if sep > 0 {
            out.push_str(" | ");
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, href: &str, kind: &str) -> (String, String, String, String) {
        (title.into(), href.into(), "описание".into(), kind.into())
    }

    fn page(items: &[(&str, &str, &str)]) -> SerpPage {
        let i: Vec<_> = items.iter().map(|(t, h, k)| item(t, h, k)).collect();
        let raw =
            serde_json::json!({"u": "https://www.google.com/search?q=x", "r": "complete", "i": i});
        parse(&raw.to_string()).unwrap().1
    }

    #[test]
    fn ads_and_bad_links_are_dropped_and_hosts_cleaned() {
        let p = page(&[
            ("Реклама", "https://ad.example.com/", "ad"),
            ("Статья", "javascript:alert(1)", "web"),
            ("Rust", "https://www.rust-lang.org/learn", "web"),
            ("Ролик", "https://www.youtube.com/watch?v=1", "video"),
        ]);
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.items[0].host.expose(), "rust-lang.org");
        assert_eq!(p.items[1].kind, ResultKind::Video);
    }

    #[test]
    fn picks_by_number_video_and_host_by_ear() {
        let p = page(&[
            ("Хабр: Rust для всех", "https://habr.com/ru/a/1/", "web"),
            (
                "Ролик про Rust",
                "https://www.youtube.com/watch?v=1",
                "video",
            ),
            (
                "Rust — Википедия",
                "https://ru.wikipedia.org/wiki/Rust",
                "web",
            ),
        ]);
        let it = &p.items;
        assert_eq!(choose(it, &Pick::Nth(3)), Ok(2));
        assert_eq!(choose(it, &Pick::Nth(4)), Err(WebError::ElementNotFound));
        assert_eq!(choose(it, &Pick::NthVideo(1)), Ok(1));
        assert_eq!(choose(it, &Pick::Words("википедия")), Ok(2));
        assert_eq!(choose(it, &Pick::Words("хабра")), Ok(0));
        assert_eq!(
            choose(it, &Pick::Words("банк")),
            Err(WebError::ElementNotFound)
        );
    }

    #[test]
    fn digest_respects_budget() {
        let p = page(&[
            ("Первый", "https://a.com/", "web"),
            ("Второй", "https://b.com/", "web"),
        ]);
        assert_eq!(
            digest(&p.items, 400),
            "1. Первый (a.com) | 2. Второй (b.com)"
        );
        assert_eq!(digest(&p.items, 25), "1. Первый (a.com)");
    }
}
