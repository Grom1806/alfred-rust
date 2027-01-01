//! Решение «куда открыть адрес»: никогда не новое окно, новая вкладка только по явной просьбе.

use crate::driver::TabInfo;
use crate::url::HttpUrl;

/// Что сделать с адресом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenPlan {
    /// Такая страница уже открыта: просто показать её.
    Activate(String),
    /// Загрузить адрес в существующую вкладку.
    Navigate(String),
    /// Создать вкладку (в том же окне).
    NewTab,
}

/// Выбрать план. `mru` — вкладка, которой Альфред пользовался последней.
pub(crate) fn plan_open(
    tabs: &[TabInfo],
    target: &HttpUrl,
    mru: Option<&str>,
    new_tab: bool,
) -> OpenPlan {
    if new_tab {
        return OpenPlan::NewTab;
    }
    let key = target.page_key();
    let same = |t: &&TabInfo| crate::url::parse_http(&t.url).is_ok_and(|u| u.page_key() == key);
    // При нескольких одинаковых предпочитаем ту, что Альфред держал последней.
    let hit = tabs
        .iter()
        .filter(same)
        .find(|t| Some(t.id.as_str()) == mru)
        .or_else(|| tabs.iter().find(same));
    if let Some(t) = hit {
        return OpenPlan::Activate(t.id.clone());
    }
    if let Some(t) = tabs.iter().find(|t| Some(t.id.as_str()) == mru) {
        return OpenPlan::Navigate(t.id.clone());
    }
    match tabs.last() {
        Some(t) => OpenPlan::Navigate(t.id.clone()),
        None => OpenPlan::NewTab,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url::parse_http;

    fn tab(id: &str, url: &str) -> TabInfo {
        TabInfo {
            id: id.into(),
            title: String::new(),
            url: url.into(),
            opener: None,
        }
    }

    #[test]
    fn same_origin_and_path_activates() {
        let tabs = [tab("A", "https://a.com/x?q=1"), tab("B", "https://b.com/")];
        let t = parse_http("https://a.com/x#frag").unwrap();
        assert_eq!(
            plan_open(&tabs, &t, Some("B"), false),
            OpenPlan::Activate("A".into())
        );
    }

    #[test]
    fn different_page_navigates_mru_never_new_window() {
        let tabs = [tab("A", "https://a.com/"), tab("B", "https://b.com/")];
        let t = parse_http("https://c.com/").unwrap();
        assert_eq!(
            plan_open(&tabs, &t, Some("A"), false),
            OpenPlan::Navigate("A".into())
        );
        // MRU неизвестна или закрыта: берём последнюю вкладку
        assert_eq!(
            plan_open(&tabs, &t, None, false),
            OpenPlan::Navigate("B".into())
        );
        assert_eq!(
            plan_open(&tabs, &t, Some("Z"), false),
            OpenPlan::Navigate("B".into())
        );
    }

    #[test]
    fn different_path_same_origin_navigates() {
        let tabs = [tab("A", "https://a.com/one")];
        let t = parse_http("https://a.com/two").unwrap();
        assert_eq!(
            plan_open(&tabs, &t, Some("A"), false),
            OpenPlan::Navigate("A".into())
        );
    }

    #[test]
    fn new_tab_only_when_asked_or_no_tabs() {
        let tabs = [tab("A", "https://a.com/")];
        let t = parse_http("https://a.com/").unwrap();
        assert_eq!(plan_open(&tabs, &t, None, true), OpenPlan::NewTab);
        assert_eq!(plan_open(&[], &t, None, false), OpenPlan::NewTab);
    }

    #[test]
    fn duplicates_prefer_mru() {
        let tabs = [tab("A", "https://a.com/"), tab("B", "https://a.com/")];
        let t = parse_http("https://a.com/").unwrap();
        assert_eq!(
            plan_open(&tabs, &t, Some("B"), false),
            OpenPlan::Activate("B".into())
        );
        assert_eq!(
            plan_open(&tabs, &t, None, false),
            OpenPlan::Activate("A".into())
        );
    }

    #[test]
    fn internal_pages_never_match() {
        let tabs = [tab("A", "chrome://newtab/")];
        let t = parse_http("https://a.com/").unwrap();
        assert_eq!(
            plan_open(&tabs, &t, None, false),
            OpenPlan::Navigate("A".into())
        );
    }
}
