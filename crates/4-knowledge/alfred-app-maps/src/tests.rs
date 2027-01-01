#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::needless_pass_by_value,
    clippy::assert_is_empty
)]

use std::time::Duration;

use alfred_desktop::{DesktopError, FakeSnapshot, RawNode, UiRole, Via};
use alfred_domain::{AppId, WindowRef};

use crate::*;

const WIN: WindowRef = WindowRef { handle: 7, pid: 1 };

fn raw(name: &str, role: UiRole, parent: Option<u32>) -> RawNode {
    RawNode {
        name: name.into(),
        role,
        accelerator: None,
        access_key: None,
        automation_id: None,
        parent,
        value: None,
        help: None,
        via: Via::Direct,
    }
}

fn with_key(mut n: RawNode, key: &str) -> RawNode {
    n.accelerator = Some(key.into());
    n
}

fn app() -> AppId {
    AppId::new("notepad").unwrap()
}

fn tree() -> Vec<RawNode> {
    vec![
        raw("Файл", UiRole::MenuItem, None), // 0
        with_key(
            raw("Сохранить как…", UiRole::MenuItem, Some(0)),
            "Ctrl+Shift+S",
        ), // 1
        raw("Открыть", UiRole::MenuItem, Some(0)), // 2
        raw("Правка", UiRole::MenuItem, None), // 3
        raw("Текст", UiRole::Edit, None),    // 4
    ]
}

fn learn_tree(t: Vec<RawNode>) -> AppMap {
    let fake = FakeSnapshot::new(t);
    learn(&app(), "11.0", WIN, &fake, Duration::from_secs(1), 1000).unwrap()
}

/// Изучение держит общий на процесс замок: тесты, которые его берут, идут по одному.
static EXPLORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-maps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn builds_paths_and_parents_from_fake_tree() {
    let m = learn_tree(tree());
    assert_eq!(m.nodes.len(), 5);
    assert_eq!(&*m.nodes[0].path, &[0]);
    assert_eq!(&*m.nodes[1].path, &[0, 0]);
    assert_eq!(&*m.nodes[2].path, &[0, 1]);
    assert_eq!(&*m.nodes[3].path, &[1]);
    assert_eq!(m.nodes[1].parent, Some(0));
    assert_eq!(m.built_at, 1000);
    assert_eq!(&*m.nodes[1].name, "Сохранить как…");
}

#[test]
fn skipped_nodes_still_count_as_siblings_in_paths() {
    let t = vec![
        raw("Файл", UiRole::MenuItem, None),
        raw("secret.txt", UiRole::ListItem, Some(0)), // отброшен, но занимает индекс 0
        raw("Открыть", UiRole::MenuItem, Some(0)),
    ];
    let m = learn_tree(t);
    assert_eq!(m.nodes.len(), 2);
    assert_eq!(&*m.nodes[1].path, &[0, 1]);
}

#[test]
fn field_values_never_stored() {
    let mut t = tree();
    t[4].value = Some("пароль-хозяина-12345".into());
    t.push(raw("Документ", UiRole::Other, None));
    t[5].value = Some("содержимое-письма".into());
    let m = learn_tree(t);
    let json = serde_json::to_string(&m).unwrap();
    assert!(!json.contains("пароль"), "{json}");
    assert!(!json.contains("письма"), "{json}");
    assert!(json.contains("Текст"));
}

#[test]
fn lists_and_links_are_content_not_ui() {
    let t = vec![
        raw("Иванов Иван", UiRole::ListItem, None),
        raw("http://x", UiRole::Hyperlink, None),
        raw("Отправить", UiRole::Button, None),
    ];
    let m = learn_tree(t);
    assert_eq!(m.nodes.len(), 1);
}

#[test]
fn depth_and_node_caps() {
    let mut t = vec![raw("Корень", UiRole::Button, None)];
    for i in 1..40_u32 {
        t.push(raw(&format!("Уровень {i}"), UiRole::Button, Some(i - 1)));
    }
    assert_eq!(learn_tree(t).nodes.len(), MAX_DEPTH);
    let many: Vec<RawNode> = (0..5000)
        .map(|i| raw(&format!("Кнопка {i}"), UiRole::Button, None))
        .collect();
    assert!(learn_tree(many).nodes.len() <= MAX_NODES);
}

#[test]
fn snapshot_error_is_reported() {
    let fake = FakeSnapshot::failing(DesktopError::WindowGone);
    let r = learn(&app(), "1", WIN, &fake, Duration::from_secs(1), 0);
    assert!(matches!(
        r,
        Err(MapError::Snapshot(DesktopError::WindowGone))
    ));
}

#[test]
fn merge_adds_menu_items_without_duplicates() {
    let mut m = learn_tree(tree());
    let before = m.nodes.len();
    // Раскрыли «Правка»: она сама видна снова, а под ней два новых пункта.
    let seen = vec![
        raw("Правка", UiRole::MenuItem, None),
        raw("Копировать", UiRole::MenuItem, Some(0)),
        with_key(raw("Вставить", UiRole::MenuItem, Some(0)), "Ctrl+V"),
    ];
    observe_merge(&mut m, &seen);
    assert_eq!(m.nodes.len(), before + 2);
    let copy = m.nodes.iter().find(|n| &*n.name == "Копировать").unwrap();
    assert_eq!(copy.parent, Some(3), "родитель — прежняя «Правка»");
    // Повторное наблюдение ничего не добавляет.
    observe_merge(&mut m, &seen);
    assert_eq!(m.nodes.len(), before + 2);
    // А недостающая клавиша дописывается.
    let again = vec![
        raw("Правка", UiRole::MenuItem, None),
        with_key(raw("Копировать", UiRole::MenuItem, Some(0)), "Ctrl+C"),
    ];
    observe_merge(&mut m, &again);
    let copy = m.nodes.iter().find(|n| &*n.name == "Копировать").unwrap();
    assert_eq!(copy.shortcut.as_deref(), Some("Ctrl+C"));
    assert_eq!(m.nodes.len(), before + 2);
}

#[test]
fn fuzzy_find_save_as_returns_shortcut() {
    let m = learn_tree(tree());
    let mut f = MapFinder::new();
    let hits = f.find(&m, "сохранить как");
    assert_eq!(&*hits[0].name, "Сохранить как…");
    assert_eq!(hits[0].shortcut.as_deref(), Some("Ctrl+Shift+S"));
    assert_eq!(&*hits[0].path, &[0, 0]);
    // С опечаткой и по-английски.
    assert_eq!(&*f.find(&m, "сохранит как")[0].name, "Сохранить как…");
    assert!(f.find(&m, "").is_empty());
    assert!(f.find(&m, "квантовая физика").is_empty());
    let en = learn_tree(vec![raw("&Save As...", UiRole::MenuItem, None)]);
    assert_eq!(f.find(&en, "save as").len(), 1);
}

#[test]
fn store_roundtrip_atomic_and_size_cap() {
    let dir = tmp("store");
    let store = MapStore::new(&dir);
    assert!(store.load(&app()).unwrap().is_none());
    let m = learn_tree(tree());
    store.save(&m).unwrap();
    assert_eq!(store.load(&app()).unwrap().unwrap(), m);
    assert!(!dir.join("notepad.alm.tmp").exists());

    // Огромная карта усекается под предел и остаётся читаемой.
    let mut big = m.clone();
    big.nodes = (0..MAX_NODES)
        .map(|i| MapNode::new(&format!("{i}{}", "ы".repeat(110)), UiRole::Button, &[0; 20]))
        .collect();
    store.save(&big).unwrap();
    let len = std::fs::metadata(dir.join("notepad.alm")).unwrap().len();
    assert!(len <= MAX_MAP_BYTES as u64, "{len}");
    let back = store.load(&app()).unwrap().unwrap();
    assert!(!back.nodes.is_empty() && back.nodes.len() < MAX_NODES);

    // В карте прежнего формата могли остаться имена документов: раскрытое снимется заново.
    let old = crate::merge_explored(None, &explored_menu(), &app(), "1", 5);
    store.save(&old).unwrap();
    let path = dir.join("notepad.alm");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[3] = b'1';
    std::fs::write(&path, bytes).unwrap();
    let back = store.load(&app()).unwrap().unwrap();
    let names: Vec<&str> = back.nodes.iter().map(|n| &*n.name).collect();
    assert_eq!(names, ["Файл", "Правка"]);
    assert!(!back.is_explored());

    // Испорченная карта не принимается.
    std::fs::write(dir.join("notepad.alm"), b"ALM1oops").unwrap();
    assert!(matches!(store.load(&app()), Err(MapError::Corrupt)));
    let _ = std::fs::remove_dir_all(&dir);
}

struct Ctx {
    sched: MapScheduler,
    fake: FakeSnapshot,
    dir: std::path::PathBuf,
}

fn ctx(name: &str) -> Ctx {
    let dir = tmp(name);
    Ctx {
        sched: MapScheduler::new(MapStore::new(&dir), Duration::from_secs(1)),
        fake: FakeSnapshot::new(tree()),
        dir,
    }
}

fn fg(app: &AppId, ver: &str) -> Foreground<'static> {
    // Утечка в тесте безопасна и дёшева.
    Foreground {
        app: Box::leak(Box::new(app.clone())),
        version_hint: Box::leak(ver.to_string().into_boxed_str()),
        window: WIN,
    }
}

#[test]
fn scheduler_respects_idle_and_game() {
    let mut c = ctx("sched-idle");
    let f = fg(&app(), "1");
    assert_eq!(
        c.sched.tick(&f, &c.fake, 100, || true, || true),
        Tick::GameForeground
    );
    assert_eq!(
        c.sched.tick(&f, &c.fake, 100, || false, || false),
        Tick::NotIdle
    );
    assert_eq!(c.fake.calls(), 0, "окно не читалось, пока хозяин занят");
    assert_eq!(
        c.sched.tick(&f, &c.fake, 100, || true, || false),
        Tick::Learned { nodes: 5 }
    );
    assert_eq!(c.fake.calls(), 1);
    let _ = std::fs::remove_dir_all(&c.dir);
}

#[test]
fn scheduler_learns_once_per_version_per_day() {
    let mut c = ctx("sched-day");
    let f = fg(&app(), "1");
    assert!(matches!(
        c.sched.tick(&f, &c.fake, 1000, || true, || false),
        Tick::Learned { .. }
    ));
    // Повторно в тот же день: ни проверка тишины, ни чтение окна не вызываются.
    let t = c
        .sched
        .tick(&f, &c.fake, 1000 + 3600, || panic!("не должно"), || false);
    assert_eq!(t, Tick::AlreadyLearned);
    // Новый процесс (пустая память) видит свежую карту на диске.
    let mut c2 = Ctx {
        sched: MapScheduler::new(MapStore::new(&c.dir), Duration::from_secs(1)),
        fake: FakeSnapshot::new(tree()),
        dir: c.dir.clone(),
    };
    let t = c2
        .sched
        .tick(&f, &c2.fake, 2000, || panic!("не должно"), || false);
    assert_eq!(t, Tick::AlreadyLearned);
    assert_eq!(c2.fake.calls(), 0);
    // Другая версия — снова, через сутки — снова.
    let f2 = fg(&app(), "2");
    assert!(matches!(
        c.sched.tick(&f2, &c.fake, 3000, || true, || false),
        Tick::Learned { .. }
    ));
    assert!(matches!(
        c.sched.tick(&f2, &c.fake, 3000 + 86_400, || true, || false),
        Tick::Learned { .. }
    ));
    let _ = std::fs::remove_dir_all(&c.dir);
}

#[test]
fn scheduler_failure_backs_off() {
    let dir = tmp("sched-fail");
    let mut s = MapScheduler::new(MapStore::new(&dir), Duration::from_secs(1));
    let bad = FakeSnapshot::failing(DesktopError::WindowGone);
    let f = fg(&app(), "1");
    assert_eq!(s.tick(&f, &bad, 100, || true, || false), Tick::Failed);
    assert_eq!(
        s.tick(&f, &bad, 160, || panic!("не должно"), || false),
        Tick::Failed
    );
    assert_eq!(bad.calls(), 1);
    assert_eq!(s.tick(&f, &bad, 800, || true, || false), Tick::Failed);
    assert_eq!(bad.calls(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Узел карты с `AutomationId` для тестов прямого поиска.
fn id_node(name: &str, role: UiRole, id: Option<&str>, parent: Option<u32>) -> MapNode {
    MapNode {
        parent,
        auto_id: id.map(Into::into),
        ..MapNode::new(name, role, &[0])
    }
}

fn id_map(nodes: Vec<MapNode>) -> AppMap {
    AppMap {
        app: app(),
        version_hint: "v".into(),
        nodes,
        built_at: 1,
        sections: Vec::new(),
    }
}

#[test]
fn automation_id_survives_learning_and_the_store() {
    let mut raw_nodes = vec![raw("Сохранить", UiRole::Button, None)];
    raw_nodes[0].automation_id = Some("SaveBtn".into());
    raw_nodes.push(raw("Без ид", UiRole::Button, None));
    let nodes = learn::build_nodes(&raw_nodes);
    assert_eq!(nodes[0].auto_id.as_deref(), Some("SaveBtn"));
    assert_eq!(nodes[1].auto_id, None);
    let dir = tmp("autoid");
    let store = MapStore::new(&dir);
    let m = id_map(nodes);
    store.save(&m).unwrap();
    assert_eq!(store.load(&app()).unwrap().unwrap(), m);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_maps_without_automation_id_still_load() {
    let json = r#"{"app":"notepad","version_hint":"v","built_at":1,
        "nodes":[{"name":"Файл","role":"menu_item","path":[0]}]}"#;
    let m: AppMap = serde_json::from_str(json).unwrap();
    assert_eq!(m.nodes[0].auto_id, None);
}

#[test]
fn direct_id_needs_one_unambiguous_answer() {
    let mut f = MapFinder::new();
    let roles = [UiRole::Button];
    let m = id_map(vec![
        id_node("Сохранить", UiRole::Button, Some("SaveBtn"), None),
        id_node("Отмена", UiRole::Button, None, None),
    ]);
    assert_eq!(f.direct_id(&m, "сохранить", &roles), Some("SaveBtn"));
    // У узла нет идентификатора: прямого пути нет.
    assert_eq!(f.direct_id(&m, "отмена", &roles), None);
    // Не та роль.
    assert_eq!(f.direct_id(&m, "сохранить", &[UiRole::Tab]), None);
    // Одинаковое имя, разные идентификаторы: неоднозначно.
    let twice = id_map(vec![
        id_node("ОК", UiRole::Button, Some("a"), None),
        id_node("ОК", UiRole::Button, Some("b"), None),
    ]);
    assert_eq!(f.direct_id(&twice, "ок", &roles), None);
    // Одно и то же — можно.
    let same = id_map(vec![
        id_node("ОК", UiRole::Button, Some("a"), None),
        id_node("ОК", UiRole::Button, Some("a"), None),
    ]);
    assert_eq!(f.direct_id(&same, "ок", &roles), Some("a"));
}

#[test]
fn id_chain_walks_ancestors_root_first() {
    let m = id_map(vec![
        id_node("Панель", UiRole::Other, Some("Toolbar"), None),
        id_node("Группа", UiRole::Other, None, Some(0)),
        id_node("Сохранить", UiRole::Button, Some("SaveBtn"), Some(1)),
    ]);
    assert_eq!(m.id_chain(2), vec!["Toolbar", "SaveBtn"]);
    assert_eq!(m.id_chain(99), Vec::<&str>::new());
}

#[test]
fn owner_packs_in_the_maps_folder_override_builtin_ones() {
    let dir = tmp("packs");
    let packs = dir.join("packs");
    std::fs::create_dir_all(&packs).unwrap();
    std::fs::write(
        packs.join("a.json"),
        r#"{"app":"vscode","commands":[{"id":"save","phrases":["сохрани"],"steps":["key:ctrl+alt+s"]}]}"#,
    )
    .unwrap();
    std::fs::write(packs.join("b.json"), "битый").unwrap();
    let book = MapStore::new(&dir).load_packs();
    let save = book
        .by_app("vscode")
        .and_then(|p| p.command("save"))
        .unwrap();
    assert!(matches!(&save.steps[0], alfred_app_commands::Step::Keys(k) if &**k == "ctrl+alt+s"));
    assert!(book.by_app("premiere").is_some());
    // Без папки пакетов — только встроенные.
    assert!(
        MapStore::new(dir.join("нет"))
            .load_packs()
            .by_app("vscode")
            .is_some()
    );
}

fn revealed(name: &str, role: UiRole, parent: u32, via: Via) -> RawNode {
    RawNode {
        via,
        ..raw(name, role, Some(parent))
    }
}

/// Окно: меню «Файл» (раскрыто: «Экспорт» → «PDF» с подсказкой) и «Правка».
fn explored_menu() -> alfred_desktop::Explored {
    let mut pdf = revealed("PDF", UiRole::MenuItem, 2, Via::Expand);
    pdf.help = Some("Сохранить как документ PDF".into());
    pdf.accelerator = Some("Ctrl+Shift+E".into());
    alfred_desktop::Explored {
        nodes: vec![
            raw("Файл", UiRole::MenuItem, None),
            raw("Правка", UiRole::MenuItem, None),
            revealed("Экспорт", UiRole::MenuItem, 0, Via::Expand),
            pdf,
        ],
        done: vec![(0x0000_FFFF, 1), (0x0001_FFFF, 2)],
        revealed: 2,
        skipped: 0,
        stop: None,
    }
}

#[test]
fn explored_menu_is_found_by_name_and_help_with_its_path() {
    let m = merge_explored(None, &explored_menu(), &app(), "1", 5);
    let mut f = MapFinder::new();
    let hit = f.find_at(&m, "экспорт pdf");
    assert!(
        hit.is_empty(),
        "слова из разных пунктов не склеиваются: {hit:?}"
    );
    let (_, i) = f.find_at(&m, "pdf")[0];
    let names: Vec<&str> = m.trail(i).iter().map(|&k| &*m.nodes[k].name).collect();
    assert_eq!(names, ["Файл", "Экспорт", "PDF"]);
    assert_eq!(m.nodes[i].via, Via::Expand);
    assert_eq!(m.nodes[i].shortcut.as_deref(), Some("Ctrl+Shift+E"));
    // Пункт находится и по подсказке, которой нет в имени.
    let (_, j) = f.find_at(&m, "документ")[0];
    assert_eq!(j, i);
}

#[test]
fn unchanged_sections_keep_their_revealed_nodes_and_changed_ones_drop_them() {
    let first = merge_explored(None, &explored_menu(), &app(), "1", 5);
    // Второй раз раскрывать нечего: разделы известны, пришли только видимые сразу узлы.
    let mut again = explored_menu();
    again.nodes.retain(|n| n.via == Via::Direct);
    again.revealed = 0;
    let kept = merge_explored(Some(first.clone()), &again, &app(), "1", 9);
    assert_eq!(kept.nodes.len(), first.nodes.len());
    let pdf = kept.nodes.iter().position(|n| &*n.name == "PDF").unwrap();
    assert_eq!(kept.trail(pdf).len(), 3, "родители переставлены верно");
    // «Файл» изменился (новый отпечаток): его раскрытое не переносится, пока не изучено заново.
    let mut changed = again.clone();
    changed.done = vec![(0x0000_FFFF, 99), (0x0001_FFFF, 2)];
    let dropped = merge_explored(Some(first.clone()), &changed, &app(), "1", 9);
    assert!(dropped.nodes.iter().all(|n| n.via == Via::Direct));
    // Другая версия программы: старое не переносится совсем.
    let other = merge_explored(Some(first), &again, &app(), "2", 9);
    assert!(other.nodes.iter().all(|n| n.via == Via::Direct));
}

#[test]
fn binary_store_keeps_every_field() {
    let dir = tmp("wire");
    let store = MapStore::new(&dir);
    let m = merge_explored(None, &explored_menu(), &app(), "1.2", 77);
    store.save(&m).unwrap();
    assert_eq!(store.load(&app()).unwrap().unwrap(), m);
    // Старый JSON-файл ещё читается, а после новой записи исчезает.
    std::fs::remove_file(dir.join("notepad.alm")).unwrap();
    std::fs::write(dir.join("notepad.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    let old = store.load(&app()).unwrap().unwrap();
    assert_eq!((&*old.nodes[1].name, old.is_explored()), ("Правка", false));
    store.save(&m).unwrap();
    assert!(!dir.join("notepad.json").exists());
    // Обрезанный файл — это «испорчен», а не паника.
    let bytes = std::fs::read(dir.join("notepad.alm")).unwrap();
    std::fs::write(dir.join("notepad.alm"), &bytes[..bytes.len() - 3]).unwrap();
    assert!(matches!(store.load(&app()), Err(MapError::Corrupt)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explore_runs_in_background_only_when_ready_and_once_a_day() {
    use alfred_desktop::FakeExplore;
    use std::sync::Arc;

    let _one = EXPLORE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tmp("deep");
    let mut s = MapScheduler::new(MapStore::new(&dir), Duration::from_secs(1));
    let f = fg(&app(), "1");
    let fake = Arc::new(FakeExplore::new(Ok(explored_menu())));
    let go = Duration::from_millis(1);
    // Хозяин вернулся до начала: изучения нет.
    assert_eq!(
        s.explore_later(&f, fake.clone(), Duration::from_secs(60), 100, || true),
        ExploreTick::Scheduled
    );
    assert_eq!(
        s.explore_later(&f, fake.clone(), go, 100, || true),
        ExploreTick::Running
    );
    s.cancel_explore();
    s.finish_explore(100);
    assert_eq!(fake.calls(), 0);
    // Окно уже не то или хозяин работает: тоже нет.
    s.explore_later(&f, fake.clone(), go, 100, || false);
    s.finish_explore(100);
    assert_eq!(fake.calls(), 0);
    // Меню раскрывает другой: своё изучение не начато, но и неудачей это не считается.
    let other = crate::ExploreTurn::take();
    s.explore_later(&f, fake.clone(), go, 100, || true);
    s.finish_explore(100);
    assert_eq!((other.is_some(), fake.calls()), (true, 0));
    drop(other);
    // Тихо: изучили, карта сохранена, сутки не повторяем.
    s.explore_later(&f, fake.clone(), go, 100, || true);
    s.finish_explore(100);
    assert_eq!(fake.calls(), 1);
    assert_eq!(
        MapStore::new(&dir)
            .load(&app())
            .unwrap()
            .unwrap()
            .nodes
            .len(),
        4
    );
    assert_eq!(
        s.explore_later(&f, fake.clone(), go, 200, || true),
        ExploreTick::AlreadyExplored
    );
    // Следующий раз знает изученные разделы.
    s.explore_later(&f, fake.clone(), go, 100 + 86_400, || true);
    s.finish_explore(100 + 86_400);
    assert_eq!(fake.last_known().len(), 2);
    // Обрыв (хозяин тронул мышь) повторяется не раньше чем через десять минут.
    let mut cut = explored_menu();
    cut.stop = Some(alfred_desktop::Stop::Aborted);
    let g = fg(&AppId::new("calc").unwrap(), "1");
    let cut = Arc::new(FakeExplore::new(Ok(cut)));
    s.explore_later(&g, cut.clone(), go, 1000, || true);
    s.finish_explore(1000);
    assert_eq!(
        s.explore_later(&g, cut, go, 1100, || true),
        ExploreTick::Waiting
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Карта со стартовой страницы на листе снимается заново, но раздел, который уже закрыл
/// программу на уроке, не забывается, а обычное изучение отметок урока не стирает.
#[test]
fn a_map_is_taken_again_on_the_sheet_only_once() {
    let mut map = merge_explored(None, &explored_menu(), &app(), "1", 5);
    assert!(map.is_explored() && !map.seen_on_sheet());
    map.begin_on_sheet();
    assert!(!map.is_explored());
    map.sections.push((7, 7));
    map.begin_on_sheet();
    assert!(map.sections.contains(&(7, 7)));
    map.finish_on_sheet();
    let again = merge_explored(Some(map), &explored_menu(), &app(), "1", 6);
    assert!(again.seen_on_sheet());
}

/// Поиск по пятидесяти тысячам узлов укладывается в 0,1 мс (проверяется только в release).
#[test]
#[cfg_attr(debug_assertions, ignore = "замер: cargo test --release")]
fn lookup_over_fifty_thousand_nodes_is_under_a_tenth_of_a_millisecond() {
    let words = [
        "файл",
        "правка",
        "вид",
        "экспорт",
        "импорт",
        "печать",
        "вставка",
        "формат",
        "сервис",
        "справка",
        "рисунок",
        "таблица",
        "слой",
        "кисть",
        "фильтр",
        "выделение",
        "окно",
        "текст",
    ];
    let nodes: Vec<MapNode> = (0..MAX_NODES)
        .map(|i| {
            let name = format!("{} {} {}", words[i % 18], words[(i / 18) % 18], i % 977);
            let mut n = MapNode::new(
                &name,
                UiRole::MenuItem,
                &[u16::try_from(i % 60000).unwrap()],
            );
            n.shortcut = (i % 7 == 0).then(|| "Ctrl+E".into());
            n
        })
        .collect();
    let m = id_map(nodes);
    let mut f = MapFinder::new();
    assert!(!f.find(&m, "экспорт файл 5").is_empty());
    for q in [
        "экспорт файл 5",
        "кисть",
        "слой фильтр",
        "таблица окно 76",
        "эксопрт",
    ] {
        let t = std::time::Instant::now();
        let n = 200;
        for _ in 0..n {
            std::hint::black_box(f.find_at(&m, q));
        }
        let each = t.elapsed() / n;
        if !cfg!(debug_assertions) {
            assert!(each < Duration::from_micros(100), "{q}: {each:?}");
        }
    }
}

#[test]
fn explored_map_of_this_version_is_not_explored_again_after_restart() {
    use alfred_desktop::FakeExplore;
    use std::sync::Arc;

    let _one = EXPLORE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tmp("restart");
    let f = fg(&app(), "1");
    let fake = Arc::new(FakeExplore::new(Ok(explored_menu())));
    let go = Duration::from_millis(1);
    let mut first = MapScheduler::new(MapStore::new(&dir), Duration::from_secs(1));
    first.explore_later(&f, fake.clone(), go, 100, || true);
    first.finish_explore(100);
    assert_eq!(fake.calls(), 1);
    // Новый запуск (пустая память расписания): карта на диске изучена, меню не трогаем.
    let mut second = MapScheduler::new(MapStore::new(&dir), Duration::from_secs(1));
    assert_eq!(
        second.explore_later(&f, fake.clone(), go, 200, || true),
        ExploreTick::AlreadyExplored
    );
    // Другая версия программы изучается заново.
    let g = fg(&app(), "2");
    assert_eq!(
        second.explore_later(&g, fake.clone(), go, 200, || true),
        ExploreTick::Scheduled
    );
    second.finish_explore(200);
    assert_eq!(fake.calls(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recent_documents_stay_out_of_the_map_and_document_menus_are_noticed() {
    let nodes = crate::learn::build_nodes(&[
        raw("Файл", UiRole::MenuItem, None),
        revealed("Отчёт за май.docx", UiRole::ListItem, 0, Via::Expand),
        revealed(r"C:\Users\x\план", UiRole::ListItem, 0, Via::Expand),
        revealed("Сохранить как...", UiRole::MenuItem, 0, Via::Expand),
        // Windows прячет расширения: остаются номер и место.
        revealed("1 Дневник", UiRole::MenuItem, 0, Via::Expand),
        revealed("Недавние файлы", UiRole::MenuItem, 0, Via::Expand),
        revealed("Дневник", UiRole::MenuItem, 5, Via::Expand),
    ]);
    let names: Vec<&str> = nodes.iter().map(|n| &*n.name).collect();
    assert_eq!(names, ["Файл", "Сохранить как...", "Недавние файлы"]);
    let mut map = AppMap {
        app: alfred_domain::AppId::new("x").unwrap(),
        version_hint: "1".into(),
        nodes,
        built_at: 0,
        sections: Vec::new(),
    };
    assert!(crate::has_documents(&map));
    map.nodes.remove(0);
    assert!(!crate::has_documents(&map));
}
