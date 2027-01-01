//! Только нужные проверки: защита от ложных тревог, доказательства, устойчивость к отказам и главный путь осмотра.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use std::time::{Duration, Instant};

use crate::error::RunError;
use crate::model::{Area, Remedy, Severity};
use crate::process::encode;
use crate::runner::Runner;
use crate::watch::{Dedup, Feed, parse_line, run};
use crate::{scan, text};

/// Подставной PowerShell: ответ выбирается по характерному слову скрипта.
struct Fake(Vec<(&'static str, Result<&'static str, ()>)>);

impl Runner for Fake {
    fn run(&self, script: &str) -> Result<String, RunError> {
        for (key, answer) in &self.0 {
            if script.contains(key) {
                return answer.map(str::to_owned).map_err(|()| RunError::Timeout);
            }
        }
        Err(RunError::Unavailable)
    }
}

const CLEAN: &[(&str, Result<&str, ()>)] = &[
    ("Get-WinEvent", Ok("[]")),
    (
        "MSFT_MpComputerStatus",
        Ok(r#"{"st":{"svc":true,"av":true,"rt":true,"sig":1},"threats":[],"other":[]}"#),
    ),
    (
        "Win32_LogicalDisk",
        Ok(
            r#"{"vols":[{"id":"C:","size":500000000000,"free":300000000000}],"phys":[{"name":"X","health":0}]}"#,
        ),
    ),
    ("RebootPending", Ok(r#"{"cbs":false,"wu":false,"up":2}"#)),
    ("Win32_StartupCommand", Ok("[]")),
    (
        "Audiosrv",
        Ok(r#"{"svc":"Running","dev":[{"name":"Realtek","status":"OK","code":0}]}"#),
    ),
];

fn with(key: &'static str, answer: Result<&'static str, ()>) -> Fake {
    let mut v: Vec<_> = CLEAN.to_vec();
    v.retain(|(k, _)| *k != key);
    v.push((key, answer));
    Fake(v)
}

#[test]
fn clean_pc_has_no_findings_and_all_areas_checked() {
    let r = scan(&Fake(CLEAN.to_vec()));
    assert!(r.findings.is_empty(), "{:?}", r.findings);
    assert_eq!(r.checked.len(), Area::ALL.len());
    assert!(r.skipped.is_empty());
}

#[test]
fn one_probe_failing_skips_only_its_area() {
    let r = scan(&with("Win32_LogicalDisk", Err(())));
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(r.skipped[0].area, Area::Disk);
    assert!(r.checked.contains(&Area::Defender));
    // Текст отказа без вывода пробы.
    assert!(!r.skipped[0].reason.contains('{'));
}

#[test]
fn single_object_instead_of_array_is_accepted() {
    // PowerShell печатает объект без скобок, когда он один.
    let one = r#"{"p":"disk","i":7,"l":2,"h":3,"a":"x"}"#;
    let r = scan(&with("Get-WinEvent", Ok(one)));
    assert!(r.skipped.is_empty());
}

#[test]
fn foreign_events_never_become_evidence() {
    // Kernel-General 11/15 и чужой 1000: ложные тревоги, из-за которых правило и появилось.
    let rows = r#"[{"p":"Microsoft-Windows-Kernel-General","i":11,"l":2,"h":1,"a":""},
        {"p":"SomeVendor","i":1000,"l":2,"h":1,"a":"app"},
        {"p":"disk","i":7,"l":4,"h":1,"a":""}]"#;
    let r = scan(&with("Get-WinEvent", Ok(rows)));
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

#[test]
fn disk_errors_are_crit_only_when_the_disk_itself_confirms() {
    let rows = r#"[{"p":"disk","i":7,"l":2,"h":1,"a":""},{"p":"disk","i":7,"l":2,"h":2,"a":""},{"p":"disk","i":11,"l":2,"h":3,"a":""}]"#;
    let healthy = scan(&with("Get-WinEvent", Ok(rows)));
    let f = healthy
        .findings
        .iter()
        .find(|f| f.id == "events.disk_io")
        .unwrap();
    assert_eq!(f.severity, Severity::Warn);

    let bad = r#"{"vols":[],"phys":[{"name":"Samsung","health":2}]}"#;
    let mut fake = with("Get-WinEvent", Ok(rows));
    fake.0.retain(|(k, _)| *k != "Win32_LogicalDisk");
    fake.0.push(("Win32_LogicalDisk", Ok(bad)));
    let r = scan(&fake);
    let f = r
        .findings
        .iter()
        .find(|f| f.id == "events.disk_io")
        .unwrap();
    assert_eq!(f.severity, Severity::Crit);
    assert!(!f.evidence.is_empty());
    assert!(r.findings.iter().any(|f| f.id == "disk.unhealthy"));
    // Самые важные находки идут первыми.
    assert_eq!(r.worst(), Some(Severity::Crit));
    assert_eq!(r.findings[0].severity, Severity::Crit);
}

#[test]
fn repeated_crashes_group_by_app_and_single_old_one_is_silent() {
    let rows = r#"[{"p":"Application Error","i":1000,"l":2,"h":5,"a":"Game.exe"},
        {"p":"Application Error","i":1000,"l":2,"h":30,"a":"game.EXE"},
        {"p":"Application Error","i":1000,"l":2,"h":60,"a":"GAME.exe"},
        {"p":"Application Error","i":1000,"l":2,"h":100,"a":"old.exe"}]"#;
    let r = scan(&with("Get-WinEvent", Ok(rows)));
    let crash: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.area == Area::Crashes)
        .collect();
    assert_eq!(crash.len(), 1, "{crash:?}");
    assert_eq!(crash[0].severity, Severity::Warn);
    assert!(crash[0].title.contains("game.exe"));
}

#[test]
fn defender_history_is_silent_but_fresh_active_threat_is_crit() {
    let hist = r#"{"st":{"svc":true,"av":true,"rt":true,"sig":0},"threats":[{"n":"Old","act":false,"h":400}],"other":[]}"#;
    assert!(
        scan(&with("MSFT_MpComputerStatus", Ok(hist)))
            .findings
            .is_empty()
    );

    let live = r#"{"st":{"svc":true,"av":true,"rt":true,"sig":0},"threats":[{"n":"Evil","act":true,"h":2}],"other":[]}"#;
    let r = scan(&with("MSFT_MpComputerStatus", Ok(live)));
    assert_eq!(r.findings[0].id, "defender.active_threat");
    assert_eq!(r.findings[0].severity, Severity::Crit);
}

#[test]
fn defender_off_is_crit_only_without_other_antivirus() {
    let off_alone = r#"{"st":{"svc":true,"av":true,"rt":false,"sig":0},"threats":[],"other":[]}"#;
    let r = scan(&with("MSFT_MpComputerStatus", Ok(off_alone)));
    assert_eq!(r.findings[0].severity, Severity::Crit);

    let passive =
        r#"{"st":{"svc":true,"av":false,"rt":false,"sig":0},"threats":[],"other":["Kaspersky"]}"#;
    assert!(
        scan(&with("MSFT_MpComputerStatus", Ok(passive)))
            .findings
            .is_empty()
    );

    // Центр безопасности не прочитан: подтверждения нет, поэтому только «внимание».
    let unknown = r#"{"st":{"svc":true,"av":true,"rt":false,"sig":0},"threats":[],"other":null}"#;
    let r = scan(&with("MSFT_MpComputerStatus", Ok(unknown)));
    assert_eq!(r.findings[0].severity, Severity::Warn);
}

#[test]
fn nothing_in_the_report_changes_defender_settings() {
    let off = r#"{"st":{"svc":true,"av":true,"rt":false,"sig":0},"threats":[],"other":[]}"#;
    let r = scan(&with("MSFT_MpComputerStatus", Ok(off)));
    // Единственная починка — открыть страницу, решение остаётся за хозяином.
    assert!(matches!(
        r.findings[0].remedy,
        Some(Remedy::OpenSettings(_))
    ));
    let report = text(&r);
    assert!(report.contains("сам я её не трогаю"));
}

#[test]
fn low_disk_space_and_pending_reboot_and_odd_startup() {
    let disk = r#"{"vols":[{"id":"C:","size":500000000000,"free":10000000000}],"phys":[]}"#;
    let reboot = r#"{"cbs":true,"wu":false,"up":9}"#;
    let start = r#"[{"name":"x","cmd":"C:\\Users\\a\\AppData\\Local\\Temp\\x.exe"}]"#;
    let mut fake = Fake(CLEAN.to_vec());
    for (k, v) in [
        ("Win32_LogicalDisk", disk),
        ("RebootPending", reboot),
        ("Win32_StartupCommand", start),
    ] {
        fake.0.retain(|(key, _)| *key != k);
        fake.0.push((k, Ok(v)));
    }
    let r = scan(&fake);
    let ids: Vec<_> = r.findings.iter().map(|f| f.id).collect();
    assert!(ids.contains(&"disk.low_space"), "{ids:?}");
    assert!(ids.contains(&"reboot.pending"));
    assert!(ids.contains(&"startup.odd_place"));
    assert!(r.findings.iter().all(|f| !f.evidence.is_empty()));
}

#[test]
fn watcher_accepts_whitelisted_events_only() {
    let hit =
        parse_line(r#"{"p":"Service Control Manager","i":7034,"l":2,"a":"Spooler"}"#).unwrap();
    assert!(hit.title.contains("Spooler"));
    assert!(
        parse_line(r#"{"p":"Microsoft-Windows-Kernel-General","i":11,"l":2,"a":""}"#).is_none()
    );
    assert!(parse_line(r#"{"p":"disk","i":7,"l":4,"a":""}"#).is_none());
    assert!(parse_line("мусор").is_none());
    let bad =
        parse_line(r#"{"p":"Microsoft-Windows-Windows Defender","i":1119,"l":2,"a":""}"#).unwrap();
    assert_eq!(bad.severity, Severity::Crit);
}

#[test]
fn watcher_suppresses_repeats_inside_window() {
    let t0 = Instant::now();
    let mut d = Dedup::new(Duration::from_secs(600));
    assert!(d.admit("k", t0));
    assert!(!d.admit("k", t0 + Duration::from_secs(5)));
    assert!(d.admit("other", t0 + Duration::from_secs(5)));
    assert!(d.admit("k", t0 + Duration::from_secs(601)));
}

#[test]
fn watcher_run_filters_stream() {
    struct Lines(std::vec::IntoIter<&'static str>);
    impl Feed for Lines {
        fn next_line(&mut self) -> Option<String> {
            self.0.next().map(str::to_owned)
        }
    }
    let line = r#"{"p":"Display","i":4101,"l":3,"a":""}"#;
    let mut feed = Lines(vec![line, "x", line].into_iter());
    let mut got = Vec::new();
    run(&mut feed, &mut Dedup::default(), |a| got.push(a));
    assert_eq!(got.len(), 1);
}

#[test]
fn scripts_are_fixed_text_without_stray_quotes() {
    // Имена поставщиков вставляются в скрипт в одинарных кавычках: внутри них кавычек быть не должно.
    for r in crate::rules::RULES {
        assert!(
            !r.provider.contains(['\'', '"', '$', '`']),
            "{}",
            r.provider
        );
    }
    assert!(crate::watch::watch_script_for_tests().contains("EventLogWatcher"));
}

#[test]
fn encoded_command_matches_known_vector() {
    // «A» в UTF-16LE: 41 00 → QQA=
    assert_eq!(encode("A"), "QQA=");
    assert_eq!(encode("AB"), "QQBCAA==");
}

#[test]
fn identical_broken_audio_devices_make_one_finding_with_a_count() {
    let two = r#"{"svc":"Running","dev":[{"name":"VB Cable","status":"Error","code":10},{"name":"VB Cable","status":"Error","code":10}]}"#;
    let r = scan(&with("Audiosrv", Ok(two)));
    let audio: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.area == Area::Audio)
        .collect();
    assert_eq!(audio.len(), 1, "{audio:?}");
    assert!(audio[0].evidence[0].detail.contains("устройств: 2"));
}

#[test]
fn the_event_query_filters_by_provider_before_the_row_limit() {
    let script = crate::probe::scripts::events(7);
    assert!(script.contains("ProviderName=@('"), "{script}");
}
