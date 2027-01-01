//! Сайты по названию: «ютуб» → адрес. Небольшая таблица самых частых; остальное — адресом.
//!
//! Таблица нужна и разбору фразы (с нечётким слухом), и строке плана `site <имя>`.
//! «Гугл» здесь нет: это окно Chrome, его открывает каталог программ.

use crate::normalize::{eq_fold, trim_edges};

/// Сайт: слова хозяина (свёрнутые, строчные, `ё` → `е`) и адрес.
pub(crate) struct Site {
    pub(crate) words: &'static [&'static str],
    pub(crate) url: &'static str,
}

/// Известные сайты.
pub(crate) const SITES: &[Site] = &[
    Site {
        words: &["ютуб", "ютуба", "ютубе", "youtube", "ютьюб"],
        url: "https://www.youtube.com/",
    },
    Site {
        words: &["вк", "вконтакте", "вконтакт"],
        url: "https://vk.com/",
    },
    Site {
        words: &["википедия", "википедию", "википедии", "wikipedia"],
        url: "https://ru.wikipedia.org/",
    },
    Site {
        words: &["гитхаб", "гитхабе", "github"],
        url: "https://github.com/",
    },
    Site {
        words: &["яндекс", "яндекса", "яндексе", "yandex"],
        url: "https://ya.ru/",
    },
    Site {
        // Чья это почта, не сказано: та же, где ищется код входа.
        words: &[
            "гмейл",
            "джимейл",
            "gmail",
            "почта",
            "почту",
            "почты",
            "почте",
            "гуглпочта",
            "гуглпочту",
        ],
        url: "https://mail.google.com/",
    },
    Site {
        words: &["хабр", "хабра", "хабре", "habr"],
        url: "https://habr.com/",
    },
    Site {
        words: &["стековерфлоу", "стэковерфлоу", "stackoverflow"],
        url: "https://stackoverflow.com/",
    },
    Site {
        words: &["реддит", "реддита", "реддите", "reddit"],
        url: "https://www.reddit.com/",
    },
    Site {
        words: &["авито", "avito"],
        url: "https://www.avito.ru/",
    },
    Site {
        words: &["вики"],
        url: "https://ru.wikipedia.org/",
    },
    Site {
        words: &["чатгпт", "чатжпт", "чатджипити", "чатгпте", "chatgpt"],
        url: "https://chatgpt.com/",
    },
    Site {
        words: &["клод", "клода", "клоде", "claude"],
        url: "https://claude.ai/",
    },
    Site {
        words: &["вацап", "ватсап", "вотсап", "ватсапп", "вацапп", "whatsapp"],
        url: "https://web.whatsapp.com/",
    },
    Site {
        words: &["телеграм", "телеграмм", "telegram"],
        url: "https://web.telegram.org/",
    },
    Site {
        words: &["инстаграм", "инстаграмм", "инсту", "instagram"],
        url: "https://www.instagram.com/",
    },
    Site {
        words: &["фейсбук", "фейсбуке", "facebook"],
        url: "https://www.facebook.com/",
    },
    Site {
        words: &["твиттер", "твиттере", "twitter"],
        url: "https://x.com/",
    },
    Site {
        words: &["тикток", "тиктока", "tiktok"],
        url: "https://www.tiktok.com/",
    },
    Site {
        words: &["одноклассники", "одноклассниках"],
        url: "https://ok.ru/",
    },
    Site {
        words: &["озон", "озона", "озоне", "ozon"],
        url: "https://www.ozon.ru/",
    },
    Site {
        words: &[
            "вайлдберриз",
            "вайлдберис",
            "вайлдбериз",
            "вайлдберриса",
            "вилдберриз",
            "wildberries",
            "вб",
        ],
        url: "https://www.wildberries.ru/",
    },
    Site {
        words: &["алиэкспресс", "алиэкспрес", "алиэкспрессе", "aliexpress"],
        url: "https://aliexpress.ru/",
    },
    Site {
        words: &[
            "сбербанк",
            "сбербанка",
            "сбербанке",
            "сбер",
            "сбера",
            "sberbank",
        ],
        url: "https://www.sberbank.ru/",
    },
    Site {
        words: &["тинькофф", "тинькоф", "tinkoff"],
        url: "https://www.tbank.ru/",
    },
    Site {
        words: &["госуслуги", "госуслуг", "госуслугах", "gosuslugi"],
        url: "https://www.gosuslugi.ru/",
    },
    Site {
        words: &["кинопоиск", "кинопоиска", "kinopoisk"],
        url: "https://www.kinopoisk.ru/",
    },
    Site {
        words: &["хедхантер", "хэдхантер", "хедхантера"],
        url: "https://hh.ru/",
    },
    Site {
        words: &["карты", "карту", "карта", "картах", "maps"],
        url: "https://www.google.com/maps",
    },
    Site {
        words: &["переводчик", "переводчика", "переводчике", "translate"],
        url: "https://translate.google.com/",
    },
    Site {
        words: &["погода", "погоду", "погоды", "погоде"],
        url: "https://yandex.ru/pogoda/",
    },
    Site {
        words: &["яндекс карты", "yandex карты", "yandex maps"],
        url: "https://yandex.ru/maps/",
    },
    Site {
        words: &["яндекс переводчик", "yandex переводчик", "yandex translate"],
        url: "https://translate.yandex.ru/",
    },
    Site {
        words: &["гугл диск", "гугл драйв", "google диск", "google drive"],
        url: "https://drive.google.com/",
    },
    Site {
        words: &[
            "гугл документы",
            "гугл докс",
            "google документы",
            "google docs",
        ],
        url: "https://docs.google.com/document/",
    },
    Site {
        words: &["гугл таблицы", "google таблицы", "google sheets"],
        url: "https://docs.google.com/spreadsheets/",
    },
    Site {
        words: &["гугл календарь", "google календарь", "google calendar"],
        url: "https://calendar.google.com/",
    },
];

/// Слова известных сайтов, по группам (для словаря горячих слов слуха).
pub fn site_word_groups() -> impl Iterator<Item = &'static [&'static str]> {
    SITES.iter().map(|s| s.words)
}

/// Названия сайта через запятую для поиска его вкладки по заголовку («ютуб,…,youtube»).
#[must_use]
pub fn site_titles(name: &str) -> Option<String> {
    let name = trim_edges(name);
    SITES
        .iter()
        .find(|s| s.words.iter().any(|w| eq_fold(name, w)))
        .map(|s| s.words.join(","))
}

/// На какую вкладку перейти: у известного сайта все его названия («ютуб» найдёт вкладку «youtube»), иначе
/// сами слова.
#[must_use]
pub fn tab_query(words: &str) -> String {
    site_titles(words).unwrap_or_else(|| words.to_owned())
}

/// Чьё имя говорят рядом с названием сайта, и как оно стоит в адресе.
const MAKERS: &[(&str, &[&str])] = &[
    ("google", &["гугл", "гугла", "google"]),
    ("yandex", &["яндекс", "яндекса", "yandex"]),
];

/// Самый длинный адрес, который берём от хозяина.
const MAX_URL_CHARS: usize = 300;

/// Адрес сайта по названию из таблицы. `None` — такого названия нет.
#[must_use]
pub(crate) fn known_site_url(name: &str) -> Option<&'static str> {
    let one = |name: &str| {
        let name = trim_edges(name);
        SITES
            .iter()
            .find(|s| s.words.iter().any(|w| eq_fold(name, w)))
            .map(|s| s.url)
    };
    one(name).or_else(|| {
        // «Гугл карты», «переводчик гугла»: сайт назван вместе с тем, чей он.
        let (first, last) = name.trim().split_once(char::is_whitespace)?;
        [(first, last), (last, first)]
            .into_iter()
            .find_map(|(maker, site)| {
                let is = |(_, words): &&(&str, &[&str])| words.iter().any(|w| eq_fold(maker, w));
                let (host, _) = MAKERS.iter().find(is)?;
                // «Гугл погода»: погода из таблицы лежит у другого, и это уже вопрос поиску.
                one(site).filter(|url| bare_host(url).split('.').any(|part| part == *host))
            })
    })
}

/// Это узел сайта из таблицы (`www.youtube.com`, `youtube.com`), на любом его языке.
#[must_use]
pub fn known_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    SITES.iter().any(|s| {
        s.url
            .trim_start_matches("https://")
            .strip_suffix('/')
            .is_some_and(|h| any_language(h) == any_language(&host))
    })
}

/// Узел без языка впереди: `en.wikipedia.org` и `ru.wikipedia.org` это один сайт, и `m.youtube.com`
/// тот же `youtube.com`. У коротких имён (`ab.co.uk`, `ru.vk.com`) узел остаётся целым: за языком
/// там может стоять не сайт, а зона.
#[must_use]
pub fn any_language(host: &str) -> &str {
    let bare = host.strip_prefix("www.").unwrap_or(host);
    let Some((first, rest)) = bare.split_once('.') else {
        return bare;
    };
    let language = first.len() == 2 && first.bytes().all(|b| b.is_ascii_alphabetic());
    let name = rest.rsplit('.').nth(1).unwrap_or("");
    if (language || first == "m") && name.len() > 3 {
        any_language(rest)
    } else {
        bare
    }
}

/// Узел адреса без схемы, пути и `www.`, строчными; порт остаётся, кириллица становится `xn--`,
/// как её пишет браузер. Пусто, если адрес двусмысленный (`\\`, `имя@узел`, пробелы): разные
/// разборщики увидели бы в нём разные узлы.
#[must_use]
pub fn bare_host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if host.contains(['\\', '@']) || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return String::new();
    }
    let host = if host.is_ascii() {
        host.to_lowercase()
    } else {
        let (name, port) = host.split_once(':').unwrap_or((host, ""));
        let Ok(name) = idna::domain_to_ascii(name) else {
            return String::new();
        };
        if port.is_empty() {
            name
        } else {
            format!("{name}:{port}")
        }
    };
    host.strip_prefix("www.")
        .map_or(host.clone(), str::to_owned)
}

/// Узел так, как его читает человек: `xn--…` обратно буквами.
#[must_use]
pub fn shown_host(host: &str) -> String {
    idna::domain_to_unicode(host.split(':').next().unwrap_or(host)).0
}

/// Произнёс ли хозяин именно этот адрес целиком, с путём и параметрами.
#[must_use]
pub fn address_named(phrase: &str, url: &str) -> bool {
    let key = |u: &str| {
        let rest = u.split_once("://").map_or(u, |(_, r)| r);
        let tail = rest.find(['/', '?', '#']).map_or("", |i| &rest[i..]);
        (bare_host(u), tail.trim_end_matches('/').to_owned())
    };
    let wanted = key(url);
    !wanted.0.is_empty()
        && spoken(phrase).any(|w| site_url(w).is_some_and(|said| key(&said) == wanted))
}

/// Слова фразы, в которых может стоять адрес.
fn spoken(phrase: &str) -> impl Iterator<Item = &str> {
    phrase
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '«' | '»' | '"'))
        .map(trim_edges)
        .filter(|w| !w.is_empty())
}

/// Узел тот же или его поддомен.
#[must_use]
pub fn same_site(host: &str, named: &str) -> bool {
    host == named
        || host
            .strip_suffix(named)
            .is_some_and(|sub| sub.ends_with('.') && named.contains('.'))
}

/// Назвал ли хозяин этот сайт в своей фразе: адресом («example.com») или известным названием
/// («википедия»). С `loose` годится и имя без зоны («shopify» для `shopify.com`): только пока
/// мозг не видел чужих страниц, иначе зону могла бы подсказать страница.
#[must_use]
pub fn site_named(phrase: &str, url: &str, loose: bool) -> bool {
    named_host(phrase, url, loose).is_some()
}

/// Узел, который хозяин назвал сам, если адрес ведёт на него или на его поддомен: для
/// `ru.shop.example` и слов «на shop.example» это `shop.example`.
#[must_use]
pub fn named_host(phrase: &str, url: &str, loose: bool) -> Option<String> {
    let host = bare_host(url);
    if host.is_empty() {
        return None;
    }
    let name = host.split(':').next().unwrap_or(&host);
    let label = name.rsplit('.').nth(1).unwrap_or("");
    spoken(phrase).find_map(|w| {
        let said = bare_host(w);
        if (said.contains('.') || said.contains(':') || w.contains("://"))
            && same_site(&host, &said)
        {
            return Some(said);
        }
        if let Some(known) = known_site_url(w)
            .map(bare_host)
            .filter(|known| same_site(&host, known))
        {
            return Some(known);
        }
        // Имя без зоны: `admin.shopify.com` → `shopify.com`.
        (loose && label.chars().count() >= 4 && w.to_lowercase() == label).then(|| {
            let sub = name.rsplit('.').skip(2).map(|p| p.len() + 1).sum::<usize>();
            host[sub..].to_owned()
        })
    })
}

/// Зоны не латиницей, которые можно назвать без `https://`.
const ZONES: &[&str] = &[
    "рф",
    "рус",
    "онлайн",
    "сайт",
    "москва",
    "дети",
    "орг",
    "ком",
    "укр",
    "бел",
    "қаз",
    "срб",
    "мкд",
    "бг",
    "ею",
];

/// Адрес из слова с точкой (`example.com`, `https://example.com/a`): добавляет `https://`.
///
/// Только одно слово без пробелов и управляющих символов, в имени есть латинская буква
/// и точка внутри («file.txt» тоже сойдёт, но Chrome такое откроет как поиск или откажет).
fn domain_url(word: &str) -> Option<String> {
    let w = trim_edges(word);
    if w.is_empty() || w.chars().count() > MAX_URL_CHARS || w.chars().any(char::is_whitespace) {
        return None;
    }
    if w.starts_with("https://") || w.starts_with("http://") {
        return Some(w.to_owned());
    }
    let host = w.split(['/', '?', '#']).next().unwrap_or(w);
    let dotted = host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && if host.is_ascii() {
            host.chars().any(|c| c.is_ascii_alphabetic())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        } else {
            // «отчёт.правка» это имя файла, а «магазин.рф» сайт: различает только зона.
            let zone = host.rsplit('.').next().unwrap_or("").to_lowercase();
            (ZONES.contains(&zone.as_str()) || zone.is_ascii() && zone.len() >= 2)
                && host
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
                && idna::domain_to_ascii(host).is_ok()
        };
    dotted.then(|| format!("https://{w}"))
}

/// Адрес для просьбы «открой сайт …»: название из таблицы или адрес с точкой.
///
/// Используется строкой плана `site <имя или адрес>`. Всё прочее — `None`: угадывать адрес нельзя.
#[must_use]
pub fn site_url(name: &str) -> Option<String> {
    known_site_url(name)
        .map(str::to_owned)
        .or_else(|| domain_url(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_and_forms() {
        assert_eq!(
            site_url("ютуб").as_deref(),
            Some("https://www.youtube.com/")
        );
        assert_eq!(
            site_url("YouTube").as_deref(),
            Some("https://www.youtube.com/")
        );
        assert_eq!(site_url("ВК").as_deref(), Some("https://vk.com/"));
        assert_eq!(
            site_url("гугл"),
            None,
            "гугл — окно Chrome из каталога программ"
        );
        // Сайт назван вместе с тем, чей он: 25.12 вместо карт и переводчика открылся поиск о них.
        for (said, url) in [
            ("гугл карты", Some("https://www.google.com/maps")),
            ("Google Переводчик", Some("https://translate.google.com/")),
            ("переводчик гугла", Some("https://translate.google.com/")),
            ("яндекс погода", Some("https://yandex.ru/pogoda/")),
            ("яндекс карты", Some("https://yandex.ru/maps/")),
            ("гугл погода", None),
            ("гугл котики", None),
            ("гугл карты казани", None),
        ] {
            assert_eq!(site_url(said).as_deref(), url, "{said}");
        }
    }

    #[test]
    fn a_site_is_named_by_address_or_known_name_only() {
        let yes = |p: &str, u: &str| assert!(site_named(p, u, false), "{p} {u}");
        let no = |p: &str, u: &str| assert!(!site_named(p, u, false), "{p} {u}");
        yes(
            "узнай цену на example.com, пожалуйста",
            "https://www.example.com/a",
        );
        yes(
            "зайди на http://127.0.0.1:8101/ и найди",
            "http://127.0.0.1:8101/x",
        );
        yes(
            "найди в википедии про Рим",
            "https://ru.wikipedia.org/wiki/x",
        );
        yes("посмотри example.com", "https://shop.example.com/");
        no("посмотри example.com", "https://example.com.evil.org/");
        no("посмотри example.com", "https://notexample.com/");
        no("посмотри example.com", "https://example.com@evil.org/");
        no("посмотри shop.example.com", "https://example.com/");
        no("зайди на http://127.0.0.1:8101/", "http://127.0.0.1:9000/");
        no("найди на shopify тарифы", "https://shopify.evil/");
        assert!(site_named(
            "найди на shopify тарифы",
            "https://www.shopify.com/",
            true
        ));
        no("сколько стоит лампа.", "https://evil.org/");
        no("посмотри shop.example", "https://evil.org\\@shop.example/");
        no("напиши на ivan@shop.example", "https://shop.example/");
        yes("цена на магазин.рф", "https://xn--80aairftm.xn--p1ai/a");
        yes("цена на магазин.рф", "https://магазин.рф/");
    }

    #[test]
    fn a_site_is_the_same_in_every_language() {
        for (a, b, same) in [
            ("ru.wikipedia.org", "en.wikipedia.org", true),
            ("ru.wikipedia.org", "de.m.wikipedia.org", true),
            ("m.youtube.com", "www.youtube.com", true),
            ("ab.co.uk", "cd.co.uk", false),
            ("wikipedia.org", "wikipedia.example.org", false),
            ("mail.google.com", "google.com", false),
        ] {
            assert_eq!(any_language(a) == any_language(b), same, "{a} {b}");
        }
        assert!(known_host("en.wikipedia.org"));
        assert!(!known_host("en.wikipedia.example.org"));
    }

    #[test]
    fn only_the_very_address_counts_as_said() {
        let said = "посмотри shop.example/item?sku=5 и магазин.рф";
        assert!(address_named(said, "https://shop.example/item?sku=5"));
        assert!(address_named(said, "https://xn--80aairftm.xn--p1ai/"));
        assert!(!address_named(said, "https://shop.example/item?sku=6"));
        assert!(!address_named(said, "https://shop.example/logout"));
        assert_eq!(shown_host("xn--80aairftm.xn--p1ai"), "магазин.рф");
    }

    #[test]
    fn domains_get_https() {
        assert_eq!(
            site_url("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            site_url("news.example.com/a?b=1").as_deref(),
            Some("https://news.example.com/a?b=1")
        );
        assert_eq!(
            site_url("http://example.com/").as_deref(),
            Some("http://example.com/")
        );
    }

    #[test]
    fn junk_is_not_an_address() {
        for s in [
            "",
            "котики",
            "две точки..",
            ".com",
            "a b.com",
            "1.5",
            "отчёт.правка",
        ] {
            assert_eq!(site_url(s), None, "{s}");
        }
    }
}
