//! Журнал на диске: сохранность намерений, обрыв строки, сжатие, восстановление, события.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::IntentLog;
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Origin, TurnEvent, TurnId,
};
use alfred_exec::{ExecConfig, Executor, ManualClock};
use alfred_journal::{COMPACT_THRESHOLD, EventLog, FileIntentLog};
use serde::Deserialize;

static N: AtomicU32 = AtomicU32::new(0);

/// Временная папка с уникальным именем; удаляется при выходе из теста.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "alfred-journal-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap()
}

fn req(id: u64) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind: ActionKind::OpenApp {
            app: app("notepad"),
        },
        origin: Origin::OWNER_VOICE,
    }
}

#[test]
fn begin_survives_reopen_as_pending() {
    let d = Dir::new();
    let p = d.file("intents.jsonl");
    FileIntentLog::open(&p).unwrap().begin(&req(1)).unwrap();
    let log = FileIntentLog::open(&p).unwrap();
    assert_eq!(log.pending(), vec![req(1)]);
    assert_eq!(log.torn(), 0);
}

#[test]
fn finished_is_not_pending() {
    let d = Dir::new();
    let p = d.file("intents.jsonl");
    let log = FileIntentLog::open(&p).unwrap();
    log.begin(&req(1)).unwrap();
    log.begin(&req(2)).unwrap();
    log.finish(ActionId::new(1), &ActionOutcome::Unknown);
    drop(log);
    let log = FileIntentLog::open(&p).unwrap();
    assert_eq!(log.pending(), vec![req(2)]);
    assert_eq!(log.errors().count, 0);
}

#[test]
fn torn_last_line_is_ignored_and_counted() {
    let d = Dir::new();
    let p = d.file("intents.jsonl");
    let log = FileIntentLog::open(&p).unwrap();
    log.begin(&req(1)).unwrap();
    drop(log);
    let mut text = fs::read_to_string(&p).unwrap();
    text.push_str("{\"t\":\"begin\",\"id\":2,\"tu");
    fs::write(&p, text).unwrap();
    let log = FileIntentLog::open(&p).unwrap();
    assert_eq!(log.pending(), vec![req(1)]);
    assert_eq!(log.torn(), 1);
    // Новая запись не склеивается с обрывком.
    log.begin(&req(3)).unwrap();
    drop(log);
    let log = FileIntentLog::open(&p).unwrap();
    assert_eq!(log.pending(), vec![req(1), req(3)]);
}

#[test]
fn compaction_keeps_only_pending_and_shrinks() {
    let d = Dir::new();
    let p = d.file("intents.jsonl");
    let log = FileIntentLog::open(&p).unwrap();
    let done = ActionOutcome::Unknown;
    let mut id = 1;
    while fs::metadata(&p).unwrap().len() <= COMPACT_THRESHOLD {
        log.begin(&req(id)).unwrap();
        log.finish(ActionId::new(id), &done);
        id += 1;
    }
    log.begin(&req(id)).unwrap();
    drop(log);
    let before = fs::metadata(&p).unwrap().len();
    let log = FileIntentLog::open(&p).unwrap();
    let after = fs::metadata(&p).unwrap().len();
    assert!(after < before / 100, "{after} < {before}");
    assert_eq!(log.pending(), vec![req(id)]);
    assert!(!d.file("intents.jsonl.tmp").exists());
    drop(log);
    assert_eq!(FileIntentLog::open(&p).unwrap().pending(), vec![req(id)]);
}

#[test]
fn recover_after_crash_reconciles_without_launch() {
    let d = Dir::new();
    let p = d.file("intents.jsonl");
    // «Сбой»: намерение записано, итога нет.
    FileIntentLog::open(&p).unwrap().begin(&req(1)).unwrap();

    let desktop = FakeDesktop::new();
    desktop.install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    let log = FileIntentLog::open(&p).unwrap();
    let ex = Executor::new(desktop, ManualClock::new(), log, ExecConfig::default());
    let recovered = ex.recover();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].1, ActionOutcome::Unknown);
    assert_eq!(ex.desktop().total_launches(), 0);
    assert_eq!(ex.log().pending(), [] as [alfred_domain::ActionRequest; 0]);
    drop(ex);
    // Итог записан: после перезапуска разбирать нечего.
    assert_eq!(
        FileIntentLog::open(&p).unwrap().pending(),
        [] as [alfred_domain::ActionRequest; 0]
    );
}

#[derive(Deserialize)]
struct Row {
    ms: u64,
    #[serde(flatten)]
    event: TurnEvent,
}

#[test]
fn event_lines_parse_back_with_monotonic_time() {
    let d = Dir::new();
    let p = d.file("events.jsonl");
    let events = [
        TurnEvent::Started {
            turn: TurnId::new(1),
            chars: 5,
        },
        TurnEvent::NotUnderstood {
            cause: alfred_domain::NotUnderstoodCause::PlanLine,
            word: Some("right_click".into()),
        },
        TurnEvent::Finished {
            turn: TurnId::new(1),
        },
    ];
    let mut log = EventLog::open(&p).unwrap();
    log.record_all(&events);
    // Finished сбросил буфер: файл читаем, пока журнал ещё жив.
    let rows: Vec<Row> = fs::read_to_string(&p)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(log.errors(), 0);
    drop(log);
    assert_eq!(rows.len(), 3);
    for (row, e) in rows.iter().zip(&events) {
        assert_eq!(&row.event, e);
    }
    assert!(rows.windows(2).all(|w| w[0].ms <= w[1].ms));
}

#[test]
fn old_journal_lines_still_parse_and_new_events_are_codes_only() {
    use alfred_domain::{BrainDownCode, NotUnderstoodCause};
    // Строка старого журнала: у `not_understood` нет причины.
    let old: Row = serde_json::from_str(r#"{"ms":5,"event":"not_understood"}"#).unwrap();
    assert_eq!(
        old.event,
        TurnEvent::NotUnderstood {
            cause: NotUnderstoodCause::Unknown,
            word: None,
        }
    );
    let d = Dir::new();
    let p = d.file("events.jsonl");
    let events = [
        TurnEvent::NotUnderstood {
            cause: NotUnderstoodCause::Empty,
            word: None,
        },
        TurnEvent::BrainDone {
            turn: TurnId::new(2),
            first_ms: Some(540),
            end_ms: None,
            finished: true,
        },
        TurnEvent::BrainDown {
            reason: BrainDownCode::Cut,
        },
    ];
    let mut log = EventLog::open(&p).unwrap();
    log.record_all(&events);
    drop(log);
    let text = fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#""cause":"empty"}"#), "{text}");
    assert!(
        text.contains(r#""event":"brain_done","turn":2,"first_ms":540,"finished":true"#),
        "{text}"
    );
    assert!(text.contains(r#""reason":"cut""#), "{text}");
    let rows: Vec<Row> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    for (row, e) in rows.iter().zip(&events) {
        assert_eq!(&row.event, e);
    }
}

#[test]
fn tokens_event_is_written_as_numbers_only() {
    let d = Dir::new();
    let p = d.file("events.jsonl");
    let tokens = TurnEvent::Tokens {
        turn: TurnId::new(3),
        input: 1,
        output: 2,
        cache_read: 3,
        cache_write: 4,
        brain_calls: 1,
        speculative: false,
    };
    let mut log = EventLog::open(&p).unwrap();
    log.record(&tokens);
    drop(log);
    let line = fs::read_to_string(&p).unwrap();
    let row: Row = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(row.event, tokens);
    assert!(line.contains(r#""event":"tokens""#), "{line}");
}

#[test]
fn event_log_flushes_on_drop() {
    let d = Dir::new();
    let p = d.file("events.jsonl");
    let mut log = EventLog::open(&p).unwrap();
    log.record(&TurnEvent::NotUnderstood {
        cause: alfred_domain::NotUnderstoodCause::Unknown,
        word: None,
    });
    drop(log);
    assert_eq!(fs::read_to_string(&p).unwrap().lines().count(), 1);
}

#[test]
fn owner_text_never_reaches_the_files() {
    use alfred_domain::Target;
    let d = Dir::new();
    let (ip, ep) = (d.file("intents.jsonl"), d.file("events.jsonl"));
    let kind = ActionKind::TypeText {
        text: Target::new("номер карты 4111 2222"),
    };
    let request = ActionRequest {
        kind: kind.clone(),
        ..req(7)
    };
    let log = FileIntentLog::open(&ip).unwrap();
    log.begin(&request).unwrap();
    drop(log);
    let mut events = EventLog::open(&ep).unwrap();
    events.record_all(&[
        TurnEvent::Intent {
            action: ActionId::new(7),
            kind,
            has_tail: false,
        },
        TurnEvent::Finished {
            turn: TurnId::new(1),
        },
    ]);
    for path in [&ip, &ep] {
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("type_text"), "{text}");
        assert!(!text.contains("4111") && !text.contains("карты"), "{text}");
    }
    // Намерение читается обратно: после сбоя остаётся «не завершено», без текста.
    let pending = FileIntentLog::open(&ip).unwrap().pending();
    assert_eq!(pending.len(), 1);
    assert!(matches!(
        &pending[0].kind,
        ActionKind::TypeText { text } if text.is_empty()
    ));
}
