//! Интеграция с поддельным CLI: тёплый процесс, порядок событий, итоги, убийство при Drop.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use alfred_claude::{BrainEvent, CliConfig, CliSession};

const T: Duration = Duration::from_secs(10);

fn fake(log: &std::path::Path) -> CliConfig {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_claude.sh");
    let mut perm = std::fs::metadata(&script).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&script, perm).unwrap();
    CliConfig {
        program: script,
        extra_args: vec!["--log".into(), log.to_string_lossy().into_owned()],
        ..CliConfig::default()
    }
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn warm_reuse_order_stats_and_kill_on_drop() {
    let dir = std::env::temp_dir().join(format!("alfred-claude-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("spawns.log");
    let _ = std::fs::remove_file(&log);

    let mut s = CliSession::spawn(&fake(&log)).unwrap();
    let pid = s.pid();
    assert!(
        matches!(s.recv_timeout(T).unwrap(), BrainEvent::Ready { ref session_id, .. } if session_id == "sess-1")
    );

    for n in 1..=2u64 {
        s.send("привет").unwrap();
        assert_eq!(
            s.recv_timeout(T).unwrap(),
            BrainEvent::Text(format!("reply {n}"))
        );
        assert!(
            matches!(s.recv_timeout(T).unwrap(), BrainEvent::ToolUse { ref name, .. } if name == "Bash")
        );
        let BrainEvent::Done(st) = s.recv_timeout(T).unwrap() else {
            panic!("ждали Done")
        };
        assert_eq!(st.duration_ms, n * 100);
        assert_eq!(
            (st.input_tokens, st.output_tokens, st.cache_read_tokens),
            (10, n, 7)
        );
        assert!(!st.is_error && st.error_kind.is_none());
    }

    s.interrupt().unwrap();
    assert!(
        s.recv_timeout(Duration::from_millis(200)).is_err(),
        "control_response не событие"
    );

    // Один запуск на два хода.
    let spawns = std::fs::read_to_string(&log).unwrap();
    assert_eq!(spawns.lines().count(), 1);
    assert!(alive(pid));

    drop(s);
    assert!(!alive(pid), "дочерний процесс должен быть убит при Drop");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_program_is_spawn_error() {
    let cfg = CliConfig {
        program: "/nonexistent/claude-xyz".into(),
        ..CliConfig::default()
    };
    assert!(matches!(
        CliSession::spawn(&cfg),
        Err(alfred_claude::BrainError::Spawn(_))
    ));
}
