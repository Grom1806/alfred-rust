//! Каталог программ: слова хозяина → каноническое имя [`AppId`].

use std::collections::{HashMap, HashSet};

use alfred_domain::AppId;

use crate::normalize::{app_token, eq_fold, fold};

mod named;

/// Встроенные программы: каноническое имя, название для ответов и слова, которыми их называют.
const BUILTIN: &[(&str, &str, &[&str])] = &[
    (
        "notepad",
        "Блокнот",
        &["блокнот", "блок нот", "notepad", "нотпад"],
    ),
    (
        "calculator",
        "Калькулятор",
        &["калькулятор", "calc", "calculator", "калик", "калк"],
    ),
    (
        "telegram",
        "Телеграм",
        &["телеграм", "телеграмм", "telegram", "телега", "тг"],
    ),
    (
        "chrome",
        "Chrome",
        &[
            "хром",
            "гугл хром",
            "chrome",
            "google chrome",
            "гугл",
            "браузер",
        ],
    ),
    (
        "explorer",
        "Проводник",
        &["проводник", "explorer", "мой компьютер", "этот компьютер"],
    ),
];

/// Программа, добавляемая в каталог извне: имя, название для ответов, слова хозяина, звать ли её
/// только точным словом (на слух не угадывается и слух под неё не подстраивается).
pub type AppListing = (AppId, Box<str>, Vec<Box<str>>, bool);

/// Одна программа и её слова (уже свёрнутые).
#[derive(Debug, Clone)]
struct Entry {
    canonical: AppId,
    /// Название для ответов; `None` — говорим каноническим именем.
    display: Option<Box<str>>,
    /// Сначала слова точного пути (`exact` штук), затем «только на слух».
    aliases: Box<[Box<str>]>,
    exact: usize,
    /// Годится только точное слово.
    strict: bool,
}

impl Entry {
    fn exact_aliases(&self) -> &[Box<str>] {
        self.aliases.get(..self.exact).unwrap_or(&self.aliases)
    }

    /// Слова, которые можно угадывать на слух.
    fn heard(&self) -> &[Box<str>] {
        if self.strict { &[] } else { &self.aliases }
    }
}

/// Каталог программ.
///
/// Слова сворачиваются один раз при добавлении (`Box<str>`), поиск — линейный
/// проход по короткому срезу: на ~20 записей это дешевле `HashMap` (нет хеширования
/// и косвенности, данные лежат подряд), а сравнение идёт без выделений памяти.
///
/// Записи делятся на базовые (встроенные и добавленные через [`AppCatalog::add`]) и
/// расширение ([`AppCatalog::extend`]): расширение целиком заменяется при следующем вызове,
/// а базовые слова всегда сильнее.
#[derive(Debug, Clone, Default)]
pub struct AppCatalog {
    base: Vec<Entry>,
    extended: Vec<Entry>,
}

impl AppCatalog {
    /// Каталог со встроенными программами (блокнот, калькулятор, телеграм, хром, проводник).
    #[must_use]
    pub fn builtin() -> Self {
        let mut catalog = Self::default();
        for (name, display, aliases) in BUILTIN {
            if let Some(id) = AppId::new(name) {
                catalog.add(id.clone(), aliases);
                if let Some(entry) = catalog.base.last_mut() {
                    entry.display = Some((*display).into());
                }
            }
        }
        catalog
    }

    /// Добавляет базовую программу и её слова. Слова сворачиваются сразу.
    pub fn add(&mut self, canonical: AppId, aliases: &[&str]) {
        let aliases: Box<[Box<str>]> = aliases.iter().map(|a| fold(a).into_boxed_str()).collect();
        let exact = aliases.len();
        self.base.push(Entry {
            canonical,
            display: None,
            aliases,
            exact,
            strict: false,
        });
    }

    /// Подменяет расширение: программы из индекса установленных (`имя`, название для ответов,
    /// слова). Прежнее расширение выбрасывается, так что вызов можно повторять с обновлённым
    /// списком.
    ///
    /// Правила: встроенное сильнее (слово, уже занятое базовой программой, отбрасывается;
    /// имя, уже занятое, пропускает запись); слово, общее у нескольких программ, не годится
    /// для точного пути и остаётся только для слуха, где двусмысленность решает словарь
    /// (две похожие программы дают «не понял», а не угадывание).
    pub fn extend(&mut self, entries: impl IntoIterator<Item = AppListing>) {
        let mut seen_ids: HashSet<AppId> = self.base.iter().map(|e| e.canonical.clone()).collect();
        let mut staged: Vec<AppListing> = Vec::new();
        let mut uses: HashMap<Box<str>, usize> = HashMap::new();
        for (id, display, words, strict) in entries {
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let mut folded: Vec<Box<str>> = Vec::with_capacity(words.len());
            for w in &words {
                let f = fold(w);
                let taken_by_base = self
                    .base
                    .iter()
                    .any(|e| e.aliases.iter().any(|a| **a == *f));
                if f.is_empty() || taken_by_base || folded.iter().any(|x| **x == *f) {
                    continue;
                }
                folded.push(f.into_boxed_str());
            }
            if folded.is_empty() {
                continue;
            }
            for w in &folded {
                *uses.entry(w.clone()).or_insert(0) += 1;
            }
            staged.push((id, display, folded, strict));
        }
        self.extended = staged
            .into_iter()
            .map(|(canonical, display, words, strict)| {
                let (mut aliases, shared): (Vec<_>, Vec<_>) = words
                    .into_iter()
                    .partition(|w| uses.get(w).copied().unwrap_or(0) == 1);
                let exact = aliases.len();
                aliases.extend(shared);
                Entry {
                    canonical,
                    display: Some(display).filter(|d| !d.trim().is_empty()),
                    aliases: aliases.into_boxed_slice(),
                    exact,
                    strict,
                }
            })
            .collect();
    }

    /// Сколько программ в расширении.
    #[must_use]
    pub fn extension_len(&self) -> usize {
        self.extended.len()
    }

    /// Название программы для ответов хозяину. `None` — каталог её не знает или названия нет.
    #[must_use]
    pub fn display(&self, id: &AppId) -> Option<&str> {
        self.base
            .iter()
            .chain(&self.extended)
            .find(|e| e.canonical == *id)
            .and_then(|e| e.display.as_deref())
    }

    /// Канонические имена всех программ каталога (для сверки с таблицей запуска).
    pub fn ids(&self) -> impl Iterator<Item = &AppId> {
        self.base.iter().chain(&self.extended).map(|e| &e.canonical)
    }

    /// Группы слов программ: название для ответов (если есть) и свёрнутые слова. Для словаря
    /// горячих слов слуха.
    pub fn word_groups(&self) -> impl Iterator<Item = (Option<&str>, &[Box<str>])> {
        self.base
            .iter()
            .chain(&self.extended)
            .filter(|e| !e.strict)
            .map(|e| (e.display.as_deref(), &*e.aliases))
    }

    /// Программа и её свёрнутые слова по номеру записи (для нечёткого словаря).
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&AppId, &[Box<str>])> {
        self.base
            .iter()
            .chain(&self.extended)
            .map(|e| (&e.canonical, e.heard()))
    }

    /// Программа по номеру записи.
    pub(crate) fn app_at(&self, index: usize) -> Option<&AppId> {
        let entry = match index.checked_sub(self.base.len()) {
            None => self.base.get(index),
            Some(i) => self.extended.get(i),
        };
        entry.map(|e| &e.canonical)
    }

    /// Находит программу по слову хозяина: «Блокнот», `notepad.exe`, `C:\Windows\notepad.exe`.
    ///
    /// Не выделяет память, кроме возвращаемого [`AppId`]. Склонений не знает:
    /// только добавленные слова.
    #[must_use]
    pub fn resolve(&self, name: &str) -> Option<AppId> {
        let token = app_token(name);
        if token.is_empty() {
            return None;
        }
        self.base
            .iter()
            .chain(&self.extended)
            .find(|e| e.exact_aliases().iter().any(|a| eq_fold(token, a)))
            .map(|e| e.canonical.clone())
            .or_else(|| self.resolve(without_maker(token)?))
    }

    /// Названа ли программа в просьбе, в любом падеже: «сделай список в блокноте».
    #[must_use]
    pub fn names(&self, app: &AppId, text: &str) -> bool {
        let said: Vec<String> = text
            .split_whitespace()
            .map(|w| fold(app_token(w)))
            .collect();
        self.base
            .iter()
            .chain(&self.extended)
            .filter(|e| e.canonical == *app)
            .flat_map(Entry::exact_aliases)
            .any(|alias| {
                let name: Vec<&str> = alias.split(' ').collect();
                said.windows(name.len())
                    .any(|w| w.iter().zip(&name).all(|(w, n)| same_word(w, n)))
            })
    }
}

/// Изготовитель впереди имени ничего к нему не добавляет: «майкрософт ворд», «адоб премьер». Google
/// здесь нет: «гугл таблицы» это сайт, а не программа.
const MAKERS: &[&str] = &["майкрософт", "microsoft", "адоб", "адобе", "adobe"];

/// Имя без изготовителя. `None`: его и не называли.
pub(crate) fn without_maker(name: &str) -> Option<&str> {
    let (maker, rest) = name.split_once(' ')?;
    MAKERS.iter().any(|m| eq_fold(maker, m)).then_some(rest)
}

/// Одно ли это слово с точностью до русского окончания: «блокнот» и «блокноте», «заметки» и
/// «заметках». Короткие и латинские слова сверяются целиком.
fn same_word(said: &str, name: &str) -> bool {
    if said == name {
        return true;
    }
    if name.is_ascii() || name.chars().count() < 4 {
        return false;
    }
    let stem = name.trim_end_matches(['а', 'и', 'о', 'у', 'ы', 'ь', 'я']);
    said.strip_prefix(stem)
        .is_some_and(|end| end.chars().count() <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> AppId {
        AppId::new(name).unwrap_or_else(|| unreachable!("тестовое имя {name}"))
    }

    #[test]
    fn resolves_all_spellings() {
        let c = AppCatalog::builtin();
        for w in [
            "блокнот",
            "Блокнот",
            "notepad.exe",
            "C:\\Windows\\notepad.exe",
            "NOTEPAD",
            "блок нот",
        ] {
            assert_eq!(c.resolve(w), Some(id("notepad")), "{w}");
        }
        assert_eq!(c.resolve("Гугл Хром"), Some(id("chrome")));
        for (text, named) in [
            ("сделай список в Блокноте, пожалуйста", true),
            ("открой notepad.exe и напиши", true),
            ("запиши в тетрадь", false),
        ] {
            assert_eq!(c.names(&id("notepad"), text), named, "{text}");
        }
        assert_eq!(c.resolve("Проводник!"), Some(id("explorer")));
    }

    #[test]
    fn unknown_and_empty_are_none() {
        let c = AppCatalog::builtin();
        assert_eq!(c.resolve("непонятнуюштуку"), None);
        assert_eq!(c.resolve(""), None);
        assert_eq!(c.resolve(".exe"), None);
    }

    #[test]
    fn add_registers_folded_aliases() {
        let mut c = AppCatalog::default();
        c.add(id("tree"), &["Ёлка"]);
        assert_eq!(c.resolve("елка"), Some(id("tree")));
    }
}
