//! Тесты школы программ.

#![allow(clippy::unwrap_used)]

use super::*;

fn node(name: &str, role: UiRole, parent: Option<u32>, key: Option<&str>) -> MapNode {
    let mut n = MapNode::new(name, role, &[0]);
    n.parent = parent;
    n.shortcut = key.map(Into::into);
    if parent.is_some() {
        n.via = Via::Expand;
    }
    n
}

fn map() -> AppMap {
    use UiRole::{Button, Document, Edit, ListItem, MenuItem, Other, Tab};
    AppMap {
        app: AppId::new("paint").unwrap(),
        version_hint: "11.0".into(),
        nodes: vec![
            node("Отчет о зарплате - Paint", Other, None, None),
            node("Файл", MenuItem, None, None),       // 1
            node("Экспорт", MenuItem, Some(1), None), // 2
            node("PNG", MenuItem, Some(2), None),     // 3
            node("Повернуть", MenuItem, Some(1), Some("Ctrl+R")), // 4
            node("Удалить", MenuItem, Some(1), Some("Ctrl+D")), // 5
            node("Недавние", MenuItem, Some(1), None), // 6
            node("Мой секрет", MenuItem, Some(6), None),
            node("паспорт.png", Button, None, None),
            node("C:\\Users\\x", Button, None, None),
            node("ivan@mail.ru", Button, None, None),
            node("Черновик договора", Document, None, None),
            node("пароль 12345", Edit, None, None),
            node("Семейное фото", ListItem, None, None),
            node("Зарплата", Tab, None, None),
            node("Отчет «Иванов»", Button, None, None),
        ],
        built_at: 1,
        sections: Vec::new(),
    }
}

const REPLY: &str = r#"Вот: {"aliases":["пейнт"],"commands":[
    {"id":"rotate","phrases":["поверни картинку"],"steps":["menu:Файл > Повернуть"]},
    {"id":"export_png","phrases":["экспортируй в пнг"],"steps":["menu:Экспорт > PNG"]},
    {"id":"drop_layer","phrases":["убери слой"],"steps":["key:ctrl+d"]},
    {"id":"magic","phrases":["авто улучшение"],"steps":["key:ctrl+shift+m"]},
    {"id":"wipe_all","phrases":["очисти всё полотно"],"steps":["key:ctrl+shift+n"]},
    {"id":"ghost","phrases":["несуществующее"],"steps":["menu:Вид > Призрак"]},
    {"id":"typed","phrases":["набери это"],"steps":["type:format c:"]},
    {"id":"power","phrases":["выключи"],"steps":["key:alt+f4"]},
    {"id":"save","phrases":["сохрани"],"steps":["key:ctrl+s"]}
]}"#;

/// Программа с обычным меню, без ленты: уроку есть что показать мозгу, и личного там нет.
#[test]
fn program_without_a_ribbon_can_be_taught() {
    let mut map = map();
    map.nodes.push(node("Ширина:", UiRole::Edit, None, None));
    map.nodes
        .push(node("Zuletzt verwendet", UiRole::MenuItem, Some(1), None));
    map.nodes
        .push(node("Steuererklärung", UiRole::MenuItem, Some(17), None));
    map.nodes.push(node("Вид", UiRole::MenuItem, None, None));
    map.nodes
        .push(node("Сетка", UiRole::MenuItem, Some(19), None));
    assert_eq!(essentials(&map, 6000), None);
    let labels = lesson_labels(&map, 6000).unwrap();
    assert!(labels.contains("Вид > Сетка"), "{labels}");
    // Недавний документ в «Файле» от команды не отличить: меню не показывается целиком.
    assert!(!labels.contains("Файл"), "{labels}");
    assert!(labels.ends_with("поля ввода: Ширина:"), "{labels}");
    for secret in ["Зарплата", "секрет", "паспорт", "12345", "Steuer"] {
        assert!(!labels.contains(secret), "{secret}: {labels}");
    }
}

#[test]
fn nothing_but_interface_labels_goes_to_the_brain() {
    let list = digest(&map());
    for keep in ["Файл > Экспорт", "Файл > Повернуть [ctrl+r]"] {
        assert!(list.contains(keep), "{list}");
    }
    // Недавний документ без номера и расширения от «PNG» не отличить: оба не показываются.
    assert!(!list.contains("PNG"), "{list}");
    for secret in [
        "зарплат",
        "Зарплата",
        "секрет",
        "паспорт",
        "Users",
        "ivan",
        "договор",
        "12345",
        "фото",
        "Иванов",
    ] {
        assert!(!list.contains(secret), "{secret}: {list}");
    }
    assert!(!teachable(&AppId::new("chrome").unwrap()));
    assert!(!teachable(&AppId::new("telegram").unwrap()));
    assert!(!teachable(&AppId::new("wt").unwrap()));
    // Имя терминала короткое: кусок чужого имени это не он.
    assert!(teachable(&AppId::new("drawtool").unwrap()));
}

#[test]
fn instant_pass_builds_verified_commands_with_risk_and_privacy() {
    let (pack, report) = build_pack(&map(), &[]);
    let pack = pack.unwrap();
    for secret in ["зарплат", "секрет", "паспорт", "ivan", "Иванов"] {
        assert!(!pack.contains(secret), "{secret}: {pack}");
    }
    assert_eq!((report.instant, report.generated), (5, 0));
    let dir = std::env::temp_dir().join(format!("alfred-instant-{}", std::process::id()));
    let learned = Learned::open(&dir);
    learned.save(&pack).unwrap();
    let ask = |p: &str| learned.resolve(p, "paint").map(|h| h.command.to_string());
    assert_eq!(ask("поверни").as_deref(), Some("map_4"));
    assert_eq!(ask("открой меню файл").as_deref(), Some("map_1"));
    assert_eq!(ask("png").as_deref(), Some("map_3"));
    // Голосом пункт «Файла» доступен, а мозгу в списке команд не показывается.
    let hint = learned.hint("paint", 1000).unwrap();
    assert!(
        hint.contains("повернуть") && !hint.contains("png"),
        "{hint}"
    );
    assert_eq!(
        learned.risk(Some("paint"), &ask("удали").unwrap()),
        Reversibility::Irreversible
    );
    assert_eq!(
        split_key("Копировать (Ctrl+C)"),
        ("Копировать", Some("ctrl+c".into()))
    );
    assert_eq!(split_key("Слой (2)").1, None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn school_writes_a_checked_pack_once_and_keeps_the_daily_cap() {
    let dir = std::env::temp_dir().join(format!("alfred-school-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let maps = MapStore::new(dir.join("maps"));
    maps.save(&map()).unwrap();
    let learned = Learned::open(dir.join("packs-learned"));
    let school = School {
        maps: &maps,
        learned: &learned,
        state: dir.join("school.json"),
    };
    let app = AppId::new("paint").unwrap();
    let asked = AtomicUsize::new(0);
    let brain = |_: &str, _: &str| {
        asked.fetch_add(1, Ordering::Relaxed);
        Some(REPLY.to_owned())
    };
    let Lesson::Learned(r) = school.teach(&app, 100, false, &brain, &|| false) else {
        panic!("урок не вышел");
    };
    assert_eq!(
        (r.generated, r.verified, r.unverified, r.dropped, r.sections),
        (9, 3, 1, 5, 1)
    );
    // Одинаковые ответы разных разделов сливаются, а не удваивают команды.
    let once = build_pack(&map(), &[REPLY.to_owned()]).0;
    let twice = build_pack(&map(), &[REPLY.to_owned(), REPLY.to_owned()]).0;
    assert_eq!(once, twice);
    // Без модели: проверенные фразы при этой программе впереди; синоним — у пункта из карты.
    assert_eq!(learned.resolve("в пейнте нет", "paint"), None);
    let hit = learned.resolve("поверни картинку", "paint").unwrap();
    assert_eq!(&*hit.command, "map_4");
    assert_eq!(learned.resolve("поверни картинку", "word"), None);
    // Опасное спрашивает «да», даже если фраза невинная.
    let layer = learned.resolve("убери слой", "paint").unwrap();
    assert_eq!(
        learned.risk(Some("paint"), &layer.command),
        Reversibility::Irreversible
    );
    // Непроверенная клавиша не работает до первого успеха; после отказа исчезает.
    assert_eq!(learned.resolve("авто улучшение", "paint"), None);
    learned.settle("paint", "magic", true);
    assert!(learned.resolve("авто улучшение", "paint").is_some());
    learned.settle("paint", "magic", false);
    assert!(learned.command("paint", "magic").is_none());
    // Та же версия второй раз не составляется; при пределе суток остаётся проход по карте.
    assert_eq!(
        school.teach(&app, 200, false, &brain, &|| false),
        Lesson::AlreadyDone
    );
    let full = State {
        day: 0,
        used: DAILY_APPS,
        done: BTreeMap::new(),
        open: BTreeMap::new(),
    };
    assert!(school.update_state(|s| *s = full));
    assert!(matches!(
        school.teach(&app, 300, false, &brain, &|| false),
        Lesson::DailyLimit(r) if r.instant == 5
    ));
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    let _ = fs::remove_dir_all(&dir);
}

/// Мозг ответил не на все разделы: выученное не стирается, завтра спрашиваются только остальные, а
/// вечно молчащий раздел не съедает дневной предел.
#[test]
fn unanswered_sections_are_asked_again_and_the_rest_is_kept() {
    let dir = std::env::temp_dir().join(format!("alfred-school-part-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let maps = MapStore::new(dir.join("maps"));
    let mut big = map();
    // Второй раздел: большое меню, в первый запрос оно не помещается.
    let menu = u32::try_from(big.nodes.len()).unwrap();
    big.nodes
        .push(node("Фильтры", UiRole::MenuItem, None, None));
    for n in 0..80 {
        let name = format!("Художественный фильтр номер {n}");
        big.nodes
            .push(node(&name, UiRole::MenuItem, Some(menu), None));
    }
    maps.save(&big).unwrap();
    let learned = Learned::open(dir.join("packs-learned"));
    let school = School {
        maps: &maps,
        learned: &learned,
        state: dir.join("school.json"),
    };
    let app = AppId::new("paint").unwrap();
    let asked = AtomicUsize::new(0);
    let half = |_: &str, ask: &str| {
        asked.fetch_add(1, Ordering::Relaxed);
        ask.contains("Повернуть").then(|| REPLY.to_owned())
    };
    let day = |n: u64| n * 86_400;
    let teach = |n: u64| {
        let before = asked.load(Ordering::Relaxed);
        let lesson = school.teach(&app, day(n), false, &half, &|| false);
        (lesson, asked.load(Ordering::Relaxed) - before)
    };
    let (first, all) = teach(1);
    assert!(matches!(first, Lesson::Learned(_)) && all > 1);
    learned.settle("paint", "magic", false);
    // В те же сутки второй попытки нет, и ничего не стёрто.
    assert!(matches!(teach(1), (Lesson::DailyLimit(_), 0)));
    let _ = school.instant(&app);
    assert!(learned.resolve("поверни картинку", "paint").is_some());
    // Прервал хозяин: попытка этих суток остаётся.
    school.teach(&app, day(2), false, &|_, _| None, &|| true);
    assert_eq!(school.read_state().used, 0);
    assert!(matches!(teach(2), (Lesson::NoBrain(_), n) if n == all - 1));
    // Карта той же версии выросла: изменившийся раздел спросят снова, а выученное остаётся.
    big.nodes
        .push(node("Повернуть лист", UiRole::MenuItem, None, None));
    maps.save(&big).unwrap();
    let rest = |_: &str, ask: &str| (!ask.contains("Повернуть")).then(|| "{}".to_owned());
    school.teach(&app, day(3), false, &rest, &|| false);
    assert!(learned.resolve("поверни картинку", "paint").is_some());
    let (_, again) = teach(4);
    assert_eq!(again, 1);
    assert!(learned.resolve("поверни картинку", "paint").is_some());
    // Клавиша, не прошедшая живую пробу, с новыми ответами не вернулась.
    assert!(learned.command("paint", "magic").is_none());
    assert_eq!(teach(5), (Lesson::AlreadyDone, 0));
    let _ = fs::remove_dir_all(&dir);
}
