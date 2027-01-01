//! План от тёплого мозга: поддельный CLI → `BrainChunks` → `run_plan` на поддельном столе.
#![cfg(all(unix, feature = "brain"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use alfred_claude::{CliConfig, CliSession};
use alfred_desktop::{Desktop, FakeDesktop, LaunchScript};
use alfred_domain::{AppId, TurnEvent};
use alfred_turn::{
    BrainChunks, BrainOutcome, CancelToken, ManualClock, MemoryIntentLog, TurnConfig, TurnEngine,
    attach_tokens,
};

fn session() -> CliSession {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_plan_claude.sh");
    let mut perm = std::fs::metadata(&script).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&script, perm).unwrap();
    CliSession::spawn(&CliConfig {
        program: script,
        include_partial: true,
        ..CliConfig::default()
    })
    .unwrap()
}

#[test]
fn brain_plan_streams_into_run_plan_and_session_stays_warm() {
    let notepad = AppId::new("notepad").unwrap();
    let desktop = FakeDesktop::new();
    desktop.install(notepad.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let mut engine = TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let mut brain = session();
    let cancel = CancelToken::new();

    for turn in 0..2 {
        brain.send("сделай что-нибудь").unwrap();
        let mut chunks = BrainChunks::new(&mut brain, &cancel);
        let mut reply = engine.run_plan(&mut chunks, false, &cancel);
        // План остановился на `done` раньше `Done` мозга: хвост дочитывается.
        let end = chunks.finish();
        assert!(
            matches!(end, BrainOutcome::Finished(s) if !s.is_error),
            "{end:?}"
        );
        let BrainOutcome::Finished(stats) = end else {
            unreachable!("проверено выше");
        };
        attach_tokens(&mut reply.events, &stats, false);
        // Токены ложатся перед завершающими событиями хода и берут номер хода плана.
        let at = reply
            .events
            .iter()
            .position(|e| matches!(e, TurnEvent::Tokens { .. }))
            .expect("событие токенов");
        assert!(matches!(
            reply.events[at],
            TurnEvent::Tokens {
                input: 1,
                output: 1,
                cache_read: 7,
                cache_write: 3,
                brain_calls: 1,
                speculative: false,
                ..
            }
        ));
        assert!(matches!(
            reply.events.last(),
            Some(TurnEvent::Finished { .. })
        ));
        assert!(reply.text.contains("Готово"), "{}", reply.text);
        if turn == 0 {
            assert!(reply.text.contains("Открыл Блокнот"), "{}", reply.text);
            let front = engine.executor().desktop().find_app(&notepad).unwrap()[0];
            engine.executor().desktop().set_foreground(front);
        } else {
            assert!(reply.text.contains("уже открыт"), "{}", reply.text);
        }
        assert!(reply.pending_consent.is_none());
    }
    assert_eq!(engine.executor().desktop().launches(&notepad), 1);
}
