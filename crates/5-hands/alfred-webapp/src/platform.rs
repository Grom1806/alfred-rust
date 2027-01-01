//! Опознание платформы по признакам страницы. Признаки лежат в данных (`data/platforms.json`),
//! а не в логике: новая платформа добавляется строкой, остальной код её имени не знает. Незнакомая
//! платформа не мешает: всё остальное работает по устройству страницы.

use serde::Deserialize;

use crate::model::Page;

/// Данные платформ, вшитые в программу.
const DATA: &str = include_str!("../data/platforms.json");

/// Один признак. Заполнено ровно одно поле.
#[derive(Debug, Clone, Default, Deserialize)]
struct Signal {
    #[serde(rename = "gen")]
    generator: Option<String>,
    link: Option<String>,
    script: Option<String>,
    body: Option<String>,
    global: Option<String>,
    attr: Option<String>,
    host: Option<String>,
}

/// Платформа.
#[derive(Debug, Clone, Deserialize)]
pub struct Platform {
    /// Короткое имя для книги.
    pub id: String,
    /// Название для речи.
    pub label: String,
    /// Где обычно панель управления (начала путей).
    #[serde(default)]
    pub admin: Vec<String>,
    /// Куски адреса, по которым ссылка меняет данные или разлогинивает: не обходятся.
    #[serde(default)]
    pub avoid: Vec<String>,
    signals: Vec<Signal>,
}

/// Список платформ.
#[derive(Debug, Clone)]
pub struct Platforms(Vec<Platform>);

impl Default for Platforms {
    fn default() -> Self {
        Self::builtin()
    }
}

impl Platforms {
    /// Вшитый список.
    #[must_use]
    pub fn builtin() -> Self {
        Self(serde_json::from_str(DATA).unwrap_or_default())
    }

    /// Свой список (данные, а не код): для тестов и для платформ, добавленных хозяином.
    ///
    /// # Errors
    /// Данные не разобраны.
    pub fn from_json(raw: &str) -> Result<Self, &'static str> {
        serde_json::from_str(raw)
            .map(Self)
            .map_err(|_| "данные платформ не разобраны")
    }

    /// Имена глобальных переменных, о которых скрипту снимка стоит спросить.
    #[must_use]
    pub fn globals(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .0
            .iter()
            .flat_map(|p| p.signals.iter().filter_map(|s| s.global.as_deref()))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Какая платформа, если уверенно (два разных признака или один сильный): самая вероятная.
    #[must_use]
    pub fn detect(&self, page: &Page) -> Option<&Platform> {
        let mut best: Option<(&Platform, u32)> = None;
        for p in &self.0 {
            let score: u32 = p.signals.iter().map(|s| weight(s, page)).sum();
            if score >= 2 && best.is_none_or(|(_, b)| score > b) {
                best = Some((p, score));
            }
        }
        best.map(|(p, _)| p)
    }

    /// Платформа по короткому имени.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Platform> {
        self.0.iter().find(|p| p.id == id)
    }
}

fn contains_ci(hay: &[Box<str>], needle: &str) -> bool {
    let n = needle.to_lowercase();
    hay.iter().any(|h| h.to_lowercase().contains(&n))
}

/// Вес признака: генератор и глобальное имя сильные (2), остальные слабые (1).
fn weight(s: &Signal, page: &Page) -> u32 {
    if let Some(g) = &s.generator {
        return if page.generator.to_lowercase().contains(g) {
            2
        } else {
            0
        };
    }
    if let Some(g) = &s.global {
        return if contains_ci(&page.globals, g) { 2 } else { 0 };
    }
    if let Some(x) = &s.link {
        return u32::from(contains_ci(&page.links, x));
    }
    if let Some(x) = &s.script {
        return u32::from(contains_ci(&page.scripts, x));
    }
    if let Some(x) = &s.body {
        return u32::from(contains_ci(&page.body, x));
    }
    if let Some(x) = &s.attr {
        return u32::from(contains_ci(&page.attrs, x));
    }
    if let Some(x) = &s.host {
        return u32::from(page.host.to_lowercase().ends_with(x.as_str())) * 2;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(f: impl FnOnce(&mut Page)) -> Page {
        let mut p = Page::default();
        f(&mut p);
        p
    }

    #[test]
    fn data_parses_and_detects_by_independent_signals() {
        let ps = Platforms::builtin();
        assert!(ps.0.len() >= 10, "данные платформ не разобраны");
        let wp = page(|p| {
            p.generator = "WordPress 6.8".into();
        });
        assert_eq!(ps.detect(&wp).map(|p| p.id.as_str()), Some("wordpress"));
        let shop = page(|p| p.globals = vec!["Shopify".into()]);
        assert_eq!(ps.detect(&shop).map(|p| p.id.as_str()), Some("shopify"));
        // слабые признаки по одному ничего не доказывают
        let weak = page(|p| p.body = vec!["wp-admin".into()]);
        assert!(ps.detect(&weak).is_none());
        assert!(ps.detect(&Page::default()).is_none());
    }

    #[test]
    fn own_data_adds_platform_without_code() {
        let ps = Platforms::from_json(
            r#"[{"id":"x","label":"X","signals":[{"attr":"data-x-app"},{"script":"x.example"}]}]"#,
        )
        .unwrap();
        let p = page(|p| {
            p.attrs = vec!["data-x-app".into()];
            p.scripts = vec!["cdn.x.example/a".into()];
        });
        assert_eq!(ps.detect(&p).map(|p| p.id.as_str()), Some("x"));
    }
}
