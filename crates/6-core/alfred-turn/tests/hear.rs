//! Помощь слуху: разбор без исполнения и словарь горячих слов из того, что знает движок.

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{ActionKind, AppId};
use alfred_exec::{ManualClock, MemoryIntentLog};
use alfred_fuzzy::Hotwords;
use alfred_turn::{AppListing, Probe, SkillBook, TurnConfig, TurnEngine};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn engine() -> Engine {
    let d = FakeDesktop::new();
    d.install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

#[test]
fn probe_tells_understood_from_unknown_without_launching() {
    let mut e = engine();
    assert_eq!(
        e.probe("открой блокнот"),
        Probe::Known {
            kind: Some(ActionKind::OpenApp {
                app: app("notepad")
            }),
            trivial: true,
            parts: 1,
        }
    );
    // Закрытие не тривиально: его стоит переспросить при сомнении.
    assert!(matches!(
        e.probe("закрой блокнот"),
        Probe::Known { trivial: false, .. }
    ));
    assert_eq!(e.probe("расскажи анекдот про программиста"), Probe::Unknown);
    assert_eq!(e.executor().desktop().total_launches(), 0);
}

/// Конец фразы судят по последней просьбе: перед текстом после «напиши» хозяин ещё думает.
#[test]
fn the_last_request_tells_whether_the_owner_has_finished() {
    let mut e = engine();
    for (said, last) in [
        ("открой блокнот и напиши", "напиши"),
        ("открой блокнот, напиши письмо маме", "напиши письмо маме"),
        ("громче, открой блокнот", "открой блокнот"),
        (
            "открой блокнот на втором экране",
            "открой блокнот на втором экране",
        ),
        ("расскажи анекдот", "расскажи анекдот"),
    ] {
        assert_eq!(e.last_clause(said), last, "{said}");
    }
}

#[test]
fn hot_words_come_from_apps_and_sites_but_never_from_verbs() {
    let e = engine();
    let mut hot = Hotwords::new();
    e.fill_hotwords(&mut hot);
    assert!(hot.contains("блокнот"));
    assert!(hot.contains("ютуб"));
    assert!(!hot.contains("закрой"));
    assert!(!hot.contains("пукнот"));
    // Слово просьбы не меняется даже там, где похожее на него есть в словаре.
    assert_eq!(hot.correct("сохрани блакнот").text, "сохрани блокнот");
    // Связка после имени программы не съедается: дальше идёт вторая просьба.
    let two = "открой телеграм и закрой блокнот";
    assert_eq!(hot.correct(two).text, two);
}

#[test]
fn names_are_known_by_their_sound_and_plain_words_stay() {
    let mut e = engine();
    e.extend_apps(
        [
            "OBS Studio",
            "Visual Studio Code",
            "Notion",
            "Windows Terminal",
        ]
        .map(|n| -> AppListing {
            let id = app(&n.to_lowercase().replace(' ', ""));
            let short = n.strip_suffix(" Studio").unwrap_or(n);
            (id, n.into(), vec![n.into(), short.into()], false)
        }),
    );
    let mut hot = Hotwords::new();
    e.fill_hotwords(&mut hot);
    for (heard, name) in [
        ("закрой о би эс", "obsstudio"),
        ("закрой абиэс", "obsstudio"),
        ("закрой ви эс код", "visualstudiocode"),
        ("закрой ноушн", "notion"),
        ("закрой виндоус терминал", "windowsterminal"),
    ] {
        let kind = Some(ActionKind::CloseApp { app: app(name) });
        let fixed = hot.correct(heard).text;
        assert!(
            matches!(e.probe(&fixed), Probe::Known { kind: k, .. } if k == kind),
            "{heard} -> {fixed}"
        );
    }
    for same in [
        "почему ты так медленно отвечаешь",
        "проверь почту",
        "напиши в телеграм",
        "найди на ютуб лофи",
    ] {
        assert_eq!(hot.correct(same).text, same);
    }
}

#[test]
fn epoch_changes_when_apps_or_skills_change() {
    let mut e = engine();
    let before = e.hot_epoch();
    let listing: AppListing = (
        app("discord"),
        "Discord".into(),
        vec!["Discord".into()],
        false,
    );
    e.extend_apps([listing]);
    let with_apps = e.hot_epoch();
    assert_ne!(before, with_apps);
    let e2 = engine().with_skills(SkillBook::in_memory());
    assert_eq!(e2.hot_epoch(), before);
    let mut hot = Hotwords::new();
    e.fill_hotwords(&mut hot);
    assert!(hot.contains("discord"));
}

#[test]
fn quick_close_needs_a_visible_window_and_a_sure_unlinked_close() {
    use alfred_turn::CloseEnd;
    // Окна нет: короткого пути нет.
    let mut e = engine();
    assert_eq!(e.close_end("закрой блокнот"), CloseEnd::No);
    // Окно есть: короткий путь открыт, но не для открытия, не для фразы с продолжением.
    let d = FakeDesktop::new();
    d.install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    d.add_window(app("notepad"));
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    assert_eq!(e.close_end("закрой блокнот"), CloseEnd::Quick);
    assert_eq!(e.close_end("открой блокнот"), CloseEnd::No);
    assert_eq!(e.close_end("закрой блокнот и открой хром"), CloseEnd::No);
}

#[test]
fn quick_close_is_closed_for_a_tray_process_without_windows() {
    use alfred_desktop::BackgroundScript;
    use alfred_turn::CloseEnd;
    let d = FakeDesktop::new();
    d.install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    d.add_background(app("notepad"), BackgroundScript::NeedsTerminate);
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    assert_eq!(e.close_end("закрой блокнот"), CloseEnd::No);
}

/// Имя лишь похоже на сказанное: ход отдаст такую фразу мозгу, и слух обязан знать это заранее,
/// иначе второе мнение не спросят. Так же с сайтом: «косу» это не начало «госуслуг».
#[test]
fn a_half_matched_name_is_not_understood() {
    let mut e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    e.extend_apps(vec![(
        app("epicgameslauncher"),
        "Epic Games Launcher".into(),
        vec!["Games".into()],
        false,
    )]);
    assert_eq!(e.probe("включи камер"), Probe::Unknown);
    assert_eq!(e.probe("открой косу"), Probe::Unknown);
    assert!(matches!(e.probe("открой ютюб"), Probe::Known { .. }));
}
