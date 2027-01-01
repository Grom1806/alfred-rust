//! Что Альфред знает о сайте: платформа, страницы-образцы, пути к ним и что на них можно делать.
//! Это его собственная карта, а не чужой текст: подписи внутри чужие и лишь сопоставляются со
//! словами хозяина.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::kinds::Kind;
use crate::vocab::Act;

/// Предел страниц одного сайта.
pub const MAX_PAGES: usize = 60;
/// Предел сайтов в книге.
const MAX_SITES: usize = 40;
/// Предел файла книги, байт.
const FILE_CAP: usize = 600_000;

/// Шаг пути: подпись ссылки и куда она вела.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop {
    /// Подпись ссылки.
    pub label: Box<str>,
    /// Путь с запросом.
    pub href: Box<str>,
}

/// Что умеет страница (по смыслу подписей её кнопок и ссылок).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Know {
    /// Полей, которые можно заполнить.
    pub fields: u16,
    /// Из них обязательных.
    pub required: u16,
    /// Строк в таблице.
    pub rows: u32,
    /// Смыслы кнопок и ссылок.
    pub acts: Vec<Act>,
}

/// Страница-образец.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Ключ образца (`kinds::template_key`).
    pub key: Box<str>,
    /// Адрес, по которому застали страницу.
    pub href: Box<str>,
    /// Заголовок.
    pub title: Box<str>,
    /// Вид.
    pub kind: Kind,
    /// Путь от входа по меню.
    pub path: Vec<Hop>,
    /// Что умеет.
    pub know: Know,
    /// Названия полей формы (для подбора слов хозяина к полям).
    pub labels: Vec<Box<str>>,
}

/// Сайт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// Хост.
    pub host: Box<str>,
    /// Платформа, если опознана.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Box<str>>,
    /// Версия по генератору (или «1»).
    pub version: Box<str>,
    /// Страницы-образцы.
    pub pages: Vec<Note>,
    /// Сколько ссылок пропущено как опасные или чужие.
    #[serde(default)]
    pub skipped: u32,
    /// Обход кончился по пределу, а разделы ещё оставались.
    #[serde(default)]
    pub partial: bool,
    /// Когда обошли, секунды с начала эпохи.
    #[serde(default)]
    pub at: u64,
}

impl Site {
    /// Страница по ключу образца.
    #[must_use]
    pub fn page(&self, key: &str) -> Option<&Note> {
        self.pages.iter().find(|n| n.key.as_ref() == key)
    }

    /// Страницы нужного вида.
    pub fn of_kind(&self, kind: Kind) -> impl Iterator<Item = &Note> {
        self.pages.iter().filter(move |n| n.kind == kind)
    }

    /// Найти страницу по словам хозяина («добавить товар», «заказы»). Подходит та, у которой
    /// слова хозяина покрыты подписью пути и заголовком лучше всего; при равенстве угадывать
    /// нельзя, и ответ пустой.
    #[must_use]
    pub fn find(&self, words: &str) -> Option<&Note> {
        let want = tokens(words);
        if want.is_empty() {
            return None;
        }
        let mut best: Option<(&Note, f32)> = None;
        let mut tie = false;
        for n in &self.pages {
            let mut have = tokens(&n.title);
            for h in &n.path {
                have.extend(tokens(&h.label));
            }
            let hit = want
                .iter()
                .filter(|w| have.iter().any(|h| similar(w, h)))
                .count();
            #[allow(clippy::cast_precision_loss)]
            let score = hit as f32 / want.len() as f32;
            if score < 0.99 {
                continue;
            }
            // Короче путь: ближе к тому, что назвали.
            #[allow(clippy::cast_precision_loss)]
            let score = score - n.path.len() as f32 * 0.01;
            match best {
                Some((_, b)) if (score - b).abs() < 1e-6 => tie = true,
                Some((_, b)) if score < b => {}
                _ => {
                    best = Some((n, score));
                    tie = false;
                }
            }
        }
        if tie { None } else { best.map(|b| b.0) }
    }
}

/// Слова подписи: буквы и цифры, нижний регистр, без слов короче двух знаков.
pub(crate) fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

/// Совпадают ли слова с точностью до окончания: «товар» и «товары».
pub(crate) fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let n = a.chars().count().min(b.chars().count());
    n >= 4 && {
        let k = n - 1;
        a.chars().take(k).eq(b.chars().take(k))
    }
}

/// Книга известных сайтов: JSON-файл с пределами, самые давние вытесняются.
#[derive(Debug, Default)]
pub struct SiteBook {
    path: Option<PathBuf>,
    sites: BTreeMap<String, Site>,
}

impl SiteBook {
    /// Только в памяти.
    #[must_use]
    pub fn memory() -> Self {
        Self::default()
    }

    /// Открыть файл (нет файла или он испорчен: пустая книга).
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        let sites = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            sites,
        }
    }

    /// Сайт по хосту.
    #[must_use]
    pub fn get(&self, host: &str) -> Option<&Site> {
        self.sites.get(host)
    }

    /// Положить сайт и записать файл.
    ///
    /// # Errors
    /// Файл не записался; в памяти запись остаётся.
    pub fn put(&mut self, mut site: Site) -> std::io::Result<()> {
        site.pages.truncate(MAX_PAGES);
        self.sites.insert(site.host.to_string(), site);
        // Полный файл вытесняет давние сайты, а не перестаёт записывать новые.
        while self.sites.len() > MAX_SITES
            || (self.sites.len() > 1 && self.json()?.len() > FILE_CAP)
        {
            let oldest = self
                .sites
                .iter()
                .min_by_key(|(_, s)| s.at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => self.sites.remove(&k),
                None => break,
            };
        }
        self.save()
    }

    fn json(&self) -> std::io::Result<String> {
        serde_json::to_string(&self.sites).map_err(std::io::Error::other)
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let json = self.json()?;
        if json.len() > FILE_CAP {
            return Err(std::io::Error::other("книга сайтов слишком велика"));
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(key: &str, title: &str, labels: &[&str]) -> Note {
        Note {
            key: key.into(),
            href: key.into(),
            title: title.into(),
            kind: Kind::Form,
            path: labels
                .iter()
                .map(|l| Hop {
                    label: (*l).into(),
                    href: key.into(),
                })
                .collect(),
            know: Know {
                fields: 2,
                required: 1,
                rows: 0,
                acts: vec![],
            },
            labels: vec![],
        }
    }

    fn site(pages: Vec<Note>) -> Site {
        Site {
            host: "h".into(),
            platform: None,
            version: "1".into(),
            pages,
            skipped: 0,
            partial: false,
            at: 1,
        }
    }

    #[test]
    fn find_matches_words_with_endings_and_refuses_to_guess() {
        let s = site(vec![
            note("/a", "Products", &["Catalog", "Add product"]),
            note("/b", "Orders", &["Orders"]),
            note("/c", "Товары", &["Каталог", "Товары"]),
        ]);
        assert_eq!(s.find("add products").map(|n| n.key.as_ref()), Some("/a"));
        assert_eq!(s.find("заказы"), None);
        assert_eq!(s.find("orders").map(|n| n.key.as_ref()), Some("/b"));
        assert_eq!(s.find("товар").map(|n| n.key.as_ref()), Some("/c"));
        let twins = site(vec![
            note("/a", "Posts", &["Posts"]),
            note("/b", "Posts", &["Posts"]),
        ]);
        assert_eq!(twins.find("posts"), None);
    }

    #[test]
    fn book_roundtrips_and_evicts_oldest() {
        let dir = std::env::temp_dir().join(format!("alfred-webapp-{}", std::process::id()));
        let path = dir.join("sites.json");
        let mut b = SiteBook::open(path.clone());
        for i in 0..=MAX_SITES {
            let mut s = site(vec![]);
            s.host = format!("h{i}").into();
            s.at = i as u64;
            b.put(s).unwrap();
        }
        assert!(b.get("h0").is_none());
        let again = SiteBook::open(path);
        assert!(again.get(&format!("h{MAX_SITES}")).is_some());
        let _ = fs::remove_dir_all(dir);
    }
}
