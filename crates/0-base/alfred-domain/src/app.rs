use std::fmt;

use serde::{Deserialize, Serialize};

/// Самая длинная основа имени, которую строит [`AppId::from_name`].
const SLUG_MAX: usize = 40;

/// Каноническое имя программы (`Box<str>`: на 8 байт меньше `String`, имя не растёт): `notepad`, `telegram`.
///
/// Разные слова хозяина («блокнот», «notepad.exe», `C:\Windows\notepad.exe`) приводятся
/// к одному [`AppId`] каталогом программ, поэтому сравнение целей — простое равенство.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppId(Box<str>);

impl AppId {
    /// Имя из уже нормализованной строки (строчные латинские буквы, цифры, `-`).
    ///
    /// Возвращает `None`, если строка пустая или содержит что-то кроме этого.
    pub fn new(canonical: &str) -> Option<Self> {
        let ok = !canonical.is_empty()
            && canonical
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        ok.then(|| Self(canonical.into()))
    }

    /// Имя для программы по её названию («Adobe Photoshop 2026» → `adobe-photoshop-2026`).
    ///
    /// Кириллица транслитерируется, всё прочее, кроме латиницы и цифр, становится `-`;
    /// длина не больше `SLUG_MAX` (40). Если имя уже занято (`taken`), добавляется `-2`, `-3`, …
    /// Пустое название даёт `app`. Результат всегда проходит [`AppId::new`].
    pub fn from_name(name: &str, taken: impl Fn(&str) -> bool) -> Self {
        let base = slug(name);
        let mut candidate = base.clone();
        let mut n = 1_u32;
        while taken(&candidate) {
            n += 1;
            let suffix = format!("-{n}");
            candidate.clone_from(&base);
            candidate.truncate(SLUG_MAX - suffix.len());
            while candidate.ends_with('-') {
                candidate.pop();
            }
            candidate.push_str(&suffix);
        }
        Self(candidate.into_boxed_str())
    }

    /// Имя как строка.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Основа имени: транслитерация, `[a-z0-9-]`, без повторов и краевых `-`, до `SLUG_MAX` (40).
fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len().min(SLUG_MAX * 2));
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if let Some(t) = translit(c) {
            out.push_str(t);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(SLUG_MAX);
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "app".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Русская буква латиницей (мягкий и твёрдый знаки пропадают); прочее — `None`.
const fn translit(c: char) -> Option<&'static str> {
    Some(match c {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' => "g",
        'д' => "d",
        'е' | 'ё' | 'э' => "e",
        'ж' => "zh",
        'з' => "z",
        'и' => "i",
        'й' | 'ы' => "y",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "h",
        'ц' => "c",
        'ч' => "ch",
        'ш' | 'щ' => "sh",
        'ю' => "yu",
        'я' => "ya",
        'ь' | 'ъ' => "",
        _ => return None,
    })
}

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_names_are_accepted() {
        assert!(AppId::new("notepad").is_some());
        assert!(AppId::new("Notepad").is_none());
        assert!(AppId::new("notepad.exe").is_none());
        assert!(AppId::new("").is_none());
    }

    #[test]
    fn slugs_are_canonical_and_deduped() {
        let id = |n: &str, taken: &[&str]| AppId::from_name(n, |s| taken.contains(&s));
        assert_eq!(
            id("Adobe Photoshop 2026", &[]).as_str(),
            "adobe-photoshop-2026"
        );
        assert_eq!(id("  Яндекс Музыка!! ", &[]).as_str(), "yandeks-muzyka");
        assert_eq!(id("Дискорд", &[]).as_str(), "diskord");
        assert_eq!(id("日本語", &[]).as_str(), "app");
        assert_eq!(id("", &[]).as_str(), "app");
        assert_eq!(id("Zed", &["zed"]).as_str(), "zed-2");
        assert_eq!(id("Zed", &["zed", "zed-2"]).as_str(), "zed-3");
        let long = "a".repeat(100);
        let taken = "a".repeat(40);
        let got = id(&long, &[taken.as_str()]);
        assert_eq!(got.as_str().len(), 40);
        assert!(got.as_str().ends_with("-2"));
        assert!(AppId::new(got.as_str()).is_some());
    }
}
