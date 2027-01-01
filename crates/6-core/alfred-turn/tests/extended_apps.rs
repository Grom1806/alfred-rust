//! Любая установленная программа: слова и названия из индекса, ответы настоящим именем.

use std::sync::mpsc;

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{ActionKind, AppId, Channel, Origin, TurnEvent};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{AppListing, TurnConfig, TurnEngine, TurnInput, TurnReply};

const OWNER: Origin = Origin::Owner {
    channel: Channel::Text,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn listing(slug: &str, display: &str, words: &[&str]) -> AppListing {
    (
        app(slug),
        display.into(),
        words.iter().map(|w| (*w).into()).collect(),
        false,
    )
}

fn apps() -> Vec<AppListing> {
    vec![
        listing(
            "adobe-photoshop-2026",
            "Adobe Photoshop 2026",
            &["Adobe Photoshop 2026", "Photoshop"],
        ),
        listing("discord", "Discord", &["Discord"]),
    ]
}

fn desktop() -> FakeDesktop {
    let d = FakeDesktop::new();
    for a in ["notepad", "adobe-photoshop-2026", "discord"] {
        d.install(app(a), LaunchScript::OpensWindowAfter { polls: 1 });
    }
    d
}

fn engine(d: FakeDesktop) -> Engine {
    TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    e.handle(
        TurnInput {
            text,
            origin: OWNER,
        },
        &CancelToken::new(),
    )
}

fn intent(r: &TurnReply) -> Option<&ActionKind> {
    r.events.iter().find_map(|e| match e {
        TurnEvent::Intent { kind, .. } => Some(kind),
        _ => None,
    })
}

#[test]
fn open_photoshop_replies_with_the_real_name() {
    let d = desktop();
    let mut e = engine(d);
    e.extend_apps(apps());
    let r = say(&mut e, "открой фотошоп");
    assert_eq!(
        intent(&r),
        Some(&ActionKind::OpenApp {
            app: app("adobe-photoshop-2026")
        })
    );
    assert!(r.text.contains("Adobe Photoshop 2026"), "{}", r.text);
    assert!(!r.needs_brain);
}

#[test]
fn close_discord_and_builtin_notepad_keep_working() {
    let d = desktop();
    d.add_window(app("discord"));
    d.add_window(app("notepad"));
    let mut e = engine(d);
    e.extend_apps(apps());
    let r = say(&mut e, "закрой дискорд");
    assert_eq!(
        intent(&r),
        Some(&ActionKind::CloseApp {
            app: app("discord")
        })
    );
    assert!(r.text.contains("Discord"), "{}", r.text);
    let r = say(&mut e, "закрой блокнот");
    assert_eq!(
        intent(&r),
        Some(&ActionKind::CloseApp {
            app: app("notepad")
        })
    );
    assert!(r.text.contains("Блокнот"), "{}", r.text);
}

#[test]
fn unknown_before_and_known_after_update_at_turn_boundary() {
    let mut e = engine(desktop());
    let (tx, rx) = mpsc::channel();
    let mut e2 = engine(desktop()).with_app_updates(rx);
    assert!(say(&mut e, "открой дискорд").needs_brain);
    assert!(say(&mut e2, "открой дискорд").needs_brain);
    tx.send(apps())
        .unwrap_or_else(|_| unreachable!("приёмник жив"));
    let r = say(&mut e2, "открой дискорд");
    assert!(!r.needs_brain, "{}", r.text);
    assert!(r.text.contains("Discord"), "{}", r.text);
}

#[test]
fn two_similar_programs_go_to_the_brain() {
    let mut e = engine(desktop());
    e.extend_apps([
        listing(
            "photoshop-2025",
            "Adobe Photoshop 2025",
            &["Adobe Photoshop 2025", "Photoshop"],
        ),
        listing(
            "photoshop-2026",
            "Adobe Photoshop 2026",
            &["Adobe Photoshop 2026", "Photoshop"],
        ),
    ]);
    assert!(say(&mut e, "открой фотошоп").needs_brain);
}

#[test]
fn the_first_phrase_waits_for_the_first_index_when_there_is_no_cache() {
    let (tx, rx) = mpsc::channel();
    let mut e = engine(desktop())
        .with_app_updates(rx)
        .with_apps_pending(true);
    // Индекс собирается в фоне: приходит позже первой фразы, но не позже ожидания.
    let sender = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = tx.send(apps());
    });
    let r = say(&mut e, "открой дискорд");
    assert!(!r.needs_brain, "{}", r.text);
    let _ = sender.join();
}
