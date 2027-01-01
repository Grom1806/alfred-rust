//! Тесты карты сайтов.

use super::*;
use serde_json::json;

fn collected(url_path: &str, elems: &serde_json::Value) -> String {
    json!({"o": "https://Site.com", "p": url_path, "e": elems, "ms": 4.0}).to_string()
}

fn book() -> SiteBook {
    let mut b = SiteBook::new();
    b.learn(&collected(
        "/watch?v=abc123",
        &json!([
            ["button", "Настройки", "#settings", "", "menu", 1],
            [
                "link",
                "Подписаться",
                "[data-testid=\"sub\"]",
                "https://site.com/user/42?token=SECRET",
                "main",
                1
            ],
            ["input", "Поиск", "#q", "", "head", 1],
            ["secret", "Пароль хозяина", "#pw", "", "form", 1],
            ["button", "Скрытая", "#h", "", "menu", 0],
        ]),
    ));
    b
}

#[test]
fn patterns_collapse_ids_and_query_values() {
    assert_eq!(pattern("/watch?v=dQw4w9WgXcQ&t=5#x"), "/watch?t=*&v=*");
    assert_eq!(pattern("/user/12345/posts"), "/user/*/posts");
    assert_eq!(pattern(""), "/");
    let (o, p) = origin_and_pattern("HTTPS://Site.com:8443/a/b?q=1").unwrap();
    assert_eq!(
        (o.as_str(), p.as_str()),
        ("https://site.com:8443", "/a/b?q=*")
    );
    assert!(origin_and_pattern("javascript:alert(1)").is_none());
}

#[test]
fn secrets_keep_only_role_and_no_values_or_tokens() {
    let b = book();
    let o = b.origins.get("https://site.com").unwrap();
    let e = &o.pg[0].e;
    let secret = e.iter().find(|e| e.role() == "secret").unwrap();
    assert!(secret.name().is_empty() && secret.sel().is_empty());
    let json = serde_json::to_string(o).unwrap();
    assert!(
        !json.contains("SECRET") && !json.contains("Пароль хозяина"),
        "{json}"
    );
    // шаблон ссылки без значений параметров
    assert!(json.contains("/user/*?token=*"));
}

#[test]
fn lookup_is_phonetic_unique_and_skips_hidden_and_fields() {
    let mut b = book();
    let url = "https://site.com/watch?v=zzz999";
    let hit = b.lookup(url, "настроики", Want::Click).unwrap();
    assert_eq!(&*hit.sel, "#settings");
    assert!(b.lookup(url, "скрытая", Want::Click).is_none());
    assert!(b.lookup(url, "поиск", Want::Click).is_none());
    assert_eq!(&*b.lookup(url, "поиск", Want::Field).unwrap().sel, "#q");
    assert!(b.lookup(url, "погода", Want::Click).is_none());
    assert!(
        b.lookup("https://other.com/", "настройки", Want::Click)
            .is_none()
    );
}

#[test]
fn two_equal_labels_are_ambiguous() {
    let mut b = SiteBook::new();
    b.learn(&collected(
        "/",
        &json!([
            ["button", "Купить", "#a", "", "", 1],
            ["button", "Купить", "#b", "", "", 1]
        ]),
    ));
    assert!(
        b.lookup("https://site.com/", "купить", Want::Click)
            .is_none()
    );
}

#[test]
fn learned_path_needs_a_miss_then_steps_then_target() {
    let mut b = book();
    let url = "https://site.com/watch?v=1";
    b.note_miss(url, "профиль");
    b.note_click(url, "аватар");
    b.note_click(url, "Профиль");
    assert_eq!(b.path_to(url, "профиль"), vec![Box::<str>::from("аватар")]);
    // прямое нажатие без промаха путей не создаёт
    b.note_click(url, "Поиск");
    assert!(b.path_to(url, "поиск").is_empty());
}

#[test]
fn labels_are_budgeted_and_menu_first() {
    let b = book();
    let l = b.labels("https://site.com/watch?v=2", 25);
    assert!(l.starts_with("Настройки"));
    assert!(l.chars().count() <= 25 && !l.contains("Пароль"));
}

#[test]
fn file_roundtrip_and_cap() {
    let dir = std::env::temp_dir().join(format!("alfred-sites-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sites.jsonl");
    let mut b = SiteBook::open(file.clone());
    b.learn(&collected(
        "/",
        &json!([["button", "Войти", "#in", "", "", 1]]),
    ));
    b.save();
    let mut again = SiteBook::open(file.clone());
    assert!(
        again
            .lookup("https://site.com/", "войти", Want::Click)
            .is_some()
    );
    assert_eq!(again.pages("https://site.com"), 1);
    std::fs::write(&file, "мусор\n{}\n").unwrap();
    assert!(SiteBook::open(file).origins.is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn debounce_and_heavy_origin() {
    let mut b = SiteBook::new();
    assert!(b.should_collect("https://a.com/x"));
    assert!(!b.should_collect("https://a.com/x"));
    assert!(b.should_collect("https://a.com/y"));
    for _ in 0..2 {
        b.learn(&json!({"o":"https://a.com","p":"/","e":[],"ms":99.0}).to_string());
    }
    b.set_debounce(Duration::ZERO);
    assert!(!b.should_collect("https://a.com/z"));
}

#[test]
fn history_keeps_ids_not_secrets_and_skips_search_and_login() {
    assert_eq!(
        visit_url("https://youtube.com/watch?v=abc123&t=5&token=SECRET#x").as_deref(),
        Some("https://youtube.com/watch?v=abc123")
    );
    assert_eq!(
        visit_url("https://habr.com/ru/articles/1/?utm=zz").as_deref(),
        Some("https://habr.com/ru/articles/1/")
    );
    for bad in [
        "https://www.google.com/search?q=x",
        "https://youtube.com/results?search_query=x",
        "https://site.com/login",
        "https://site.com/a?v=%3Cscript%3E",
        "ftp://x.com/",
    ] {
        let u = visit_url(bad);
        assert!(
            u.is_none() || !u.as_deref().unwrap().contains("script"),
            "{bad}"
        );
    }
    assert_eq!(visit_url("https://www.google.com/search?q=x"), None);
    assert_eq!(visit_url("https://site.com/login"), None);
}

#[test]
fn fuzzy_direct_open_from_history() {
    let mut b = SiteBook::new();
    b.visit(
        "https://habr.com/ru/articles/1/",
        "Rust для начинающих / Хабр",
    );
    b.visit("https://habr.com/ru/articles/2/", "Python для всех / Хабр");
    b.visit("https://example.com/rust", "Rust book");
    b.visit(
        "https://www.youtube.com/feed/history",
        "История просмотров - YouTube",
    );
    assert_eq!(
        b.find_visit("habr.com rust").as_deref(),
        Some("https://habr.com/ru/articles/1/")
    );
    assert_eq!(
        b.find_visit("youtube.com история").as_deref(),
        Some("https://www.youtube.com/feed/history")
    );
    assert_eq!(b.find_visit("habr.com java"), None);
    // Конец чужого имени это не тот сайт: просили `le.com`, а не `example.com`.
    assert_eq!(b.find_visit("le.com rust"), None);
    assert_eq!(b.find_visit(""), None);
}

#[test]
fn history_is_capped_and_saved() {
    let dir = std::env::temp_dir().join(format!("alfred-hist-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sites.jsonl");
    let mut b = SiteBook::open(file.clone());
    for i in 0..(MAX_VISITS + 20) {
        b.visit(&format!("https://s.com/p{i}"), "t");
    }
    assert_eq!(b.visits.len(), MAX_VISITS);
    b.save();
    let again = SiteBook::open(file);
    assert_eq!(again.visits.len(), MAX_VISITS);
    std::fs::remove_dir_all(&dir).unwrap();
}
