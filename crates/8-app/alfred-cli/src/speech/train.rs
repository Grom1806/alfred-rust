//! Дообучение слуха по голосу хозяина: повторяющееся дело раз в полчаса спрашивает расписание
//! (`alfred_voice_records::autotrain`), хватает ли размеченной речи, простаивает ли ПК, нет ли игры
//! и есть ли питание от сети. Если да, запускается отдельный тренер с низким приоритетом.
//!
//! Тренер ищется так: `ALFRED_VOICE_TRAINER`, затем `tools/voice-train/train.py` рядом с
//! программой. Интерпретатор для `.py` берётся из `ALFRED_PYTHON`, иначе `python`.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use alfred_tasks::{NewTask, Schedule, StepResult, SystemWall, WallClock as _};
use alfred_voice_records::Bank;
use alfred_voice_records::autotrain::{
    AutoTrain, Machine, MachineProbe, ProcLauncher, find_trainer,
};

use crate::commands::tasks::{HOOK_LINE, Hook, Tasks};

/// Название дела в списке задач.
const TASK_TITLE: &str = "voice-train";
/// Как часто проверять условия, секунд: покой почти бесплатный, тяжёлого здесь нет.
const PERIOD_SECS: u64 = 30 * 60;

/// Замер настоящей машины. Вне Windows ничего не известно, и обучение не запускается.
struct SystemProbe;

impl MachineProbe for SystemProbe {
    fn machine(&mut self) -> Machine {
        #[cfg(windows)]
        {
            let s = alfred_windows::machine_state();
            Machine {
                idle_secs: s.idle_secs,
                on_ac: s.on_ac,
                fullscreen: s.fullscreen,
            }
        }
        #[cfg(not(windows))]
        {
            Machine::default()
        }
    }
}

/// Шаг `voice-train`: одна проверка расписания. Сам шаг всегда удачен: тренер падает сам по себе,
/// его итог попадает в `train.log` банка и в фразу хозяину.
pub(crate) fn hook(bank: Arc<Bank>, data_dir: &Path) -> Hook {
    let env = std::env::var("ALFRED_VOICE_TRAINER").ok();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_owned));
    let trainer = find_trainer(env.as_deref(), exe_dir.as_deref());
    let python = std::env::var("ALFRED_PYTHON").ok();
    let auto = Mutex::new(AutoTrain::new(
        data_dir,
        bank.dir(),
        trainer,
        SystemProbe,
        ProcLauncher::new(python.as_deref()),
    ));
    Arc::new(move || {
        let stats = bank.stats();
        let now = SystemWall.now();
        auto.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tick(now, &stats);
        StepResult::Done(0)
    })
}

/// Поставить повторяющееся дело, если его ещё нет (переживает перезапуск вместе с делами).
pub(crate) fn ensure_task(tasks: &Tasks) {
    let runner = tasks.runner();
    let exists = runner
        .tasks()
        .iter()
        .any(|t| t.title.as_str() == TASK_TITLE && !t.is_terminal());
    if exists {
        return;
    }
    let every = Schedule::Every {
        secs: PERIOD_SECS,
        from: SystemWall.now(),
    };
    let _ = runner.add(NewTask::new(TASK_TITLE, Some(every)).step(HOOK_LINE, true));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tasks::{Deliver, StepFactory, new_link, start_with};
    use crate::setup::desktop::CliDesktop;
    use crate::setup::log::CliLog;
    use alfred_turn::{MemoryIntentLog, SystemClock, TurnConfig, TurnEngine};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn make() -> StepFactory {
        Box::new(|| {
            TurnEngine::new(
                CliDesktop::fake(),
                SystemClock::new(),
                CliLog::Memory(MemoryIntentLog::new()),
                TurnConfig::default(),
            )
        })
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-vtrain-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn recurring_task_is_added_once_and_runs_the_hook() {
        let dir = tmp("task");
        let deliver: Deliver = Arc::new(|_| {});
        let calls = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&calls);
        let hook: Hook = Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
            StepResult::Done(0)
        });
        let tasks = start_with(&dir, &deliver, &new_link(), make(), Some(hook)).unwrap();
        ensure_task(&tasks);
        ensure_task(&tasks);
        assert_eq!(tasks.runner().tasks().len(), 1, "второй раз не добавляется");
        // Первый срок наступает сразу: шаг доходит до крючка.
        let end = Instant::now() + Duration::from_secs(8);
        while calls.load(Ordering::SeqCst) == 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(calls.load(Ordering::SeqCst) >= 1);
        drop(tasks);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hook_without_trainer_does_nothing_and_succeeds() {
        let dir = tmp("hook");
        let bank = Arc::new(
            Bank::open(
                &dir.join("voicebank"),
                alfred_voice_records::Caps::default(),
            )
            .unwrap(),
        );
        // Тренера рядом с тестовым бинарём нет: расписание отвечает «нет тренера».
        let h = hook(Arc::clone(&bank), &dir);
        assert_eq!(h(), StepResult::Done(0));
        drop((h, bank));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
