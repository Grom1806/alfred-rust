//! Выученный пакет в ходе: фраза без модели, опасная команда спрашивает «да». Отдельный файл:
//! папка выученных пакетов общая на процесс.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use alfred_desktop::{Desktop, FakeDesktop};
use alfred_domain::{AppId, Channel, Origin};
use alfred_turn::{CancelToken, ManualClock, MemoryIntentLog, TurnConfig, TurnEngine, TurnInput};

#[test]
fn a_taught_destructive_command_needs_yes_and_no_model() {
    let dir = std::env::temp_dir().join(format!("alfred-turn-school-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    alfred_app_commands::install(&dir)
        .save(
            r#"{"app":"paint","commands":[{"id":"drop_file","phrases":["убери рисунок"],
                "steps":["key:ctrl+shift+l"],"menu":"Удалить файл"}]}"#,
        )
        .unwrap();
    let desk = FakeDesktop::new();
    let w = desk.add_window(AppId::new("paint").unwrap());
    desk.set_foreground(w);
    assert!(desk.foreground().unwrap().is_some());
    let mut engine = TurnEngine::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let reply = engine.handle(
        TurnInput {
            text: "убери рисунок",
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        },
        &CancelToken::new(),
    );
    assert!(!reply.needs_brain);
    assert!(reply.pending_consent.is_some(), "{}", reply.text);
    assert!(reply.text.contains("Скажите «да»"), "{}", reply.text);
    let _ = std::fs::remove_dir_all(&dir);
}
