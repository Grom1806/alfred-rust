//! Обход меню «Пуск»: ярлыки, отпечаток папок, подпись пакетов Магазина, разбор целей в потоках.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::names::is_noise;
use super::{AppEntry, Launch, Target};

#[cfg(windows)]
use super::shell_link;

/// Глубина обхода папок «Пуска» (защита от циклов и экзотики).
pub(super) const MAX_DEPTH: usize = 8;
/// Потоков разбора ярлыков не больше (COM-объект на поток; дальше выигрыш мал).
pub(super) const MAX_WORKERS: usize = 4;
/// Меньше стольких ярлыков на поток — поток не окупается.
pub(super) const MIN_PER_WORKER: usize = 16;

// ---------------------------------------------------------------- обход ярлыков

/// Ярлык, найденный в меню «Пуск»: путь, имя без расширения, время изменения (мс Unix, 0 —
/// неизвестно).
pub(super) struct Link {
    pub(super) path: PathBuf,
    pub(super) name: Box<str>,
    pub(super) mtime: u64,
}

pub(super) fn mtime_ms(md: &fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0))
}

pub(super) fn is_lnk(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
}

/// Программа, которую ярлык запускает через обновлятор: `Update.exe --processStart Имя.exe`.
/// Окна принадлежат ей, а не обновлятору. Имя строчными.
#[cfg(any(windows, test))]
pub(super) fn started_exe(args: &str) -> Option<String> {
    let at = args.find("--processStart")?;
    let rest = args[at + "--processStart".len()..].trim_start_matches([' ', '=']);
    let name = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => rest.split_whitespace().next()?,
    };
    let name = name.rsplit(['\\', '/']).next()?.to_lowercase();
    (name.len() > 4 && Path::new(&name).extension().is_some_and(|x| x == "exe")).then_some(name)
}

/// Обходит папки `roots` и собирает ярлыки без их разбора (только метаданные файлов).
pub(super) fn collect_links(roots: &[PathBuf]) -> Vec<Link> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<Link>) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for item in rd.flatten() {
            let Ok(ft) = item.file_type() else { continue };
            let path = item.path();
            if ft.is_dir() {
                walk(&path, depth + 1, out);
            } else if ft.is_file() && is_lnk(&path) {
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if stem.trim().is_empty() || is_noise(stem) {
                    continue;
                }
                let mtime = item.metadata().map_or(0, |m| mtime_ms(&m));
                out.push(Link {
                    name: stem.into(),
                    path,
                    mtime,
                });
            }
        }
    }
    let mut out = Vec::new();
    for r in roots {
        walk(r, 0, &mut out);
    }
    out
}

/// Обходит папки `roots` и собирает ярлыки. `target_of` определяет цель ярлыка (на Windows —
/// через оболочку, в тестах — подставной).
pub fn scan_roots(roots: &[PathBuf], target_of: &mut dyn FnMut(&Path) -> Target) -> Vec<AppEntry> {
    collect_links(roots)
        .into_iter()
        .map(|l| {
            let target = target_of(&l.path);
            AppEntry {
                exe_hint: target.exe,
                also: target.also,
                name: l.name,
                launch: Launch::Shortcut(l.path),
                side: target.side,
            }
        })
        .collect()
}

/// Разобрать цели ярлыков в нескольких потоках; каждый поток делает себе свой `R` через `make`
/// (на Windows это отдельный COM-объект). Порядок результата совпадает с порядком `paths`.
pub(super) fn resolve_all<R: FnMut(&Path) -> Target>(
    paths: &[&Path],
    make: &(impl Fn() -> R + Sync),
) -> Vec<Target> {
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .clamp(1, MAX_WORKERS)
        .min(paths.len().div_ceil(MIN_PER_WORKER));
    let inline = || {
        let mut r = make();
        paths.iter().map(|p| r(p)).collect()
    };
    if workers <= 1 {
        return inline();
    }
    let next = AtomicUsize::new(0);
    let mut out = vec![Target::default(); paths.len()];
    let started = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("app-index-lnk".into())
                    .spawn_scoped(s, || {
                        let mut r = make();
                        let mut got = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(p) = paths.get(i) else { break };
                            got.push((i, r(p)));
                        }
                        got
                    })
                    .ok()
            })
            .collect();
        let any = !handles.is_empty();
        for h in handles {
            for (i, target) in h.join().unwrap_or_default() {
                out[i] = target;
            }
        }
        any
    });
    if started { out } else { inline() }
}

/// Папки меню «Пуск» (общая и пользовательская), которые существуют в окружении.
pub(super) fn default_roots() -> Vec<PathBuf> {
    let tail = Path::new("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    ["ProgramData", "APPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join(&tail))
        .collect()
}

/// Дешёвая подпись набора программ Магазина: число и время изменения папки пакетов
/// пользователя (`%LOCALAPPDATA%\Packages`). Без чтения самих пакетов и без оболочки.
pub(super) fn packages_signature() -> String {
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|b| PathBuf::from(b).join("Packages"))
    else {
        return String::new();
    };
    let Ok(md) = fs::metadata(&dir) else {
        return String::new();
    };
    let count = fs::read_dir(&dir).map_or(0, Iterator::count);
    format!("{count}:{}", mtime_ms(&md))
}

/// Разборщик целей ярлыков для потока: на Windows свой COM-объект на поток.
#[cfg(windows)]
pub(super) fn make_resolver() -> impl FnMut(&Path) -> Target {
    let reader = shell_link::LinkReader::new();
    move |p: &Path| {
        let read = || Some(reader.as_ref()?.target(p.to_str()?));
        read().unwrap_or_default()
    }
}

#[cfg(not(windows))]
pub(super) fn make_resolver() -> impl FnMut(&Path) -> Target {
    |_| Target::default()
}

/// Программы Магазина: (имя, AUMID).
#[cfg(windows)]
pub(super) fn list_stores() -> Vec<(String, String)> {
    shell_link::apps_folder()
}

#[cfg(not(windows))]
pub(super) fn list_stores() -> Vec<(String, String)> {
    Vec::new()
}

/// Отпечаток папок: времена изменения всех папок дерева и число `.lnk` в них. Время изменения
/// папки меняется при добавлении/удалении/переименовании ярлыка прямо в ней, поэтому обходим
/// дерево (чтение каталогов без метаданных файлов — миллисекунды).
#[must_use]
pub fn folder_stamp(roots: &[PathBuf]) -> u64 {
    fn go(dir: &Path, depth: usize, acc: &mut u64) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(md) = fs::metadata(dir) else { return };
        *acc = acc.wrapping_add(mtime_ms(&md)).wrapping_add(0x9E37_79B9);
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut links = 0u64;
        for item in rd.flatten() {
            match item.file_type() {
                Ok(t) if t.is_dir() => go(&item.path(), depth + 1, acc),
                Ok(t) if t.is_file() && is_lnk(&item.path()) => links += 1,
                _ => {}
            }
        }
        *acc = acc.wrapping_add(links.wrapping_mul(0x0100_0000_01B3));
    }
    let mut acc = 0;
    for r in roots {
        go(r, 0, &mut acc);
    }
    acc
}

pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
