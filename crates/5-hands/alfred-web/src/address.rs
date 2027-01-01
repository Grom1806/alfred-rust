//! Адрес, по которому можно просто перейти и почитать: без выхода, удаления, корзины и файлов.
//!
//! Плохой сайт может повесить действие на любой адрес, поэтому параметры разрешаются списком, а не
//! запрещаются: известны только те, что листают, ищут и отбирают. Путь проверяется по словам:
//! сначала снимается `%`-кодирование, потом слитные слова режутся (`removeItem`), а соседние
//! складываются (`sign-out`).

mod words;

use self::words::{ACTS, COMMAND_WORDS, LONE, PAGES, PARTS, READ_PARAMS, VERBS};
use crate::url::parse_http;

/// Снять `%`-кодирование, хоть бы и двойное. `None`: внутри не текст или слоёв больше трёх.
fn decoded(text: &str) -> Option<String> {
    let mut now = text.to_owned();
    for _ in 0..4 {
        if !now.contains('%') {
            return Some(now);
        }
        let mut out = Vec::with_capacity(now.len());
        let mut rest = now.as_bytes();
        while let Some((&b, tail)) = rest.split_first() {
            if b == b'%' {
                let pair = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok())?;
                out.push(u8::from_str_radix(pair, 16).ok()?);
                rest = &tail[2..];
            } else {
                out.push(b);
                rest = tail;
            }
        }
        now = String::from_utf8(out).ok()?;
    }
    None
}

/// Слова куска: режутся не буквы и не цифры, стык буквы с цифрой и стык `removeItem`. Второе:
/// был ли такой стык, то есть похоже ли это на имя функции.
fn split_words(segment: &str) -> (Vec<String>, bool) {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut before = ' ';
    let mut camel = false;
    for c in segment.chars() {
        let hump = before.is_lowercase() && c.is_uppercase();
        camel |= hump;
        let edge = !c.is_alphanumeric() || hump || before.is_numeric() != c.is_numeric();
        if edge && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        before = c;
    }
    if !word.is_empty() {
        out.push(word);
    }
    (out, camel)
}

/// Буквы-двойники: в одном слове латиница с другой письменностью (`l`, кириллическая `о`, `gout`)
/// или полноширинные знаки. Честному адресу это не нужно.
fn disguised(segment: &str) -> bool {
    segment.split(|c: char| !c.is_alphanumeric()).any(|w| {
        w.chars().any(|c| ('\u{ff00}'..='\u{ffef}').contains(&c))
            || (w.chars().any(|c| c.is_ascii_alphabetic())
                && w.chars().any(|c| c.is_alphabetic() && c >= '\u{370}'))
    })
}

/// Похож ли кусок адреса или короткая подпись на действие.
fn acts(segment: &str) -> bool {
    if disguised(segment) {
        return true;
    }
    let (words, camel) = split_words(segment);
    // Числа рядом со словом (`delete-5`) длины не добавляют, окончание страницы тоже.
    let real: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !w.chars().all(char::is_numeric) && !PAGES.contains(w))
        .collect();
    let Some(first) = real.first() else {
        return false;
    };
    if real.len() > COMMAND_WORDS {
        return false;
    }
    let hit = |w: &str| ACTS.contains(&w) || PARTS.iter().any(|p| w.contains(p));
    (1..=COMMAND_WORDS).any(|n| real.windows(n).any(|w| hit(&w.concat())))
        || VERBS.contains(first)
        || ((real.len() == 1 || camel) && LONE.contains(first))
}

/// Безобидна ли подпись ссылки сама по себе: «Доставка» да, «Выйти» и `Add to cart` нет.
#[must_use]
pub fn readable_label(label: &str) -> bool {
    !acts(label)
}

fn is_file(segment: &str) -> bool {
    segment.rsplit_once('.').is_some_and(|(name, ext)| {
        !name.is_empty()
            && (1..=6).contains(&ext.chars().count())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
            && ext.chars().any(|c| c.is_ascii_alphabetic())
            && !PAGES.contains(&ext.to_ascii_lowercase().as_str())
    })
}

/// Можно ли перейти по адресу только ради чтения.
#[must_use]
pub fn readable_address(url: &str) -> bool {
    if url.contains('\\') || parse_http(url).is_err() {
        return false;
    }
    let after = url
        .split_once("://")
        .and_then(|(_, r)| r.find(['/', '?', '#']).map(|i| &r[i..]))
        .unwrap_or("");
    let after = after.split('#').next().unwrap_or("");
    let (path, query) = after.split_once('?').unwrap_or((after, ""));
    let Some(path) = decoded(path).filter(|p| !p.contains(['\\']) && !p.contains("://")) else {
        return false;
    };
    // Параметры бывают и в пути (`/a;do=remove`).
    let path_ok = path
        .split(['/', ';', '&', '=', '?', '#'])
        .filter(|s| !s.is_empty())
        .all(|s| !matches!(s, "." | ".." | "http:" | "https:") && !is_file(s) && !acts(s));
    // Выход бывает разнесён на два куска (`/session/end`).
    let path_ok = path_ok && !path.to_lowercase().contains("session/end");
    let query_ok = query.split('&').filter(|p| !p.is_empty()).all(|p| {
        let (name, value) = p.split_once('=').unwrap_or((p, ""));
        let search = is_search_param(name);
        READ_PARAMS.contains(&name.to_ascii_lowercase().as_str())
            && decoded(&value.replace('+', " "))
                .is_some_and(|v| search || !(v.contains("://") || is_file(&v) || acts(&v)))
    });
    path_ok && query_ok
}

/// Значение этого параметра слова поиска: в них можно всё («купить лампу»).
fn is_search_param(name: &str) -> bool {
    READ_PARAMS[..9].contains(&name.to_ascii_lowercase().as_str())
}

/// Голый адрес сайта, без пути и параметров.
#[must_use]
pub fn is_root(url: &str) -> bool {
    url.split_once("://").is_some_and(|(_, r)| {
        r.trim_end_matches('/')
            .find(['/', '?', '#', '\\'])
            .is_none()
    })
}
#[cfg(test)]
mod tests;
