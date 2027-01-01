//! Пересборка индекса: инкрементальная сборка, фоновый поток.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use super::also::exe_of;
use super::cache::{Cached, MAX_CACHE_AGE, load_cache, save_cache};
use super::names::is_noise;
use super::scan::{
    Link, collect_links, folder_stamp, list_stores, make_resolver, now_secs, packages_signature,
    resolve_all,
};
use super::tools::list_tools;
use super::{AppEntry, AppIndex, Launch, Target};

/// Сборка с учётом прежнего кэша: ярлыки с прежним временем изменения берутся из него, остальные
/// разбираются в нескольких потоках; программы Магазина берутся из кэша, пока подпись пакетов
/// та же и кэш не старше суток, иначе перечисляются заново (параллельно с ярлыками). Программы без
/// ярлыка перечисляются при каждой пересборке.
pub(super) fn refresh<R: FnMut(&Path) -> Target>(
    roots: &[PathBuf],
    prior: Option<&Cached>,
    (stamp, pkg_sig, now): (u64, &str, u64),
    make: impl Fn() -> R + Sync,
    stores: impl FnOnce() -> Vec<(String, String)> + Send,
    tools: impl FnOnce(&[&Path]) -> Vec<AppEntry> + Send,
) -> Cached {
    let links = collect_links(roots);
    let reuse_stores = prior.is_some_and(|c| {
        c.pkg_sig == pkg_sig && now.saturating_sub(c.saved_at) < MAX_CACHE_AGE.as_secs()
    });
    // Известные ярлыки: путь → (время изменения, запись).
    let known: HashMap<&Path, (u64, &AppEntry)> = prior.map_or_else(HashMap::new, |c| {
        c.index
            .entries
            .iter()
            .filter_map(|e| match &e.launch {
                Launch::Shortcut(p) => c.mtimes.get(p).map(|m| (p.as_path(), (*m, e))),
                Launch::Aumid(_) | Launch::Program(_) => None,
            })
            .collect()
    });
    let is_known =
        |l: &Link| l.mtime != 0 && known.get(l.path.as_path()).is_some_and(|k| k.0 == l.mtime);
    let todo: Vec<&Path> = links
        .iter()
        .filter(|l| !is_known(l))
        .map(|l| l.path.as_path())
        .collect();

    let paths: Vec<&Path> = links.iter().map(|l| l.path.as_path()).collect();
    let (mut resolved, store_list, tools) = std::thread::scope(|s| {
        let store_job = (!reuse_stores).then(|| s.spawn(stores));
        let tool_job = s.spawn(|| tools(&paths));
        let resolved = resolve_all(&todo, &make).into_iter();
        let list = store_job.map(|j| j.join().unwrap_or_default());
        (resolved, list, tool_job.join().unwrap_or_default())
    });

    let mut entries = Vec::with_capacity(links.len());
    let mut mtimes = HashMap::with_capacity(links.len());
    for l in links {
        let target = match known.get(l.path.as_path()) {
            Some((m, e)) if l.mtime != 0 && *m == l.mtime => Target {
                exe: e.exe_hint.clone(),
                also: e.also.clone(),
                side: e.side,
            },
            _ => resolved.next().unwrap_or_default(),
        };
        mtimes.insert(l.path.clone(), l.mtime);
        entries.push(AppEntry {
            name: l.name,
            launch: Launch::Shortcut(l.path),
            exe_hint: target.exe,
            also: target.also,
            side: target.side,
        });
    }
    match store_list {
        Some(list) => entries.extend(
            list.into_iter()
                .filter(|(name, _)| !name.trim().is_empty() && !is_noise(name))
                .map(|(name, aumid)| AppEntry {
                    name: name.into(),
                    launch: Launch::Aumid(aumid.into()),
                    exe_hint: None,
                    also: Vec::new(),
                    side: false,
                }),
        ),
        None => entries.extend(
            prior
                .into_iter()
                .flat_map(|c| c.index.entries.iter())
                .filter(|e| matches!(e.launch, Launch::Aumid(_)))
                .cloned(),
        ),
    }
    // Есть ярлык или запись Магазина на тот же exe: программа уже известна под своим именем.
    let known: HashSet<String> = entries
        .iter()
        .filter_map(|e| exe_of(e).map(str::to_lowercase))
        .collect();
    entries.extend(
        tools
            .into_iter()
            .filter(|t| exe_of(t).is_none_or(|exe| !known.contains(exe))),
    );
    Cached {
        index: AppIndex::from_entries(entries),
        stamp,
        pkg_sig: pkg_sig.to_owned(),
        saved_at: now,
        mtimes,
    }
}

/// Полная сборка из настоящей оболочки: ярлыки разбираются параллельно, без кэша.
pub(super) fn platform_scan(roots: &[PathBuf]) -> Cached {
    refresh(
        roots,
        None,
        (folder_stamp(roots), &packages_signature(), now_secs()),
        make_resolver,
        list_stores,
        list_tools,
    )
}

/// Тело фонового потока: кэш сразу, затем проверка отпечатков и (при надобности) инкрементальная
/// пересборка. Свежий индекс присылается, только если он отличается от кэшированного.
pub(super) fn background(tx: &mpsc::Sender<AppIndex>, cache: Option<&Path>, roots: &[PathBuf]) {
    background_with(tx, cache, roots, make_resolver, list_stores, list_tools);
}

pub(super) fn background_with<R: FnMut(&Path) -> Target>(
    tx: &mpsc::Sender<AppIndex>,
    cache: Option<&Path>,
    roots: &[PathBuf],
    make: impl Fn() -> R + Sync,
    stores: impl FnOnce() -> Vec<(String, String)> + Send,
    tools: impl FnOnce(&[&Path]) -> Vec<AppEntry> + Send,
) {
    let prior = cache.and_then(load_cache);
    if let Some(c) = &prior {
        // Сразу, до любых проверок: запуск не ждёт обход папок.
        if tx
            .send(AppIndex::from_entries(c.index.entries.clone()))
            .is_err()
        {
            return;
        }
    }
    let (stamp, sig, now) = (folder_stamp(roots), packages_signature(), now_secs());
    if prior.as_ref().is_some_and(|c| c.is_fresh(stamp, &sig, now)) {
        return;
    }
    let fresh = refresh(
        roots,
        prior.as_ref(),
        (stamp, &sig, now),
        make,
        stores,
        tools,
    );
    if let Some(p) = cache {
        // Нет записи кэша — не беда: в следующий раз просто пересоберём.
        let _ = save_cache(p, &fresh);
    }
    if prior.is_some_and(|c| c.index.entries == fresh.index.entries) {
        return;
    }
    let _ = tx.send(fresh.index);
}
