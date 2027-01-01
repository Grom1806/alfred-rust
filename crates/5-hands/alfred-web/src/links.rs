//! Выдача в браузере хозяина: там скриптов нет, есть только ссылки страницы по порядку.
//!
//! Что результат, а что меню поисковика, решают сами ссылки: результат ведёт на чужой сайт, а
//! подпись настоящего обычно повторяет его адрес. Рекламу видно по адресу перехода или по метке в
//! подписи; без них объявление от результата не отличить.

use crate::error::WebError;
use crate::foreign::ForeignText;
use crate::serp::{Pick, ResultKind, SerpItem, choose};
use crate::url::{SearchEngine, parse_http};
use crate::video::is_video;

/// Больше результатов не собираем.
const MAX_ITEMS: usize = 20;
/// Длиннее заголовок обрезается.
const TITLE_CHARS: usize = 110;
/// Столько подписей с адресом значит, что выдача пишет адрес у каждого результата, и ссылка без него
/// это раздел внутри чужого результата.
const NAMED: usize = 3;
/// По этим кускам адреса узнаётся переход по рекламе.
const AD_LINKS: [&str; 5] = [
    "/aclk",
    "googleadservices.",
    "doubleclick.",
    "//yabs.",
    "/y.js?",
];
/// Метки рекламы в начале подписи.
const AD_MARKS: [&str; 5] = ["реклама", "спонсир", "sponsored", "anzeige", "gesponsert"];

/// Где поисковик держит слова вопроса.
const ENGINES: [(SearchEngine, &str, &str, &str); 5] = [
    (SearchEngine::Google, "google", "/search", "q"),
    (SearchEngine::YouTube, "youtube", "/results", "search_query"),
    (SearchEngine::Yandex, "yandex", "/search", "text"),
    (SearchEngine::Yandex, "ya", "/search", "text"),
    (SearchEngine::DuckDuckGo, "duckduckgo", "/", "q"),
];

/// Bing отдельно: его ссылки ведут через него самого, и куда, по ним не видно.
const BING: (SearchEngine, &str, &str, &str) = (SearchEngine::Bing, "bing", "/search", "q");

/// Имя сайта без зоны: `www.google.de` это `google`.
pub(crate) fn site_name(host: &str) -> &str {
    let parts: Vec<&str> = host.split('.').collect();
    let mut from_end = parts.iter().rev().skip(1);
    match from_end.next() {
        // `google.com.tr`, `google.co.uk`.
        Some(&("com" | "co")) => from_end.next().copied().unwrap_or(host),
        Some(name) => name,
        None => host,
    }
}

/// Буквы и цифры вопроса строчными: пробел поисковики пишут по-разному.
fn bare(query: &str) -> String {
    let mut bytes = Vec::with_capacity(query.len());
    let mut rest = query.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let coded = (b == b'%')
            .then(|| std::str::from_utf8(tail.get(..2)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        rest = if coded.is_some() { &tail[2..] } else { tail };
        bytes.push(coded.unwrap_or(b));
    }
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Страница ли это выдачи: чья она и о чём спросили. Браузер мог спрятать `https://`.
fn asked(url: &str) -> Option<(SearchEngine, String)> {
    let full = if url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let host = parse_http(&full).ok()?.host().to_lowercase();
    let after = full.split_once("://")?.1;
    let path = after.find(['/', '?']).map_or("", |at| &after[at..]);
    let (path, query) = path.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    ENGINES
        .iter()
        .chain([&BING])
        .find_map(|(engine, name, at, key)| {
            let words = query
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))?;
            let here = site_name(&host) == *name
                && (path.trim_end_matches('/') == at.trim_end_matches('/'));
            (here && !words.is_empty()).then(|| (*engine, bare(words)))
        })
}

/// Страница ли это выдачи поисковика.
#[must_use]
pub fn is_search_page(url: &str) -> bool {
    asked(url).is_some()
}

/// Одна ли это выдача: тот же поисковик и те же слова, хотя к адресу он дописал своё.
#[must_use]
pub fn same_search(a: &str, b: &str) -> bool {
    asked(a).is_some_and(|a| Some(a) == asked(b))
}

/// Подпись без адреса, который поисковик дописывает к заголовку.
fn title_of(name: &str, host: &str) -> String {
    let flat = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let ends = [" http://", " https://"]
        .iter()
        .filter_map(|mark| flat.find(mark))
        .chain(flat.find(&format!(" {host}")))
        .chain(flat.find(&format!(" www.{host}")))
        .min();
    let title = ends.map_or(&*flat, |at| &flat[..at]);
    title.trim().chars().take(TITLE_CHARS).collect()
}

/// Результаты на странице выдачи `page` по её ссылкам: подпись и адрес, в порядке страницы.
#[must_use]
pub fn results_in(page: &str, links: &[(Box<str>, Box<str>)]) -> Vec<SerpItem> {
    let Some((engine, _)) = asked(page) else {
        return Vec::new();
    };
    let own = ENGINES
        .iter()
        .chain([&BING])
        .find(|e| e.0 == engine)
        .map_or("", |e| e.1);
    let mut found: Vec<(String, SerpItem, bool)> = Vec::new();
    for (name, href) in links {
        let Ok(url) = parse_http(href) else { continue };
        let host = url.host().to_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let low = name.trim().to_lowercase();
        let ad = AD_LINKS.iter().any(|a| href.contains(a))
            || AD_MARKS.iter().any(|m| low.starts_with(m));
        let video = is_video(href);
        // Страницы самого поисковика это его меню; у видео результаты живут у него же.
        if ad || site_name(host) == own && !(engine == SearchEngine::YouTube && video) {
            continue;
        }
        let title = title_of(name, host);
        if title.chars().filter(|c| c.is_alphabetic()).count() < 2 {
            continue;
        }
        // Картинка и заголовок ведут в одно место, у ролика к адресу ещё дописано место в нём.
        let key = href.split('#').next().unwrap_or(href);
        let key = if video {
            key.split('&').next().unwrap_or(key)
        } else {
            key
        };
        let addressed = low.contains(host);
        if let Some((_, item, named)) = found.iter_mut().find(|(k, ..)| k == key) {
            *named |= addressed;
            if title.chars().count() > item.title.expose().chars().count() {
                item.title = ForeignText::new(title);
            }
            continue;
        }
        let item = SerpItem {
            title: ForeignText::new(title),
            host: ForeignText::new(host),
            href: ForeignText::new(&**href),
            snippet: ForeignText::default(),
            kind: if video {
                ResultKind::Video
            } else {
                ResultKind::Organic
            },
        };
        found.push((key.to_owned(), item, addressed));
    }
    let strict = found.iter().filter(|(_, _, named)| *named).count() >= NAMED;
    found
        .into_iter()
        .filter(|(_, item, named)| !strict || *named || item.kind == ResultKind::Video)
        .map(|(_, item, _)| item)
        .take(MAX_ITEMS)
        .collect()
}

/// Результат, который выбрал хозяин.
///
/// # Errors
/// [`WebError::ElementNotFound`], если такого нет.
pub fn pick_result<'a>(items: &'a [SerpItem], pick: &Pick<'_>) -> Result<&'a SerpItem, WebError> {
    choose(items, pick).map(|i| &items[i])
}

/// Просит ли страница доказать, что её открыл человек. Проверку не обходим: её проходит хозяин.
#[must_use]
pub fn asks_human(url: &str, title: &str) -> bool {
    let (url, title) = (url.to_lowercase(), title.to_lowercase());
    ["/sorry/", "captcha", "/cdn-cgi/challenge"]
        .iter()
        .any(|m| url.contains(m))
        || [
            "just a moment",
            "один момент",
            "nur einen moment",
            "captcha",
            "капча",
            "вы не робот",
            "are you a robot",
            "are you human",
            "attention required",
            "security check",
        ]
        .iter()
        .any(|m| title.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url::search_url;

    fn links(all: &[(&str, &str)]) -> Vec<(Box<str>, Box<str>)> {
        all.iter()
            .map(|(n, h)| ((*n).into(), (*h).into()))
            .collect()
    }

    fn seen(page: &str, all: &[(&str, &str)]) -> Vec<String> {
        let items = results_in(page, &links(all));
        let line = |i: &SerpItem| format!("{} @ {}", i.title.expose(), i.host.expose());
        items.iter().map(line).collect()
    }

    #[test]
    fn a_search_page_is_known_by_its_words_whatever_the_engine_adds() {
        let ours = search_url(SearchEngine::Google, "рецепт борща").unwrap();
        for shown in [
            "https://www.google.com/search?q=%D1%80%D0%B5%D1%86%D0%B5%D0%BF%D1%82+%D0%B1%D0%BE%D1%80%D1%89%D0%B0&sca_esv=1",
            "google.de/search?hl=de&q=рецепт+борща#x",
        ] {
            assert!(same_search(&ours, shown), "{shown}");
        }
        for other in [
            "https://www.google.com/search?q=окрошка",
            "https://www.google.com/sorry/index?q=1",
            "https://google.example.com/search?q=рецепт+борща",
            "https://www.bing.com/search?q=рецепт+борща",
        ] {
            assert!(!same_search(&ours, other), "{other}");
        }
        for engine in [
            SearchEngine::YouTube,
            SearchEngine::Yandex,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
        ] {
            assert!(is_search_page(&search_url(engine, "кот").unwrap()));
        }
        assert!(!is_search_page("https://ru.wikipedia.org/wiki/Борщ?q=1"));
    }

    #[test]
    fn results_are_foreign_links_without_menus_ads_and_sections() {
        let page = "https://www.google.com/search?q=rust";
        let all = [
            ("Картинки", "https://www.google.com/search?q=rust&udm=2"),
            ("Реклама Курсы shop.example", "https://shop.example/"),
            ("Курс", "https://www.googleadservices.com/pagead/x"),
            (
                "Rust Language rust-lang.org https://www.rust-lang.org",
                "https://www.rust-lang.org/",
            ),
            ("Установка", "https://www.rust-lang.org/tools/install"),
            (
                "Rust — Википедия Wikipedia https://ru.wikipedia.org › wiki",
                "https://ru.wikipedia.org/wiki/Rust",
            ),
            (
                "Хабр: Rust https://habr.com › ru",
                "https://habr.com/ru/a/1/#c",
            ),
            ("Хабр: Rust", "https://habr.com/ru/a/1/"),
        ];
        assert_eq!(
            seen(page, &all),
            [
                "Rust Language @ rust-lang.org",
                "Rust — Википедия Wikipedia @ ru.wikipedia.org",
                "Хабр: Rust @ habr.com"
            ]
        );
        assert!(seen("https://news.example/", &all).is_empty());
    }

    #[test]
    fn a_video_is_one_result_with_its_title() {
        let page = "https://www.youtube.com/results?search_query=кот";
        let all = [
            ("12:03", "https://www.youtube.com/watch?v=1&t=5"),
            ("Кот играет на пианино", "https://www.youtube.com/watch?v=1"),
            ("Канал про котов", "https://www.youtube.com/@cats"),
            ("Кот спит", "https://www.youtube.com/watch?v=2"),
        ];
        assert_eq!(
            seen(page, &all),
            [
                "Кот играет на пианино @ youtube.com",
                "Кот спит @ youtube.com"
            ]
        );
        let items = results_in(page, &links(&all));
        let second = pick_result(&items, &Pick::NthVideo(2)).unwrap();
        assert_eq!(second.href.expose(), "https://www.youtube.com/watch?v=2");
    }
}
