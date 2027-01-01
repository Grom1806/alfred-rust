//! Мозг заранее: поддельный CLI с журналом stdin, поддельный стол.
#![cfg(all(unix, feature = "brain"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use alfred_claude::{CliConfig, CliSession};
use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{AppId, Origin};
use alfred_turn::{
    BrainChunks, CancelToken, Decision, ManualClock, MemoryIntentLog, Speculator, TurnConfig,
    TurnEngine,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn notepad() -> AppId {
    AppId::new("notepad").unwrap()
}

fn engine() -> Engine {
    let desktop = FakeDesktop::new();
    desktop.install(notepad(), LaunchScript::OpensWindowAfter { polls: 1 });
    TurnEngine::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

/// Сессия с журналом stdin во временном каталоге теста.
fn session(dir: &Path) -> (CliSession, PathBuf) {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_spec_claude.sh");
    let log = dir.join("stdin.log");
    let mut perm = std::fs::metadata(&fixture).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&fixture, perm).unwrap();
    let s = CliSession::spawn(&CliConfig {
        program: fixture,
        extra_args: vec![log.display().to_string()],
        include_partial: true,
        ..CliConfig::default()
    })
    .unwrap();
    (s, log)
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-spec-{name}-{}", std::process::id()));
    // Номер процесса мог повториться: журнал прошлого запуска сбил бы счёт.
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn log_lines(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn wait_lines(log: &Path, n: usize) -> Vec<String> {
    for _ in 0..200 {
        let l = log_lines(log);
        if l.len() >= n {
            return l;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    log_lines(log)
}

const OWNER: Origin = Origin::OWNER_VOICE;

#[test]
fn identical_final_reuses_buffer_and_executes_once_after_final() {
    let dir = tmp("same");
    let (mut brain, log) = session(&dir);
    let mut eng = engine();
    let mut spec = Speculator::new(&TurnConfig::default());
    let cancel = CancelToken::new();

    assert!(
        spec.on_stable_partial("альфа бета гамма", OWNER, &mut brain)
            .unwrap()
    );
    // Пока финала нет, ничего не исполняется, сколько бы ни пришло от мозга.
    std::thread::sleep(std::time::Duration::from_millis(200));
    spec.poll(&mut brain);
    assert_eq!(eng.executor().desktop().launches(&notepad()), 0);

    let Decision::Reuse(buffered) = spec.on_final("Альфа бета  гамма.", &mut brain)
    else {
        unreachable!("ждали Reuse");
    };
    assert_eq!(eng.executor().desktop().launches(&notepad()), 0);
    let mut chunks = BrainChunks::with_buffered(&mut brain, &cancel, buffered);
    let reply = eng.run_plan(&mut chunks, false, &cancel);
    assert!(reply.text.contains("Блокнот"), "{}", reply.text);
    assert_eq!(eng.executor().desktop().launches(&notepad()), 1);
    assert_eq!(wait_lines(&log, 1).len(), 1, "ровно одна отправка мозгу");
    assert_eq!(spec.stats().wasted, 0);
}

#[test]
fn different_final_interrupts_and_only_final_plan_runs() {
    let dir = tmp("diff");
    let (mut brain, log) = session(&dir);
    let mut eng = engine();
    let mut spec = Speculator::new(&TurnConfig::default());
    let cancel = CancelToken::new();

    assert!(
        spec.on_stable_partial("долго думай над этим", OWNER, &mut brain)
            .unwrap()
    );
    assert!(matches!(
        spec.on_final("совсем другая альфа фраза", &mut brain),
        Decision::Fresh
    ));
    assert_eq!(eng.executor().desktop().launches(&notepad()), 0);
    brain.send("совсем другая альфа фраза").unwrap();
    let mut chunks = BrainChunks::new(&mut brain, &cancel);
    let reply = eng.run_plan(&mut chunks, false, &cancel);
    assert!(reply.text.contains("Блокнот"), "{}", reply.text);
    assert_eq!(eng.executor().desktop().launches(&notepad()), 1);

    let lines = wait_lines(&log, 3);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("долго"));
    assert!(lines[1].contains("interrupt"));
    assert!(lines[2].contains("совсем другая"));
    assert_eq!(spec.stats().wasted, 1);
}

#[test]
fn parseable_short_foreign_or_disabled_are_not_speculated() {
    let dir = tmp("none");
    let (mut brain, log) = session(&dir);
    let mut spec = Speculator::new(&TurnConfig::default());
    assert!(
        !spec
            .on_stable_partial("открой блокнот", OWNER, &mut brain)
            .unwrap()
    );
    assert!(
        !spec
            .on_stable_partial("открой пожалуйста блокнот", OWNER, &mut brain)
            .unwrap()
    );
    assert!(
        !spec
            .on_stable_partial("два слова", OWNER, &mut brain)
            .unwrap()
    );
    assert!(
        !spec
            .on_stable_partial("альфа бета гамма", Origin::Foreign, &mut brain)
            .unwrap()
    );
    assert!(
        !spec
            .on_stable_partial(
                "альфа бета гамма",
                Origin::Model {
                    foreign_seen: false
                },
                &mut brain
            )
            .unwrap()
    );
    let mut off = Speculator::new(&TurnConfig {
        speculate: false,
        ..TurnConfig::default()
    });
    assert!(
        !off.on_stable_partial("альфа бета гамма", OWNER, &mut brain)
            .unwrap()
    );
    assert!(!spec.is_running());
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(log_lines(&log).len(), 0);
    assert_eq!(spec.stats().total, 0);
}

#[test]
fn auto_disables_when_too_many_wasted() {
    let dir = tmp("auto");
    let (mut brain, _log) = session(&dir);
    let mut spec = Speculator::new(&TurnConfig::default());
    for i in 0..10 {
        assert!(
            spec.on_stable_partial("альфа бета гамма", OWNER, &mut brain)
                .unwrap(),
            "попытка {i}"
        );
        assert!(matches!(
            spec.on_final("совсем иное дело", &mut brain),
            Decision::Fresh
        ));
    }
    let st = spec.stats();
    assert_eq!((st.total, st.wasted), (10, 10));
    assert!(st.disabled);
    assert!(
        !spec
            .on_stable_partial("альфа бета гамма", OWNER, &mut brain)
            .unwrap()
    );
}
