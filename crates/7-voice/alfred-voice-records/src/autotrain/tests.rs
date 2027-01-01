//! Тесты расписания дообучения.

use super::*;
use crate::store::tests::tmp;
use std::sync::{Arc, Mutex};

struct Fixed(Machine);
impl MachineProbe for Fixed {
    fn machine(&mut self) -> Machine {
        self.0
    }
}

#[derive(Clone, Default)]
struct Fake {
    launched: Arc<Mutex<Vec<LaunchSpec>>>,
    alive: Arc<Mutex<Option<bool>>>,
    fail: bool,
}
impl Launcher for Fake {
    fn launch(&mut self, spec: &LaunchSpec) -> std::io::Result<()> {
        if self.fail {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        self.launched.lock().unwrap().push(spec.clone());
        Ok(())
    }
    fn running(&mut self) -> Option<bool> {
        *self.alive.lock().unwrap()
    }
}

const FREE: Machine = Machine {
    idle_secs: Some(IDLE_SECS),
    on_ac: Some(true),
    fullscreen: false,
};

fn stats(minutes: u64) -> Stats {
    Stats {
        labeled: 10,
        unlabeled: 0,
        labeled_ms: minutes * 60_000,
        bytes: 0,
    }
}

fn setup(tag: &str, m: Machine, fake: Fake) -> (AutoTrain<Fixed, Fake>, PathBuf, PathBuf) {
    let data = tmp(tag);
    let bank = data.join("voicebank");
    fs::create_dir_all(&bank).unwrap();
    let t = AutoTrain::new(
        &data,
        &bank,
        Some(PathBuf::from("train.py")),
        Fixed(m),
        fake,
    );
    (t, data, bank)
}

#[test]
fn waits_for_data_then_for_new_data() {
    let (mut t, data, _) = setup("at-data", FREE, Fake::default());
    assert_eq!(t.tick(1, &stats(19)), Tick::Waiting(Wait::NotEnoughData));
    assert_eq!(t.tick(2, &stats(20)), Tick::Started);
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn every_machine_condition_blocks_and_unknown_blocks_too() {
    let cases = [
        (
            Machine {
                idle_secs: Some(IDLE_SECS - 1),
                ..FREE
            },
            Wait::UserActive,
        ),
        (
            Machine {
                fullscreen: true,
                ..FREE
            },
            Wait::Fullscreen,
        ),
        (
            Machine {
                on_ac: Some(false),
                ..FREE
            },
            Wait::OnBattery,
        ),
        (
            Machine {
                on_ac: None,
                ..FREE
            },
            Wait::Unknown,
        ),
        (
            Machine {
                idle_secs: None,
                ..FREE
            },
            Wait::Unknown,
        ),
    ];
    for (i, (m, why)) in cases.into_iter().enumerate() {
        let fake = Fake::default();
        let (mut t, data, _) = setup(&format!("at-gate{i}"), m, fake.clone());
        assert_eq!(t.tick(1, &stats(60)), Tick::Waiting(why));
        assert!(fake.launched.lock().unwrap().is_empty());
        fs::remove_dir_all(&data).unwrap();
    }
}

#[test]
fn missing_trainer_waits() {
    let data = tmp("at-notrainer");
    let mut t = AutoTrain::new(&data, &data, None, Fixed(FREE), Fake::default());
    assert_eq!(t.tick(1, &stats(60)), Tick::Waiting(Wait::NoTrainer));
}

#[test]
fn improvement_switches_model_and_announces_once() {
    let fake = Fake::default();
    let (mut t, data, bank) = setup("at-win", FREE, fake.clone());
    assert_eq!(t.tick(100, &stats(30)), Tick::Started);
    assert_eq!(
        t.tick(200, &stats(31)),
        Tick::Running,
        "второй не запускаем"
    );
    assert_eq!(fake.launched.lock().unwrap().len(), 1);
    let spec = fake.launched.lock().unwrap()[0].clone();
    assert_eq!(spec.run_id, 100);
    let model = spec.out_dir.join("ggml.bin");
    fs::write(&model, b"m").unwrap();
    fs::write(
        spec.out_dir.join(RESULT_FILE),
        format!(
            r#"{{"run_id":100,"ok":true,"wer_before":0.50,"wer_after":0.40,"model":{:?}}}"#,
            model.display().to_string()
        ),
    )
    .unwrap();
    assert_eq!(
        t.tick(300, &stats(31)),
        Tick::Finished(Finish::Switched(20))
    );
    let active = fs::read_to_string(data.join(ACTIVE_FILE)).unwrap();
    assert!(active.contains("ggml.bin") && active.contains("\"wer_after\":0.4"));
    let said = take_announcement(&bank).unwrap();
    assert!(said.contains("20 процентов"), "{said}");
    assert_eq!(take_announcement(&bank), None, "читается один раз");
    assert!(
        fs::read_to_string(bank.join(LOG_FILE))
            .unwrap()
            .contains("switched")
    );
    // Новых данных мало: следующий запуск ждёт.
    assert_eq!(t.tick(400, &stats(35)), Tick::Waiting(Wait::NoNewData));
    assert_eq!(t.tick(500, &stats(41)), Tick::Started);
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn gain_below_five_percent_keeps_old_model() {
    let fake = Fake::default();
    let (mut t, data, bank) = setup("at-nogain", FREE, fake.clone());
    t.tick(10, &stats(30));
    let spec = fake.launched.lock().unwrap()[0].clone();
    let model = spec.out_dir.join("ggml.bin");
    fs::write(&model, b"m").unwrap();
    // 0.40 -> 0.385: выигрыш 3,75 %.
    fs::write(
        spec.out_dir.join(RESULT_FILE),
        format!(
            r#"{{"run_id":10,"ok":true,"wer_before":0.40,"wer_after":0.385,"model":{:?}}}"#,
            model.display().to_string()
        ),
    )
    .unwrap();
    assert_eq!(t.tick(20, &stats(30)), Tick::Finished(Finish::NoGain));
    assert!(!data.join(ACTIVE_FILE).exists());
    assert!(take_announcement(&bank).unwrap().contains("лучше не стало"));
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn active_model_is_read_only_while_the_file_exists() {
    let d = tmp("at-active");
    fs::create_dir_all(&d).unwrap();
    assert_eq!(active_model(&d), None);
    let m = d.join("m.bin");
    fs::write(&m, b"x").unwrap();
    fs::write(
        d.join(ACTIVE_FILE),
        format!("{{\"model\":{:?}}}", m.display().to_string()),
    )
    .unwrap();
    assert_eq!(active_model(&d), Some(m.clone()));
    fs::remove_file(&m).unwrap();
    assert_eq!(active_model(&d), None);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn better_but_without_model_file_is_reported_honestly() {
    let fake = Fake::default();
    let (mut t, data, bank) = setup("at-noexport", FREE, fake.clone());
    t.tick(10, &stats(30));
    let spec = fake.launched.lock().unwrap()[0].clone();
    fs::write(
        spec.out_dir.join(RESULT_FILE),
        r#"{"run_id":10,"ok":true,"wer_before":0.5,"wer_after":0.2,"model":null}"#,
    )
    .unwrap();
    assert_eq!(t.tick(20, &stats(30)), Tick::Finished(Finish::NotExported));
    assert!(!data.join(ACTIVE_FILE).exists());
    assert!(
        take_announcement(&bank)
            .unwrap()
            .contains("собрать не удалось")
    );
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn previous_choice_is_kept_aside_when_switching() {
    let fake = Fake::default();
    let (mut t, data, _) = setup("at-prev", FREE, fake.clone());
    fs::write(data.join(ACTIVE_FILE), r#"{"model":"old.bin"}"#).unwrap();
    t.tick(10, &stats(30));
    let spec = fake.launched.lock().unwrap()[0].clone();
    let model = spec.out_dir.join("n.bin");
    fs::write(&model, b"m").unwrap();
    fs::write(
        spec.out_dir.join(RESULT_FILE),
        format!(
            r#"{{"run_id":10,"ok":true,"wer_before":0.5,"wer_after":0.2,"model":{:?}}}"#,
            model.display().to_string()
        ),
    )
    .unwrap();
    t.tick(20, &stats(30));
    assert!(
        fs::read_to_string(data.join(PREV_FILE))
            .unwrap()
            .contains("old.bin")
    );
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn stale_result_of_another_run_is_ignored_and_dead_trainer_fails_once() {
    let fake = Fake::default();
    let (mut t, data, bank) = setup("at-dead", FREE, fake.clone());
    t.tick(100, &stats(30));
    let spec = fake.launched.lock().unwrap()[0].clone();
    fs::write(
        spec.out_dir.join(RESULT_FILE),
        r#"{"run_id":7,"ok":true,"wer_before":0.5,"wer_after":0.1,"model":"x"}"#,
    )
    .unwrap();
    assert_eq!(t.tick(110, &stats(30)), Tick::Running);
    *fake.alive.lock().unwrap() = Some(false);
    assert_eq!(t.tick(120, &stats(30)), Tick::Failed);
    assert!(take_announcement(&bank).unwrap().contains("не получилось"));
    assert!(!data.join(ACTIVE_FILE).exists());
    // Без новых данных повтор не начнётся.
    assert_eq!(t.tick(130, &stats(30)), Tick::Waiting(Wait::NoNewData));
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn silent_trainer_times_out_after_a_day() {
    let (mut t, data, _) = setup("at-timeout", FREE, Fake::default());
    t.tick(100, &stats(30));
    assert_eq!(t.tick(100 + RUN_TIMEOUT_SECS, &stats(30)), Tick::Running);
    assert_eq!(t.tick(101 + RUN_TIMEOUT_SECS, &stats(30)), Tick::Failed);
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn launch_error_is_a_failed_tick_without_marking_running() {
    let fake = Fake {
        fail: true,
        ..Fake::default()
    };
    let (mut t, data, bank) = setup("at-launchfail", FREE, fake);
    assert_eq!(t.tick(1, &stats(30)), Tick::Failed);
    assert!(!bank.join(STATE_FILE).exists());
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn state_survives_restart() {
    let fake = Fake::default();
    let (mut t, data, bank) = setup("at-restart", FREE, fake.clone());
    t.tick(100, &stats(30));
    let mut again = AutoTrain::new(
        &data,
        &bank,
        Some("train.py".into()),
        Fixed(FREE),
        Fake::default(),
    );
    assert_eq!(again.tick(150, &stats(30)), Tick::Running);
    fs::remove_dir_all(&data).unwrap();
}

#[test]
fn trainer_lookup_prefers_env_then_tools_dir() {
    let d = tmp("at-find");
    let tools = d.join("tools/voice-train");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("train.py"), b"#").unwrap();
    let custom = d.join("my.exe");
    fs::write(&custom, b"x").unwrap();
    assert_eq!(
        find_trainer(Some(custom.to_str().unwrap()), None),
        Some(custom.clone())
    );
    assert_eq!(
        find_trainer(Some("/нет/такого"), Some(&d)),
        None,
        "заданный путь не подменяется"
    );
    assert_eq!(find_trainer(None, Some(&d)), Some(tools.join("train.py")));
    assert_eq!(
        find_trainer(None, Some(&d.join("bin"))),
        Some(tools.join("train.py"))
    );
    assert_eq!(find_trainer(None, None), None, "cwd не просматривается");
    assert_eq!(find_trainer(None, None), None);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn command_line_uses_python_for_scripts_only() {
    let spec = LaunchSpec {
        trainer: PathBuf::from("a/train.py"),
        bank_dir: PathBuf::from("b"),
        out_dir: PathBuf::from("o"),
        run_id: 5,
    };
    let (p, a) = command_line(&spec, "python");
    assert_eq!(p, "python");
    assert_eq!(a[0], "a/train.py");
    assert_eq!(&a[a.len() - 2..], ["--run-id", "5"]);
    let exe = LaunchSpec {
        trainer: PathBuf::from("trainer.exe"),
        ..spec
    };
    let (p, a) = command_line(&exe, "python");
    assert_eq!(p, "trainer.exe");
    assert_eq!(a[0], "--bank");
}
