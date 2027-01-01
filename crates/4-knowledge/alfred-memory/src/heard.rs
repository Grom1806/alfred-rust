//! Выученные исправления слуха на диске: `heard.jsonl`.
//!
//! Строка: фонетический ключ того, как Альфред это услышал, и каноническое слово, которое
//! хозяин имел в виду. Сырых фраз хозяина здесь нет, только ключи (набор звуков без смысла
//! для постороннего) и названия из словаря программ и имён. Запись с fsync, как факты;
//! файл ограничен: при переполнении выбрасываются самые старые и редкие.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::MemoryError;
use crate::jsonl::{self, Appender};

/// Наибольшее число исправлений.
pub const MAX_HEARD: usize = 400;
/// Ключ длиннее этого не пишется: это уже целая фраза, а не слово.
pub const MAX_KEY_CHARS: usize = 48;

/// Одно исправление.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeardFix {
    /// Фонетический ключ услышанного.
    pub k: Box<str>,
    /// Каноническое слово, которое имел в виду хозяин.
    pub t: Box<str>,
    /// Сколько раз подтверждалось.
    #[serde(default = "one")]
    pub n: u32,
}

const fn one() -> u32 {
    1
}

/// Исправления слуха на диске.
pub struct HeardStore {
    fixes: Vec<HeardFix>,
    log: Appender,
    path: std::path::PathBuf,
}

impl std::fmt::Debug for HeardStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeardStore")
            .field("fixes", &self.fixes.len())
            .finish_non_exhaustive()
    }
}

impl HeardStore {
    /// Открыть (создать при отсутствии) файл в папке данных.
    ///
    /// # Errors
    /// Ввод-вывод: папка не создалась или файл не прочитался.
    pub fn open(dir: &Path) -> Result<Self, MemoryError> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("heard.jsonl");
        let loaded = jsonl::load::<HeardFix>(&path)?;
        let mut fixes: Vec<HeardFix> = Vec::new();
        // Последняя запись по ключу главнее; порядок первого появления сохраняется.
        for r in loaded.records {
            match fixes.iter_mut().find(|f| f.k == r.k) {
                Some(f) => *f = r,
                None => fixes.push(r),
            }
        }
        let overflow = fixes.len() > MAX_HEARD;
        trim(&mut fixes);
        let mut store = Self {
            fixes,
            log: Appender::new(path.clone(), loaded.clean_end),
            path,
        };
        if overflow || loaded.lines > store.fixes.len() * 2 + 16 {
            store.compact()?;
        }
        Ok(store)
    }

    /// Все исправления: (ключ, слово).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fixes.iter().map(|f| (&*f.k, &*f.t))
    }

    /// Сколько исправлений.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fixes.len()
    }

    /// Пусто ли.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fixes.is_empty()
    }

    /// Запомнить исправление; повтор увеличивает счётчик. Слишком длинный ключ и пустое
    /// слово отбрасываются без ошибки (`Ok(false)`).
    ///
    /// # Errors
    /// Ввод-вывод: запись не удалась (исправление остаётся в памяти).
    pub fn record(&mut self, key: &str, intended: &str) -> Result<bool, MemoryError> {
        if key.is_empty() || key.chars().count() > MAX_KEY_CHARS || intended.trim().is_empty() {
            return Ok(false);
        }
        let rec = if let Some(f) = self.fixes.iter_mut().find(|f| *f.k == *key) {
            if *f.t == *intended {
                f.n = f.n.saturating_add(1);
            } else {
                f.t = intended.into();
                f.n = 1;
            }
            f.clone()
        } else {
            let f = HeardFix {
                k: key.into(),
                t: intended.into(),
                n: 1,
            };
            self.fixes.push(f.clone());
            f
        };
        let over = self.fixes.len() > MAX_HEARD;
        if over {
            trim(&mut self.fixes);
            self.compact()?;
        } else {
            self.log.append(&rec, true)?;
        }
        Ok(true)
    }

    /// Забыть исправление по ключу.
    ///
    /// # Errors
    /// Ввод-вывод: перезапись не удалась.
    pub fn forget(&mut self, key: &str) -> Result<bool, MemoryError> {
        let before = self.fixes.len();
        self.fixes.retain(|f| *f.k != *key);
        if self.fixes.len() == before {
            return Ok(false);
        }
        self.compact()?;
        Ok(true)
    }

    /// Атомарная перезапись без повторов.
    fn compact(&mut self) -> Result<(), MemoryError> {
        jsonl::rewrite(&self.path, self.fixes.iter())?;
        self.log.reset();
        Ok(())
    }
}

/// Оставить не больше `MAX_HEARD`: сначала уходят самые редкие, среди равных самые старые.
fn trim(fixes: &mut Vec<HeardFix>) {
    while fixes.len() > MAX_HEARD {
        let Some(i) = fixes
            .iter()
            .enumerate()
            .min_by_key(|(i, f)| (f.n, *i))
            .map(|(i, _)| i)
        else {
            return;
        };
        fixes.remove(i);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::assert_is_empty)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-heard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn records_and_reloads() {
        let dir = tmp("reload");
        {
            let mut s = HeardStore::open(&dir).unwrap();
            assert!(s.record("пликнат", "блокнот").unwrap());
            assert!(s.record("пликнат", "блокнот").unwrap());
            assert!(s.record("кром", "хром").unwrap());
            assert_eq!(s.len(), 2);
        }
        let s = HeardStore::open(&dir).unwrap();
        let all: Vec<_> = s.iter().collect();
        assert_eq!(all, [("пликнат", "блокнот"), ("кром", "хром")]);
        assert_eq!(s.fixes[0].n, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stores_only_keys_not_phrases() {
        let dir = tmp("raw");
        let mut s = HeardStore::open(&dir).unwrap();
        // Целая фраза (слишком длинный ключ) не пишется.
        let long = "а".repeat(MAX_KEY_CHARS + 1);
        assert!(!s.record(&long, "блокнот").unwrap());
        assert!(!s.record("", "блокнот").unwrap());
        assert!(!s.record("ключ", "  ").unwrap());
        assert!(s.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn newer_target_replaces_older() {
        let dir = tmp("replace");
        {
            let mut s = HeardStore::open(&dir).unwrap();
            s.record("кркм", "хром").unwrap();
            s.record("кркм", "хроме").unwrap();
        }
        let s = HeardStore::open(&dir).unwrap();
        assert_eq!(s.iter().collect::<Vec<_>>(), [("кркм", "хроме")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cap_drops_rare_and_old() {
        let dir = tmp("cap");
        let mut s = HeardStore::open(&dir).unwrap();
        for i in 0..MAX_HEARD + 20 {
            s.record(&format!("к{i}"), "блокнот").unwrap();
        }
        assert_eq!(s.len(), MAX_HEARD);
        drop(s);
        let s = HeardStore::open(&dir).unwrap();
        assert_eq!(s.len(), MAX_HEARD);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forget_and_torn_line() {
        let dir = tmp("torn");
        {
            let mut s = HeardStore::open(&dir).unwrap();
            s.record("а1", "блокнот").unwrap();
            s.record("а2", "хром").unwrap();
            assert!(s.forget("а1").unwrap());
            assert!(!s.forget("а1").unwrap());
        }
        // Оборванная последняя строка (сбой питания) не мешает.
        let p = dir.join("heard.jsonl");
        let mut raw = std::fs::read(&p).unwrap();
        raw.extend_from_slice(b"{\"k\":\"\xD0\xB6");
        std::fs::write(&p, raw).unwrap();
        let mut s = HeardStore::open(&dir).unwrap();
        assert_eq!(s.iter().collect::<Vec<_>>(), [("а2", "хром")]);
        s.record("а3", "ютуб").unwrap();
        drop(s);
        assert_eq!(HeardStore::open(&dir).unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
