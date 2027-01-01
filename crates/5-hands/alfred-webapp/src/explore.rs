//! Обход сайта вширь: заходим по ссылкам меню, снимаем страницы, строим карту. Ничего не нажимаем,
//! кроме ссылок, и только безопасных: без выхода, удаления, оплаты, скачивания и ссылок с
//! одноразовыми знаками. Обходит только то, что разрешила охрана.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use alfred_web::{Browser, TabId, WebError};

use crate::guard::{Guard, Reach, origin_of as canon};
use crate::kinds::{Kind, kind_of, secret_key, template_key};
use crate::model::{Link, Page};
use crate::platform::{Platform, Platforms};
use crate::site::{Hop, Know, MAX_PAGES, Note, Site};
use crate::view::snapshot;
use crate::vocab::{Act, classify, safe_to_probe};

/// Пределы обхода.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Страниц.
    pub pages: usize,
    /// Глубина от входа (0 — только вход).
    pub depth: u8,
    /// Время.
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            pages: 30,
            depth: 2,
            time: Duration::from_secs(40),
        }
    }
}

/// Ответ об обходе.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Хозяин сказал «стоп»: карта неполная и не сохраняется.
    Stopped,
    /// Личный сайт (банк, почта, переписка): его не изучаем.
    Private,
    /// Охрана не разрешает читать этот сайт.
    NotAllowed,
    /// Браузер не открыл страницу.
    Browser,
    /// Вход в учётную запись: сюда Альфред сам не входит, нужен хозяин.
    NeedsLogin,
}

/// Куски адреса, которые не обходятся на любом сайте: выход, удаление, выгрузки и файлы.
pub(crate) const AVOID: &[&str] = &[
    "logout",
    "signout",
    "sign-out",
    "log-out",
    "delete",
    "remove",
    "trash",
    "destroy",
    "unsubscribe",
    "export",
    "download",
    "print",
    "action=",
    "undo",
    "revoke",
    "unlink",
    "disconnect",
    "disable",
    "deactivate",
    "activate",
    "reset",
    "install",
    "approve",
    "refund",
    "block",
    "suspend",
    "ban",
];
/// Расширения, которые не открывают: это файлы, а не страницы.
const FILES: &[&str] = &[
    ".zip", ".pdf", ".csv", ".xlsx", ".xls", ".doc", ".docx", ".exe", ".msi", ".dmg", ".apk",
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".mp4", ".mp3", ".xml", ".json", ".rss",
];

/// Можно ли идти по такой ссылке.
fn followable(link: &Link, plat: Option<&Platform>) -> bool {
    let h = link.h.to_lowercase();
    if h.is_empty() || h.starts_with("ext:") || h.starts_with('#') {
        return false;
    }
    let (path, query) = h.split_once('?').unwrap_or((&h, ""));
    if FILES.iter().any(|e| path.ends_with(e)) {
        return false;
    }
    if query
        .split('&')
        .any(|kv| secret_key(kv.split('=').next().unwrap_or("")))
    {
        return false;
    }
    if AVOID.iter().any(|w| h.contains(w)) {
        return false;
    }
    if plat.is_some_and(|p| p.avoid.iter().any(|w| h.contains(&w.to_lowercase()))) {
        return false;
    }
    // Ссылка без подписи (значок) может вести куда угодно: не ходим. Подпись «Удалить»,
    // «Оплатить», «Выйти» тоже не годится, даже если адрес невинный.
    !link.n.is_empty() && safe_to_probe(&link.n, true)
}

/// Что умеет страница.
fn know(page: &Page) -> Know {
    let fields = page.forms.iter().flat_map(|f| &f.f).filter(|f| f.x == 0);
    let (mut n, mut req) = (0u16, 0u16);
    for f in fields {
        n = n.saturating_add(1);
        req = req.saturating_add(u16::from(f.r));
    }
    let mut acts: Vec<Act> = page
        .buttons
        .iter()
        .map(|b| b.n.as_ref())
        .chain(
            page.nav
                .iter()
                .filter(|l| l.g.as_ref() == "main")
                .map(|l| l.n.as_ref()),
        )
        .chain(
            page.forms
                .iter()
                .flat_map(|f| f.s.iter().map(|s| s.n.as_ref())),
        )
        .chain(
            page.tables
                .iter()
                .flat_map(|t| t.a.iter().map(AsRef::as_ref)),
        )
        .filter_map(classify)
        .collect();
    acts.sort_unstable();
    acts.dedup();
    Know {
        fields: n,
        required: req,
        rows: page.tables.iter().map(|t| t.r).sum(),
        acts,
    }
}

/// В адресе есть номер записи или длинный ключ: это страница одной записи, а не раздел.
fn has_record_id(url: &str) -> bool {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let numbered = query.split('&').any(|kv| {
        kv.split_once('=').is_some_and(|(k, v)| {
            !v.is_empty()
                && v.bytes().all(|b| b.is_ascii_digit())
                && !matches!(k, "page" | "paged" | "tab" | "per_page" | "limit")
        })
    });
    numbered
        || path.split('/').any(|seg| {
            !seg.is_empty()
                && (seg.bytes().all(|b| b.is_ascii_digit())
                    || (seg.len() >= 20
                        && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')))
        })
}

/// Адрес без параметров-секретов: в книгу идёт только он.
fn clean_href(url: &str) -> Box<str> {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty() && !secret_key(kv.split('=').next().unwrap_or("")))
        .collect();
    if kept.is_empty() {
        path.into()
    } else {
        format!("{path}?{}", kept.join("&")).into()
    }
}

fn note(page: &Page, kind: Kind, path: Vec<Hop>) -> Note {
    // Заголовок страницы может нести имя клиента или номер заказа: берём подпись пункта меню,
    // а у входа (путь пуст) короткий заголовок, который назвал сам хозяин.
    let title: Box<str> = path.last().map_or_else(
        || page.title.chars().take(40).collect::<String>().into(),
        |h| h.label.clone(),
    );
    Note {
        key: template_key(&page.url).into(),
        href: clean_href(&page.url),
        title,
        kind,
        path,
        know: know(page),
        labels: page
            .forms
            .iter()
            .flat_map(|f| f.f.iter())
            .filter(|f| f.x == 0 && !f.n.is_empty())
            .map(|f| f.n.clone())
            .take(24)
            .collect(),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Хост адреса `http(s)://хост[:порт]/…`.
fn origin_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    &url[..url.len() - rest.len() + end]
}

/// Версия по генератору: «`WordPress` 6.8» → «6.8»; нет числа — «1».
fn version_of(generator: &str) -> Box<str> {
    generator
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map_or("1", |w| w)
        .into()
}

/// Что извне прерывает обход: слово «стоп» и признак личного сайта (банк, почта, переписка).
pub struct Watch<'a> {
    /// Пора остановиться.
    pub stop: &'a dyn Fn() -> bool,
    /// Заголовок или хост личные: такой сайт не изучаем.
    pub private: &'a dyn Fn(&str) -> bool,
}

impl Watch<'_> {
    /// Ничто не прерывает.
    #[must_use]
    pub const fn none() -> Watch<'static> {
        Watch {
            stop: &|| false,
            private: &|_| false,
        }
    }
}

/// Обойти сайт, начиная с `start`, без внешних прерываний.
///
/// # Errors
/// Отказ охраны, ошибка браузера на первой странице или вход в учётную запись.
pub fn explore<B: Browser + ?Sized>(
    b: &mut B,
    start: &str,
    guard: &Guard,
    plats: &Platforms,
    budget: Budget,
) -> Result<Site, Refusal> {
    explore_with(b, start, guard, plats, budget, &Watch::none())
}

/// Обойти сайт, начиная с `start`; `watch` прерывает обход и закрывает личные сайты.
///
/// # Errors
/// Отказ охраны, личный сайт, ошибка браузера на первой странице или вход в учётную запись.
#[allow(clippy::too_many_lines)] // один обход: очередь, охрана, снимок и запись страницы подряд
pub fn explore_with<B: Browser + ?Sized>(
    b: &mut B,
    start: &str,
    guard: &Guard,
    plats: &Platforms,
    budget: Budget,
    watch: &Watch<'_>,
) -> Result<Site, Refusal> {
    if guard.reach(start) < Reach::Read {
        return Err(Refusal::NotAllowed);
    }
    let origin = origin_of(start).to_owned();
    let began = Instant::now();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, Vec<Hop>)> = VecDeque::new();
    queue.push_back((start.to_owned(), Vec::new()));
    let (mut pages, mut skipped) = (Vec::<Note>::new(), 0u32);
    let (mut platform, mut version): (Option<Box<str>>, Box<str>) = (None, "1".into());
    let mut host: Box<str> = "".into();
    let mut partial = false;
    while let Some((url, path)) = queue.pop_front() {
        if pages.len() >= budget.pages.min(MAX_PAGES)
            || began.elapsed() > budget.time
            || (watch.stop)()
        {
            // Что осталось в очереди и ещё не читано.
            partial = !seen.contains(&template_key(url.strip_prefix(&origin).unwrap_or(&url)))
                || queue.iter().any(|(u, _)| {
                    !seen.contains(&template_key(u.strip_prefix(&origin).unwrap_or(u)))
                });
            break;
        }
        // Охрана смотрит на каждый шаг: ссылка не уведёт на чужой сайт.
        if guard.reach(&url) < Reach::Read {
            skipped += 1;
            continue;
        }
        let (tab, page) = match open_and_see(b, &url, plats) {
            Ok(x) => x,
            Err(_) if pages.is_empty() => return Err(Refusal::Browser),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let _ = tab;
        // Перенаправление могло увести на чужой сайт: читаем только то, что осталось на нашем.
        if canon(&page.origin) != canon(&origin) {
            if pages.is_empty() {
                return Err(Refusal::NotAllowed);
            }
            skipped += 1;
            continue;
        }
        if (watch.private)(&page.title) || (watch.private)(&page.host) {
            if pages.is_empty() {
                return Err(Refusal::Private);
            }
            skipped += 1;
            continue;
        }
        let key = template_key(&page.url);
        if !seen.insert(key) {
            continue;
        }
        // Страница одной записи (номер в адресе) несёт имена и данные: в карту не берём.
        if !pages.is_empty() && has_record_id(&page.url) {
            skipped += 1;
            continue;
        }
        let kind = kind_of(&page);
        if kind == Kind::Login && pages.is_empty() {
            return Err(Refusal::NeedsLogin);
        }
        if pages.is_empty() {
            host = page.host.clone();
            if let Some(p) = plats.detect(&page) {
                platform = Some(p.id.as_str().into());
                version = version_of(&page.generator);
            }
        }
        let plat = platform.as_deref().and_then(|id| plats.get(id));
        if kind != Kind::Login && path.len() < usize::from(budget.depth) {
            let mut order: Vec<&Link> = page.nav.iter().collect();
            // Меню важнее подвала: сначала то, что составляет устройство сайта.
            order.sort_by_key(|l| match l.g.as_ref() {
                "nav" | "side" => 0,
                "head" => 1,
                "main" => 2,
                _ => 3,
            });
            for l in order {
                // Ссылки из середины страницы чаще имена записей: идём по ним, только если подпись
                // это знакомое действие («Добавить», «Настройки»).
                let named = l.g.as_ref() != "main" || classify(&l.n).is_some();
                if !named || !followable(l, plat) {
                    skipped += 1;
                    continue;
                }
                // Страница записи не открывается вовсе: не тратим обход и не читаем чужие данные.
                if has_record_id(&l.h) {
                    skipped += 1;
                    continue;
                }
                let next = format!("{origin}{}", l.h);
                if seen.contains(&template_key(&l.h)) {
                    continue;
                }
                let mut p = path.clone();
                p.push(Hop {
                    label: l.n.clone(),
                    href: clean_href(&l.h),
                });
                queue.push_back((next, p));
            }
        }
        if kind != Kind::Login {
            pages.push(note(&page, kind, path));
        }
    }
    if pages.is_empty() {
        return Err(Refusal::Browser);
    }
    Ok(Site {
        host,
        platform,
        version,
        pages,
        skipped,
        partial,
        at: now(),
    })
}

/// Открыть адрес и снять страницу.
fn open_and_see<B: Browser + ?Sized>(
    b: &mut B,
    url: &str,
    plats: &Platforms,
) -> Result<(TabId, Page), WebError> {
    let r = b.open(url)?;
    let page = snapshot(b, &r.tab, plats, false)?;
    Ok((r.tab, page))
}

#[cfg(test)]
mod tests;
