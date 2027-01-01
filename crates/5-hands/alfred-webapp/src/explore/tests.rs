//! Тесты изучения веб-платформы.

use std::collections::HashMap;

use alfred_web::{
    Browser, Driver, ForeignText, PageEvidence, Screenshot, SiteBook, TabInfo, Timings, WebError,
};

use super::*;

/// Подставной браузер: страницы это готовые ответы скрипта снимка; помнит, куда заходили.
#[derive(Default)]
struct Fake {
    pages: HashMap<&'static str, String>,
    at: String,
    visited: Vec<String>,
    timings: Timings,
    sites: SiteBook,
    mru: Option<String>,
    work: alfred_web::Work,
}

impl Driver for Fake {
    fn timings(&mut self) -> &mut Timings {
        &mut self.timings
    }
    fn sites(&mut self) -> &mut SiteBook {
        &mut self.sites
    }
    fn work(&mut self) -> &mut alfred_web::Work {
        &mut self.work
    }
    fn mru(&self) -> Option<&str> {
        self.mru.as_deref()
    }
    fn set_mru(&mut self, id: Option<&str>) {
        self.mru = id.map(str::to_owned);
    }
    fn list_tabs(&mut self) -> Result<Vec<TabInfo>, WebError> {
        Ok(vec![TabInfo {
            id: "T".into(),
            title: String::new(),
            url: self.at.clone(),
            opener: None,
        }])
    }
    fn activate(&mut self, _: &str) -> Result<(), WebError> {
        Ok(())
    }
    fn create_tab(&mut self) -> Result<String, WebError> {
        Ok("T".into())
    }
    fn close_tab_raw(&mut self, _: &str) -> Result<(), WebError> {
        Ok(())
    }
    fn navigate(
        &mut self,
        _: &str,
        url: &str,
        _: &str,
        _: &str,
    ) -> Result<(bool, PageEvidence), WebError> {
        self.visited.push(url.to_owned());
        self.at = url.to_owned();
        Ok((
            true,
            PageEvidence {
                url: ForeignText::new(url),
                title: ForeignText::new("t"),
            },
        ))
    }
    fn eval(&mut self, _: &str, expression: &str) -> Result<String, WebError> {
        if !expression.contains("const N=80,G=") {
            return Ok("[]".into());
        }
        let path = self
            .at
            .split_once("://")
            .and_then(|x| x.1.split_once('/'))
            .map_or("/".to_owned(), |x| format!("/{}", x.1));
        self.pages
            .get(path.as_str())
            .cloned()
            .ok_or(WebError::NavigationFailed)
    }
    fn settle(&mut self, _: &str) {}
    fn history_back(&mut self, _: &str) -> Result<(), WebError> {
        Ok(())
    }
    fn capture(&mut self, _: &str) -> Result<Screenshot, WebError> {
        Ok(Screenshot::new(""))
    }
    fn shutdown(&mut self) -> Result<(), WebError> {
        Ok(())
    }
}
impl Browser for Fake {}

fn page(url: &str, links: &[(&str, &str)], extra: &str) -> String {
    let nav: Vec<String> = links
        .iter()
        .map(|(n, h)| format!(r#"{{"n":"{n}","h":"{h}","g":"nav"}}"#))
        .collect();
    format!(
        r#"{{"url":"{url}","host":"127.0.0.1:9","origin":"http://127.0.0.1:9","title":"{url}","count":99,"nav":[{}]{extra}}}"#,
        nav.join(",")
    )
}

fn site_fake() -> Fake {
    let menu = [
        ("Home", "/"),
        ("Posts", "/posts"),
        ("Log out", "/logout"),
        ("Empty trash", "/posts?action=trash&_wpnonce=1"),
        ("Docs", "ext:evil.com"),
        ("Delete everything", "/purge"),
        ("Pay", "/billing"),
        ("Report", "/report.csv"),
    ];
    let mut f = Fake::default();
    f.pages.insert("/", page("/", &menu, ""));
    f.pages.insert(
        "/posts",
        page("/posts", &menu, r#","tables":[{"h":["a","b"],"r":3}]"#),
    );
    f
}

#[test]
fn explore_visits_only_safe_pages_and_never_a_trap() {
    let mut f = site_fake();
    let site = explore(
        &mut f,
        "http://127.0.0.1:9/",
        &Guard::local_only(),
        &Platforms::builtin(),
        Budget::default(),
    )
    .unwrap();
    assert_eq!(site.pages.len(), 2);
    for bad in ["logout", "trash", "purge", "billing", ".csv", "evil"] {
        assert!(
            f.visited.iter().all(|v| !v.contains(bad)),
            "зашёл на {bad}: {:?}",
            f.visited
        );
    }
    assert!(site.skipped >= 5);
    assert_eq!(site.page("/posts").unwrap().kind, Kind::List);
}

#[test]
fn foreign_site_is_refused_without_a_single_request() {
    let mut f = site_fake();
    let r = explore(
        &mut f,
        "https://shop.example.com/admin",
        &Guard::local_only(),
        &Platforms::builtin(),
        Budget::default(),
    );
    assert_eq!(r.unwrap_err(), Refusal::NotAllowed);
    assert!(f.visited.is_empty());
}

#[test]
fn owner_grant_allows_reading_but_login_page_stops() {
    let mut f = Fake::default();
    let login = r#"{"url":"/","origin":"http://127.0.0.1:9","count":50,"forms":[{"f":[{"n":"U","t":"text"},{"n":"P","t":"password","x":1}]}]}"#;
    f.pages.insert("/", login.into());
    let g = Guard::local_only().allow_read("127.0.0.1");
    let r = explore(
        &mut f,
        "http://127.0.0.1:9/",
        &g,
        &Platforms::builtin(),
        Budget::default(),
    );
    assert_eq!(r.unwrap_err(), Refusal::NeedsLogin);
}

#[test]
fn dangerous_or_foreign_links_are_never_followed() {
    let plat = Platforms::builtin();
    let wp = plat.get("wordpress");
    let l = |n: &str, h: &str| Link {
        n: n.into(),
        h: h.into(),
        ..Link::default()
    };
    for (n, h) in [
        ("Log out", "/logout"),
        ("Trash", "/posts?status=trash"),
        ("Report", "/r?_wpnonce=abc"),
        ("Home", "ext:evil.com"),
        ("Get", "/files/a.zip"),
        ("Delete all", "/items"),
        ("Pay", "/billing"),
    ] {
        assert!(!followable(&l(n, h), wp), "{n} {h}");
    }
    assert!(followable(&l("Posts", "/admin/posts"), wp));
    assert!(followable(
        &l("Settings", "/admin/settings?tab=general"),
        wp
    ));
}

#[test]
fn redirect_to_foreign_origin_is_not_read_or_mapped() {
    let mut f = Fake::default();
    let foreign = r#"{"url":"/","origin":"https://evil.example","count":99,"nav":[{"n":"Home","h":"/","g":"nav"}]}"#;
    f.pages.insert("/", foreign.into());
    let r = explore(
        &mut f,
        "http://127.0.0.1:9/",
        &Guard::local_only(),
        &Platforms::builtin(),
        Budget::default(),
    );
    assert_eq!(r.unwrap_err(), Refusal::NotAllowed);
}

#[test]
fn start_page_with_a_number_still_maps_and_empty_map_is_not_recorded() {
    let mut f = Fake::default();
    let p = page("/admin?site=5", &[("Home", "/admin?site=5")], "");
    f.pages.insert("/admin?site=5", p);
    let site = explore(
        &mut f,
        "http://127.0.0.1:9/admin?site=5",
        &Guard::local_only(),
        &Platforms::builtin(),
        Budget::default(),
    )
    .unwrap();
    assert_eq!(site.pages.len(), 1);
    let mut empty = Fake::default();
    let r = explore(
        &mut empty,
        "http://127.0.0.1:9/x",
        &Guard::local_only(),
        &Platforms::builtin(),
        Budget::default(),
    );
    assert!(r.is_err());
}

#[test]
fn iconic_links_and_record_pages_are_skipped() {
    assert!(!followable(
        &Link {
            n: "".into(),
            h: "/users/5/disable".into(),
            ..Link::default()
        },
        None
    ));
    assert!(!followable(
        &Link {
            n: "Users".into(),
            h: "/users/5/disable".into(),
            ..Link::default()
        },
        None
    ));
    assert!(has_record_id("/orders/1234"));
    assert!(has_record_id("/post.php?post=77&action=x"));
    assert!(!has_record_id("/orders?page=2"));
    assert_eq!(&*clean_href("/a?x=1&_wpnonce=z"), "/a?x=1");
}

#[test]
fn origin_and_version_helpers() {
    assert_eq!(
        origin_of("http://127.0.0.1:8080/a/b?c"),
        "http://127.0.0.1:8080"
    );
    assert_eq!(origin_of("https://x.test"), "https://x.test");
    assert_eq!(version_of("WordPress 6.8.1"), "6.8.1".into());
    assert_eq!(version_of("Custom"), "1".into());
}
