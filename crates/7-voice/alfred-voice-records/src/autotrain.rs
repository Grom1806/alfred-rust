//! Расписание дообучения слуха: когда запускать отдельный тренер и что делать с его итогом.
//!
//! Запуск только если одновременно: размеченной речи не меньше 20 минут, с прошлого обучения
//! прибавилось не меньше 10, ПК простаивает 20 минут, хозяин не в полноэкранной игре и питание
//! от сети. Любое неизвестное считается «нельзя»: лучше не обучать, чем мешать работе.
//! Тренер запускается отдельным процессом с низким приоритетом; расписание лишь проверяет,
//! жив ли он и появился ли его итог, и не ждёт часами.
//!
//! Активную модель меняет только этот модуль и только в своём файле `voice-model.json` в папке
//! данных, когда ошибок стало меньше минимум на 5 % от прежнего. Чужие настройки не трогаются.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::store::Stats;

/// Меньше размеченных минут не обучаем.
pub const MIN_LABELED_MINUTES: f64 = 20.0;
/// Сколько новых минут должно прибавиться после прошлого обучения.
pub const MIN_NEW_MINUTES: f64 = 10.0;
/// Сколько секунд ПК должен простоять без ввода.
pub const IDLE_SECS: u64 = 20 * 60;
/// Наименьший относительный выигрыш по доле ошибок, чтобы сменить модель.
pub const MIN_GAIN: f64 = 0.05;
/// Тренер, который молчит дольше, считается упавшим.
const RUN_TIMEOUT_SECS: i64 = 24 * 3600;

const STATE_FILE: &str = "train-state.json";
const RESULT_FILE: &str = "result.json";
const TRAIN_DIR: &str = "train";
const LOG_FILE: &str = "train.log";
const ANNOUNCE_FILE: &str = "announce.txt";
/// Файл выбранной модели в папке данных (его читает запуск сервера слуха).
pub const ACTIVE_FILE: &str = "voice-model.json";
const PREV_FILE: &str = "voice-model.prev.json";

/// Что известно о машине. `None` — узнать не удалось, а значит нельзя.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Machine {
    /// Секунд без ввода (клавиатура, мышь).
    pub idle_secs: Option<u64>,
    /// Питание от сети.
    pub on_ac: Option<bool>,
    /// Впереди окно на весь экран (игра, видео).
    pub fullscreen: bool,
}

/// Замер машины; настоящий живёт в слое Windows, в проверках подставной.
pub trait MachineProbe: Send {
    /// Текущее состояние.
    fn machine(&mut self) -> Machine;
}

/// Что запускать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    /// Скрипт или программа тренера.
    pub trainer: PathBuf,
    /// Папка банка (откуда брать записи).
    pub bank_dir: PathBuf,
    /// Папка итогов тренера.
    pub out_dir: PathBuf,
    /// Номер запуска: тренер возвращает его в итоге, так итоги разных запусков не путаются.
    pub run_id: i64,
}

/// Запуск тренера отдельным процессом.
pub trait Launcher: Send {
    /// Запустить и сразу вернуться.
    fn launch(&mut self, spec: &LaunchSpec) -> std::io::Result<()>;
    /// Жив ли запущенный процесс; `None` — не знаем (например, после перезапуска Альфреда).
    fn running(&mut self) -> Option<bool>;
}

/// Почему сейчас не запускаем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Тренера нет.
    NoTrainer,
    /// Размеченной речи меньше 20 минут.
    NotEnoughData,
    /// С прошлого обучения не прибавилось 10 минут.
    NoNewData,
    /// Состояние машины неизвестно.
    Unknown,
    /// Хозяин за компьютером.
    UserActive,
    /// Полноэкранное окно.
    Fullscreen,
    /// Работа от батареи.
    OnBattery,
}

/// Чем кончился обучающий запуск.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// Модель лучше и подключена; число — на сколько процентов ошибок стало меньше.
    Switched(u32),
    /// Лучше не стало, прежняя модель осталась.
    NoGain,
    /// Стало лучше, но файл модели для сервера слуха не собрался (нет конвертера), модель прежняя.
    NotExported,
}

/// Итог одной проверки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    /// Не запускали.
    Waiting(Wait),
    /// Тренер запущен.
    Started,
    /// Тренер ещё работает.
    Running,
    /// Тренер закончил.
    Finished(Finish),
    /// Тренер не запустился, упал или молчит слишком долго.
    Failed,
}

/// Отметки между запусками, на диске: переживает перезапуск.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
struct State {
    /// Минут размеченной речи на момент прошлого обучения.
    trained_minutes: f64,
    /// Идёт запуск с этим номером.
    running_since: Option<i64>,
    /// Минут размеченной речи, когда запуск начался.
    started_minutes: f64,
}

/// Итог тренера (`train/result.json`).
#[derive(Debug, Deserialize)]
struct TrainResult {
    run_id: i64,
    ok: bool,
    wer_before: Option<f64>,
    wer_after: Option<f64>,
    model: Option<String>,
}

/// Расписание дообучения.
pub struct AutoTrain<M: MachineProbe, L: Launcher> {
    data_dir: PathBuf,
    bank_dir: PathBuf,
    trainer: Option<PathBuf>,
    machine: M,
    launcher: L,
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

/// Выигрыш по доле ошибок относительно прежнего значения; `None`, если сравнивать нечего.
fn gain(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b.is_finite() && a.is_finite() && b > 0.0).then(|| (b - a) / b)
}

impl<M: MachineProbe, L: Launcher> AutoTrain<M, L> {
    /// Расписание для папки данных `data_dir`; банк лежит в `bank_dir`.
    pub fn new(
        data_dir: &Path,
        bank_dir: &Path,
        trainer: Option<PathBuf>,
        machine: M,
        launcher: L,
    ) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
            bank_dir: bank_dir.to_owned(),
            trainer,
            machine,
            launcher,
        }
    }

    fn state(&self) -> State {
        fs::read_to_string(self.bank_dir.join(STATE_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save_state(&self, s: &State) {
        if let Ok(t) = serde_json::to_string(s) {
            let _ = write_atomic(&self.bank_dir.join(STATE_FILE), &t);
        }
    }

    /// Строка в журнал обучения: только числа и слова-коды, текстов хозяина нет.
    fn log(&self, now: i64, what: &str) {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.bank_dir.join(LOG_FILE))
        {
            let _ = writeln!(f, "{now} {what}");
        }
    }

    fn announce(&self, phrase: &str) {
        let _ = write_atomic(&self.bank_dir.join(ANNOUNCE_FILE), phrase);
    }

    /// Можно ли запускать при таких данных и такой машине.
    fn gate(&mut self, minutes: f64, trained: f64) -> Option<Wait> {
        if self.trainer.is_none() {
            return Some(Wait::NoTrainer);
        }
        if minutes < MIN_LABELED_MINUTES {
            return Some(Wait::NotEnoughData);
        }
        if minutes - trained < MIN_NEW_MINUTES {
            return Some(Wait::NoNewData);
        }
        let m = self.machine.machine();
        let (Some(idle), Some(ac)) = (m.idle_secs, m.on_ac) else {
            return Some(Wait::Unknown);
        };
        if idle < IDLE_SECS {
            Some(Wait::UserActive)
        } else if m.fullscreen {
            Some(Wait::Fullscreen)
        } else if ac {
            None
        } else {
            Some(Wait::OnBattery)
        }
    }

    /// Одна проверка; `now` — секунды Unix. Зовётся из повторяющегося дела раз в полчаса.
    pub fn tick(&mut self, now: i64, stats: &Stats) -> Tick {
        let mut st = self.state();
        if let Some(run) = st.running_since {
            return self.check_running(now, run, st);
        }
        let minutes = stats.labeled_minutes();
        if let Some(w) = self.gate(minutes, st.trained_minutes) {
            return Tick::Waiting(w);
        }
        let Some(trainer) = self.trainer.clone() else {
            return Tick::Waiting(Wait::NoTrainer);
        };
        let spec = LaunchSpec {
            trainer,
            bank_dir: self.bank_dir.clone(),
            out_dir: self.bank_dir.join(TRAIN_DIR),
            run_id: now,
        };
        // Старый итог не должен сойти за новый.
        let _ = fs::remove_file(spec.out_dir.join(RESULT_FILE));
        if fs::create_dir_all(&spec.out_dir).is_err() || self.launcher.launch(&spec).is_err() {
            self.log(now, "launch_failed");
            return Tick::Failed;
        }
        st.running_since = Some(now);
        st.started_minutes = minutes;
        self.save_state(&st);
        self.log(now, "started");
        Tick::Started
    }

    fn check_running(&mut self, now: i64, run: i64, st: State) -> Tick {
        let path = self.bank_dir.join(TRAIN_DIR).join(RESULT_FILE);
        let result = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<TrainResult>(&t).ok())
            .filter(|r| r.run_id == run);
        if let Some(r) = result {
            return self.finish(now, st, &r);
        }
        let dead = self.launcher.running() == Some(false) || now - run > RUN_TIMEOUT_SECS;
        if !dead {
            return Tick::Running;
        }
        self.end_run(now, st, "failed", "Дообучение слуха не получилось.");
        Tick::Failed
    }

    /// Закрыть запуск: следующий ждёт ещё 10 новых минут, а не повторяется сразу.
    fn end_run(&self, now: i64, st: State, code: &str, phrase: &str) {
        self.save_state(&State {
            trained_minutes: st.started_minutes,
            running_since: None,
            started_minutes: st.started_minutes,
        });
        self.log(now, code);
        self.announce(phrase);
    }

    fn finish(&self, now: i64, st: State, r: &TrainResult) -> Tick {
        let g = gain(r.wer_before, r.wer_after).filter(|g| *g >= MIN_GAIN);
        let model = r.model.as_deref().filter(|m| Path::new(m).is_file());
        match (r.ok, g, model) {
            (true, Some(g), Some(model)) => {
                self.activate(now, model, r);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let pct = (g * 100.0).round() as u32;
                self.end_run(
                    now,
                    st,
                    &format!("switched gain={pct}%"),
                    &format!("Слух дообучен: ошибок стало меньше на {pct} процентов."),
                );
                Tick::Finished(Finish::Switched(pct))
            }
            (true, Some(_), None) => {
                self.end_run(
                    now,
                    st,
                    "not_exported",
                    "Дообучение дало улучшение, но модель собрать не удалось: оставил прежнюю.",
                );
                Tick::Finished(Finish::NotExported)
            }
            (true, ..) => {
                self.end_run(
                    now,
                    st,
                    "no_gain",
                    "Дообучение закончилось, лучше не стало: оставил прежнюю модель.",
                );
                Tick::Finished(Finish::NoGain)
            }
            (false, ..) => {
                self.end_run(now, st, "failed", "Дообучение слуха не получилось.");
                Tick::Failed
            }
        }
    }

    /// Записать выбранную модель в свой файл; прежний выбор остаётся рядом как `.prev`.
    fn activate(&self, now: i64, model: &str, r: &TrainResult) {
        let active = self.data_dir.join(ACTIVE_FILE);
        if active.is_file() {
            let _ = fs::copy(&active, self.data_dir.join(PREV_FILE));
        }
        let body = serde_json::json!({
            "model": model,
            "ts": now,
            "wer_before": r.wer_before,
            "wer_after": r.wer_after,
        });
        let _ = write_atomic(&active, &body.to_string());
    }
}

/// Фраза-итог для хозяина: читается один раз и стирается.
#[must_use]
pub fn take_announcement(bank_dir: &Path) -> Option<String> {
    let path = bank_dir.join(ANNOUNCE_FILE);
    let text = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// Модель, выбранная последним удачным дообучением (`voice-model.json` в папке данных).
/// Её читает запуск сервера слуха: путь к файлу ggml для `whisper-server -m`.
#[must_use]
pub fn active_model(data_dir: &Path) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Active {
        model: String,
    }
    let text = fs::read_to_string(data_dir.join(ACTIVE_FILE)).ok()?;
    let a: Active = serde_json::from_str(&text).ok()?;
    let p = PathBuf::from(a.model);
    p.is_file().then_some(p)
}

/// Где искать тренера: путь из `ALFRED_VOICE_TRAINER`, затем `tools/voice-train/train.py`
/// рядом с программой (и на уровень выше). Рабочую папку не смотрим: подложенный в Загрузки или
/// клонированный репозиторий файл иначе выполнился бы как код.
#[must_use]
pub fn find_trainer(env: Option<&str>, exe_dir: Option<&Path>) -> Option<PathBuf> {
    const REL: &str = "tools/voice-train/train.py";
    if let Some(p) = env.map(str::trim).filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(e) = exe_dir {
        roots.push(e.to_owned());
        roots.extend(e.parent().map(Path::to_owned));
    }
    roots.into_iter().map(|r| r.join(REL)).find(|p| p.is_file())
}

/// Команда запуска: `.py` идёт через интерпретатор, остальное запускается как есть.
#[must_use]
pub fn command_line(spec: &LaunchSpec, python: &str) -> (String, Vec<String>) {
    let args = [
        "--bank".to_owned(),
        spec.bank_dir.display().to_string(),
        "--out".to_owned(),
        spec.out_dir.display().to_string(),
        "--run-id".to_owned(),
        spec.run_id.to_string(),
    ];
    if spec.trainer.extension().is_some_and(|e| e == "py") {
        let mut v = vec![spec.trainer.display().to_string()];
        v.extend(args);
        (python.to_owned(), v)
    } else {
        (spec.trainer.display().to_string(), args.to_vec())
    }
}

/// Настоящий запуск процесса с низким приоритетом; вывод тренера уходит в `train/trainer.log`.
#[derive(Debug, Default)]
pub struct ProcLauncher {
    child: Option<Child>,
    python: String,
}

impl ProcLauncher {
    /// Запуск через указанный интерпретатор (по умолчанию `python` из PATH). Путь всегда
    /// абсолютный; не найден - пустая строка, и запуск откажет.
    #[must_use]
    pub fn new(python: Option<&str>) -> Self {
        Self {
            child: None,
            python: resolve_python(python, std::env::var_os("PATH").as_deref()),
        }
    }
}

/// Абсолютный путь интерпретатора: заданный абсолютный как есть, иначе поиск по абсолютным
/// папкам PATH (относительные и текущая папка пропускаются). Не нашли - пустая строка.
#[must_use]
pub fn resolve_python(given: Option<&str>, path: Option<&std::ffi::OsStr>) -> String {
    let name = given
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("python");
    let p = Path::new(name);
    if p.is_absolute() {
        return if p.is_file() {
            name.to_owned()
        } else {
            String::new()
        };
    }
    if p.components().count() != 1 {
        return String::new();
    }
    let exts: &[&str] = if cfg!(windows) { &["", ".exe"] } else { &[""] };
    let Some(path) = path else {
        return String::new();
    };
    for dir in std::env::split_paths(path).filter(|d| d.is_absolute()) {
        for ext in exts {
            let cand = dir.join(format!("{name}{ext}"));
            if cand.is_file() {
                return cand.display().to_string();
            }
        }
    }
    String::new()
}

impl Launcher for ProcLauncher {
    fn launch(&mut self, spec: &LaunchSpec) -> std::io::Result<()> {
        if self.python.is_empty() && spec.trainer.extension().is_some_and(|e| e == "py") {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "интерпретатор python не найден",
            ));
        }
        let (program, args) = command_line(spec, &self.python);
        let log = File::create(spec.out_dir.join("trainer.log"))?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        alfred_env::scrub_all_secrets(&mut cmd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // IDLE_PRIORITY_CLASS | CREATE_NO_WINDOW: тренер не мешает работе и не мигает окном.
            cmd.creation_flags(0x0000_0040 | 0x0800_0000);
        }
        self.child = Some(cmd.spawn()?);
        Ok(())
    }

    fn running(&mut self) -> Option<bool> {
        let child = self.child.as_mut()?;
        match child.try_wait() {
            Ok(None) => Some(true),
            Ok(Some(_)) => Some(false),
            Err(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
