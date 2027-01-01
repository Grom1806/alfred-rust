//! Запись шагов: личное не пишется, место ограничено, проигрыш замечает расхождение.

#![allow(clippy::unwrap_used)]

use super::*;

fn dir() -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "alfred-trace-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&d).unwrap();
    d
}

fn input(seen: &str, private: bool) -> Input<'_> {
    Input {
        seen,
        said: "press Bold",
        did: "press Bold",
        kind: "press",
        took_ms: 120,
        ok: Some(true),
        private,
    }
}

fn only_file(d: &Path) -> PathBuf {
    fs::read_dir(d).unwrap().flatten().next().unwrap().path()
}

#[test]
fn texts_are_written_only_in_full_mode_and_never_from_a_private_window() {
    for (level, private, texts) in [
        (Level::Counts, false, false),
        (Level::Full, true, false),
        (Level::Full, false, true),
    ] {
        let d = dir();
        let mut r = Recorder::open(&d, level, Limits::default(), 100)
            .unwrap()
            .unwrap();
        r.note(&input("пароль hunter2", private)).unwrap();
        let raw = fs::read_to_string(only_file(&d)).unwrap();
        assert_eq!(raw.contains("hunter2"), texts, "{level:?} {private}");
        assert!(raw.contains("\"did_kind\":\"press\""));
    }
    assert!(
        Recorder::open(&dir(), Level::Off, Limits::default(), 1)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_run_stops_at_its_limit_and_old_or_excess_files_are_swept() {
    let d = dir();
    let tight = Limits {
        run_bytes: 400,
        ..Limits::default()
    };
    let mut r = Recorder::open(&d, Level::Counts, tight, 100)
        .unwrap()
        .unwrap();
    for _ in 0..50 {
        r.note(&input("x", false)).unwrap();
    }
    assert!(fs::metadata(only_file(&d)).unwrap().len() <= 400);
    // Своё и чужое: стираются только trace-*.jsonl, и только старые.
    fs::write(d.join("trace-1-9.jsonl"), "old").unwrap();
    fs::write(d.join("notes.txt"), "mine").unwrap();
    Recorder::open(&d, Level::Counts, Limits::default(), 100 + 8 * 24 * 3600).unwrap();
    assert!(!d.join("trace-1-9.jsonl").exists() && d.join("notes.txt").exists());
    // Лишнее по месту: самые старые уходят первыми.
    let d = dir();
    for t in [10_u64, 20, 30] {
        fs::write(d.join(format!("trace-{t}-1.jsonl")), vec![b'x'; 100]).unwrap();
    }
    sweep(
        &d,
        Limits {
            dir_bytes: 150,
            ..Limits::default()
        },
        40,
    )
    .unwrap();
    assert!(!d.join("trace-10-1.jsonl").exists() && !d.join("trace-20-1.jsonl").exists());
    assert!(d.join("trace-30-1.jsonl").exists());
}

#[test]
fn replay_returns_recorded_steps_and_names_the_first_divergence() {
    let d = dir();
    let mut r = Recorder::open(&d, Level::Full, Limits::default(), 5)
        .unwrap()
        .unwrap();
    r.note(&input("screen one", false)).unwrap();
    r.note(&input("screen two", false)).unwrap();
    let steps = load(&only_file(&d)).unwrap();
    let mut p = Replayer::new(steps.clone());
    assert_eq!(
        p.answer("screen one").unwrap().unwrap().said.as_deref(),
        Some("press Bold")
    );
    let bad = p.answer("screen TWO").unwrap_err();
    assert_eq!((bad.n, bad.expected), (1, digest("screen two")));
    // Дошли до конца записи: больше шагов нет.
    let mut p = Replayer::new(steps);
    p.answer("screen one").unwrap();
    p.answer("screen two").unwrap();
    assert_eq!(p.answer("anything").unwrap(), None);
}

#[test]
fn private_steps_leave_no_hash_and_a_broken_line_ends_the_replay() {
    let d = dir();
    let mut r = Recorder::open(&d, Level::Counts, Limits::default(), 7)
        .unwrap()
        .unwrap();
    r.note(&input("secret screen", true)).unwrap();
    r.note(&input("ok screen", false)).unwrap();
    let path = only_file(&d);
    let steps = load(&path).unwrap();
    assert_eq!(
        (steps[0].seen_hash, steps[0].seen_len, steps[0].private),
        (0, 0, true)
    );
    // Личный шаг при проигрыше не сверяется; обычный сверяется.
    let mut p = Replayer::new(steps);
    assert!(p.answer("whatever").unwrap().is_some());
    assert!(p.answer("other screen").is_err());
    // Испорченная вторая строка: читается только первая.
    let mut raw = fs::read_to_string(&path).unwrap();
    raw =
        raw.lines().next().unwrap().to_owned() + "\n{broken\n" + raw.lines().nth(1).unwrap() + "\n";
    fs::write(&path, raw).unwrap();
    assert_eq!(load(&path).unwrap().len(), 1);
}
