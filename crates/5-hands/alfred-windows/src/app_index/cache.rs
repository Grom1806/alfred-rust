//! Кэш индекса на диске: формат, запись, чтение, свежесть.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::{AppEntry, AppIndex, Launch};

/// Версия формата кэша: при несовпадении кэш считается отсутствующим.
pub(super) const CACHE_VERSION: u64 = 8;
/// Кэш старше этого срока пересобирается, даже если папки не менялись (ловит новые программы
/// из Магазина, которые отпечаток папок «Пуска» не видит).
pub(super) const MAX_CACHE_AGE: Duration = Duration::from_hours(24);

pub(super) fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("alfred").join("apps-index.json"))
}

/// Сохранённый индекс с отпечатками и временем записи.
#[derive(Debug)]
pub struct Cached {
    /// Сам индекс.
    pub index: AppIndex,
    /// Отпечаток папок «Пуска» на момент сборки.
    pub stamp: u64,
    /// Подпись набора программ Магазина на момент сборки.
    pub pkg_sig: String,
    /// Когда записан (секунды Unix).
    pub saved_at: u64,
    /// Время изменения каждого разобранного ярлыка (мс Unix): по нему пересборка разбирает
    /// только изменившиеся ярлыки.
    pub mtimes: HashMap<PathBuf, u64>,
}

impl Cached {
    /// Актуален ли кэш: папки и набор программ Магазина не менялись, он не старше суток.
    #[must_use]
    pub fn is_fresh(&self, stamp: u64, pkg_sig: &str, now: u64) -> bool {
        self.stamp == stamp
            && self.pkg_sig == pkg_sig
            && now.saturating_sub(self.saved_at) < MAX_CACHE_AGE.as_secs()
    }
}

/// Записать кэш в JSON-файл (папки создаются).
pub fn save_cache(path: &Path, c: &Cached) -> std::io::Result<()> {
    let entries: Vec<Value> = c
        .index
        .entries
        .iter()
        .map(|e| {
            let mut o = json!({ "n": &*e.name });
            match &e.launch {
                Launch::Shortcut(p) => {
                    o["s"] = json!(p.to_string_lossy());
                    if let Some(m) = c.mtimes.get(p) {
                        o["m"] = json!(m.to_string());
                    }
                }
                Launch::Program(p) => o["x"] = json!(p.to_string_lossy()),
                Launch::Aumid(a) => o["a"] = json!(&**a),
            }
            if let Some(x) = &e.exe_hint {
                o["e"] = json!(&**x);
            }
            if !e.also.is_empty() {
                o["k"] = json!(e.also.iter().map(|x| &**x).collect::<Vec<_>>());
            }
            if e.side {
                o["y"] = json!(true);
            }
            o
        })
        .collect();
    // Числа большой разрядности — строкой: другие читатели JSON округляют после 2^53.
    let doc = json!({
        "version": CACHE_VERSION,
        "stamp": c.stamp.to_string(),
        "pkg": &c.pkg_sig,
        "saved_at": c.saved_at,
        "entries": entries,
    });
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Запись через временный файл: оборванная запись не портит прежний кэш.
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, doc.to_string())?;
    fs::rename(&tmp, path)
}

/// Прочитать кэш; `None`, если файла нет, формат другой или он повреждён.
#[must_use]
pub fn load_cache(path: &Path) -> Option<Cached> {
    let doc: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if doc.get("version")?.as_u64()? != CACHE_VERSION {
        return None;
    }
    let stamp = doc.get("stamp")?.as_str()?.parse().ok()?;
    let pkg_sig = doc.get("pkg")?.as_str()?.to_owned();
    let saved_at = doc.get("saved_at")?.as_u64()?;
    let mut entries = Vec::new();
    let mut mtimes = HashMap::new();
    for o in doc.get("entries")?.as_array()? {
        let name = o.get("n")?.as_str()?;
        let launch = match (o.get("s"), o.get("a"), o.get("x")) {
            (Some(s), None, None) => {
                let p = PathBuf::from(s.as_str()?);
                if let Some(m) = o
                    .get("m")
                    .and_then(Value::as_str)
                    .and_then(|m| m.parse().ok())
                {
                    mtimes.insert(p.clone(), m);
                }
                Launch::Shortcut(p)
            }
            (None, Some(a), None) => Launch::Aumid(a.as_str()?.into()),
            (None, None, Some(x)) => Launch::Program(PathBuf::from(x.as_str()?)),
            _ => return None,
        };
        let exe_hint = o.get("e").and_then(Value::as_str).map(Box::from);
        let also = o
            .get("k")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(Box::from)
                    .collect()
            });
        entries.push(AppEntry {
            name: name.into(),
            launch,
            exe_hint,
            also,
            side: o.get("y").is_some(),
        });
    }
    Some(Cached {
        index: AppIndex::from_entries(entries),
        stamp,
        pkg_sig,
        saved_at,
        mtimes,
    })
}
