//! Тесты индекса программ.

use super::cache::*;
use super::names::*;
use super::refresh::*;
use super::scan::*;
#[cfg(windows)]
use super::tools::list_tools;
use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

fn shortcut(name: &str) -> AppEntry {
    AppEntry {
        name: name.into(),
        launch: Launch::Shortcut(PathBuf::from(format!("C:\\x\\{name}.lnk"))),
        exe_hint: None,
        also: Vec::new(),
        side: false,
    }
}

fn store(name: &str) -> AppEntry {
    AppEntry {
        name: name.into(),
        launch: Launch::Aumid(format!("{name}!App").into()),
        exe_hint: None,
        also: Vec::new(),
        side: false,
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-appidx-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap_or_default();
    d
}

#[test]
fn noise_filter() {
    for n in [
        "Uninstall Steam",
        "Удалить Discord",
        "Help",
        "README",
        "Website",
        "Справка Word",
        "Release Notes",
        "Read Me",
    ] {
        assert!(is_noise(n), "{n}");
    }
    for n in ["Steam", "Discord", "Helpdesk Pro", "Word", "OBS Studio"] {
        assert!(!is_noise(n), "{n}");
    }
}

#[test]
fn vendor_stripping() {
    assert_eq!(strip_vendor("Microsoft Word"), "Word");
    assert_eq!(strip_vendor("Google Chrome"), "Chrome");
    assert_eq!(strip_vendor("Adobe Photoshop 2026"), "Photoshop 2026");
    assert_eq!(strip_all("Adobe Photoshop 2026"), "Photoshop");
    assert_eq!(strip_all("OBS Studio"), "OBS");
    assert_eq!(strip_vendor("Steam"), "Steam");
}

#[test]
fn spoken_aliases_for_rustyfiles() {
    for name in ["RustyFiles", "Rusty Files"] {
        let a = aliases(name);
        assert!(a.iter().any(|w| w == "растифайлс"), "{name}");
        assert!(a.iter().any(|w| w == "расти файлс"), "{name}");
    }
    assert_eq!(aliases("Zoom"), vec!["Zoom".to_owned()]);
    // Прозвище по названию без лишних слов, а «Notepad++» это не «Notepad».
    let known = |name: &str, said: &str| aliases(name).iter().any(|w| w == said);
    assert!(known("Discord", "дс") && !known("Discord Bot Maker", "дс"));
    assert!(known("OBS Studio (64bit)", "OBS"));
    assert!(known("Notepad++", "нотпад плюс плюс") && !known("Notepad", "нотпад плюс плюс"));
}

#[test]
fn dedupe_prefers_shortcut_and_sorts() {
    let idx = AppIndex::from_entries(vec![
        store("steam"),
        shortcut("Zoom"),
        shortcut("Steam"),
        shortcut("alpha"),
    ]);
    let names: Vec<&str> = idx.entries().iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["alpha", "Steam", "Zoom"]);
    assert!(matches!(idx.entries()[1].launch, Launch::Shortcut(_)));
}

#[test]
fn scan_roots_walks_filters_and_hints() {
    let root = temp_dir("scan");
    let sub = root.join("Adobe");
    fs::create_dir_all(&sub).unwrap_or_default();
    for f in [
        "Steam.lnk",
        "Uninstall Steam.lnk",
        "Steam Website.url",
        "notes.txt",
    ] {
        fs::write(root.join(f), b"").unwrap_or_default();
    }
    fs::write(sub.join("Adobe Photoshop 2026.LNK"), b"").unwrap_or_default();
    let mut got = scan_roots(std::slice::from_ref(&root), &mut |p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .map_or_default(|s| named(&format!("{}.exe", s.to_lowercase())))
    });
    got.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = got.iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["Adobe Photoshop 2026", "Steam"]);
    assert_eq!(got[1].exe_hint.as_deref(), Some("steam.exe"));
    let _ = fs::remove_dir_all(&root);
}

fn tool(name: &str) -> AppEntry {
    AppEntry {
        name: name.into(),
        launch: Launch::Program(PathBuf::from(format!("C:\\Windows\\{name}.exe"))),
        exe_hint: Some(format!("{name}.exe").into()),
        also: vec!["Лупа".into()],
        side: false,
    }
}

fn named(exe: &str) -> Target {
    Target {
        side: false,
        exe: Some(exe.into()),
        also: vec!["Настоящее имя".into()],
    }
}

fn fake_exe(p: &Path) -> Target {
    p.file_stem()
        .and_then(|s| s.to_str())
        .map_or_default(|s| named(&format!("{}.exe", s.to_lowercase())))
}

#[test]
fn cache_round_trip_and_invalidation() {
    let dir = temp_dir("cache");
    let start = dir.join("start");
    fs::create_dir_all(&start).unwrap_or_default();
    fs::write(start.join("Steam.lnk"), b"").unwrap_or_default();
    let roots = vec![start.clone()];
    let stamp = folder_stamp(&roots);
    let c = refresh(
        &roots,
        None,
        (stamp, "p1", 1_000),
        || fake_exe,
        || vec![("Calculator".into(), "calc!App".into())],
        |_| vec![tool("lens"), tool("steam")],
    );
    let file = dir.join("sub").join("apps-index.json");
    assert!(save_cache(&file, &c).is_ok());

    let Some(back) = load_cache(&file) else {
        panic!("cache must load");
    };
    assert_eq!(back.index.entries(), c.index.entries());
    assert_eq!(back.mtimes, c.mtimes);
    // Программа без ярлыка остаётся; та, у которой ярлык есть, второй раз не попадает.
    let names: Vec<&str> = c.index.entries().iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["Calculator", "lens", "Steam"]);
    assert!(back.is_fresh(stamp, "p1", 1_000 + 60));
    assert!(!back.is_fresh(stamp, "p1", 1_000 + 25 * 3600));
    // Другие пакеты Магазина.
    assert!(!back.is_fresh(stamp, "p2", 1_000));
    // Новый ярлык в папке меняет отпечаток (число .lnk).
    fs::write(start.join("Zoom.lnk"), b"").unwrap_or_default();
    assert_ne!(folder_stamp(&roots), stamp);

    // Повреждённый и чужой формат.
    fs::write(&file, b"{oops").unwrap_or_default();
    assert!(load_cache(&file).is_none());
    fs::write(&file, br#"{"version":99}"#).unwrap_or_default();
    assert!(load_cache(&file).is_none());
    let _ = fs::remove_dir_all(&dir);
}

/// Главный сценарий: свежий кэш — сразу один индекс, без разбора; устаревший — отдаётся
/// сразу, затем пересборка разбирает только новый ярлык и присылает обновление.
#[test]
fn warm_cache_is_instant_and_stale_cache_refreshes_incrementally() {
    use std::sync::atomic::AtomicUsize;
    let dir = temp_dir("bg");
    let start = dir.join("start");
    fs::create_dir_all(&start).unwrap_or_default();
    fs::write(start.join("Steam.lnk"), b"").unwrap_or_default();
    let roots = vec![start.clone()];
    let cache = dir.join("apps-index.json");
    let calls = AtomicUsize::new(0);
    let make = || {
        |p: &Path| {
            calls.fetch_add(1, Ordering::Relaxed);
            fake_exe(p)
        }
    };
    let stores = || vec![("Calculator".to_owned(), "calc!App".to_owned())];

    // Холодный запуск: кэша нет, приходит собранный индекс.
    let (tx, rx) = mpsc::channel();
    background_with(&tx, Some(&cache), &roots, make, stores, |_| Vec::new());
    let Ok(cold) = rx.try_recv() else {
        panic!("cold scan");
    };
    assert_eq!(cold.len(), 2);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // Тёплый: кэш свеж — ровно один такой же индекс, ни одного разбора ярлыка.
    background_with(&tx, Some(&cache), &roots, make, stores, |_| Vec::new());
    let Ok(warm) = rx.try_recv() else {
        panic!("warm");
    };
    assert_eq!(warm.entries(), cold.entries());
    assert!(rx.try_recv().is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // Устаревший: добавили ярлык — сначала кэш, потом обновление; разобран только новый.
    fs::write(start.join("Zoom.lnk"), b"").unwrap_or_default();
    background_with(&tx, Some(&cache), &roots, make, stores, |_| Vec::new());
    let (Ok(old), Ok(new)) = (rx.try_recv(), rx.try_recv()) else {
        panic!("cache then refresh");
    };
    assert_eq!(old.entries(), cold.entries());
    let names: Vec<&str> = new.entries().iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["Calculator", "Steam", "Zoom"]);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert!(rx.try_recv().is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lookup_by_ear() {
    let mut idx = AppIndex::from_entries(vec![
        shortcut("Adobe Photoshop 2026"),
        shortcut("Word"),
        shortcut("Discord"),
        shortcut("Steam"),
        shortcut("OBS Studio"),
        shortcut("Google Chrome"),
        store("Калькулятор"),
    ]);
    for (said, want) in [
        (&["фотошоп"][..], "Adobe Photoshop 2026"),
        (&["ворд"], "Word"),
        (&["дискорд"], "Discord"),
        (&["стим"], "Steam"),
        (&["обс"], "OBS Studio"),
        (&["гугл", "хром"], "Google Chrome"),
    ] {
        assert_eq!(idx.lookup(said).map(|e| &*e.name), Some(want), "{said:?}");
    }
    assert!(idx.lookup(&["квантовая", "физика"]).is_none());
}

#[test]
fn empty_index_finds_nothing() {
    assert!(AppIndex::empty().lookup(&["стим"]).is_none());
}

#[cfg(not(windows))]
#[test]
fn launch_unavailable_off_windows() {
    assert!(matches!(
        launch(&shortcut("Steam")),
        Err(DesktopError::Unavailable)
    ));
}

/// Замер на Windows: цель < 300 мс на ~300 ярлыков.
#[cfg(windows)]
#[test]
#[ignore = "замер на реальном меню «Пуск»"]
fn scan_time_on_real_start_menu() {
    let roots = default_roots();
    let t = std::time::Instant::now();
    let cold = platform_scan(&roots);
    eprintln!("apps: {}, cold scan: {:?}", cold.index.len(), t.elapsed());
    assert!(!cold.index.is_empty());
    // Тёплая пересборка: все ярлыки известны, оболочка читает только Магазин-пакеты.
    let t = std::time::Instant::now();
    let warm = refresh(
        &roots,
        Some(&cold),
        (cold.stamp, &cold.pkg_sig, cold.saved_at),
        make_resolver,
        list_stores,
        list_tools,
    );
    eprintln!(
        "apps: {}, warm refresh: {:?}",
        warm.index.len(),
        t.elapsed()
    );
    let path = std::env::temp_dir().join("alfred-appidx-bench.json");
    let _ = save_cache(&path, &cold);
    let t = std::time::Instant::now();
    let loaded = load_cache(&path);
    eprintln!("cache load: {:?}", t.elapsed());
    let _ = fs::remove_file(&path);
    assert!(loaded.is_some());
}

/// Ярлык ведёт на обновлятор, а окна будут у программы, которую он запускает.
#[test]
fn an_updater_shortcut_names_the_program_it_starts() {
    use super::scan::started_exe;
    let exe = |args| started_exe(args);
    assert_eq!(exe("--processStart Chat.exe").as_deref(), Some("chat.exe"));
    assert_eq!(
        exe("--processStart \"My Chat.exe\" --process-start-args \"-x\"").as_deref(),
        Some("my chat.exe")
    );
    assert_eq!(exe("--processStart ..\\"), None);
    assert_eq!(exe("--update"), None);
}
