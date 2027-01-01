//! Страницы, где главное ролик: по адресу видно, что после открытия он должен пойти.
//!
//! Новый сайт это строка в [`PAGES`] и ничего больше.

use crate::links::site_name;
use crate::url::parse_http;

/// Имя сайта без зоны и кусок пути, по которому узнаётся страница одного ролика.
const PAGES: &[(&str, &str)] = &[
    ("youtube", "/watch?"),
    ("youtube", "/shorts/"),
    ("youtube", "/live/"),
    ("youtu", "/"),
    ("rutube", "/video/"),
    ("dailymotion", "/video/"),
    ("tiktok", "/video/"),
    ("twitch", "/videos/"),
    ("vk", "/video-"),
    ("vkvideo", "/video-"),
];

/// Страница ли это одного ролика.
#[must_use]
pub fn is_video(url: &str) -> bool {
    let full = if url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let Ok(address) = parse_http(&full) else {
        return false;
    };
    let host = address.host().to_lowercase();
    let after = full.split_once("://").map_or("", |(_, rest)| rest);
    let path = after.find('/').map_or("", |at| &after[at..]);
    PAGES.iter().any(|(name, part)| {
        site_name(&host) == *name && path.len() > part.len() && path.contains(part)
    })
}

#[cfg(test)]
mod tests {
    use super::is_video;

    #[test]
    fn a_page_of_one_video_is_known_by_its_address() {
        for url in [
            "https://www.youtube.com/watch?v=1",
            "m.youtube.com/watch?v=1",
            "https://youtu.be/abc",
            "https://rutube.ru/video/1a/",
        ] {
            assert!(is_video(url), "{url}");
        }
        for url in [
            "https://www.youtube.com/",
            "https://www.youtube.com/results?search_query=/watch",
            "https://youtu.be/",
            "https://example.com/watch?v=1",
            "javascript:alert(1)",
        ] {
            assert!(!is_video(url), "{url}");
        }
    }
}
