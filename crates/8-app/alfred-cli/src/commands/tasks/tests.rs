//! Тесты долгих дел: напоминания, строки плана, ожидания и выключение.

use super::*;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;
use alfred_domain::{ProtectionLevel, SystemOp};
use alfred_tasks::{
    NewTask, StepExecutor, StepResult, SystemWall, TaskId, TaskState, WallClock, reminder,
};
use alfred_turn::{CancelToken, MemoryIntentLog, SystemClock, TurnConfig, TurnEngine};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-tasks-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn setup(tag: &str, protection: ProtectionLevel) -> (Tasks, Receiver<String>, std::path::PathBuf) {
    let dir = tmp(tag);
    let (tx, rx) = channel::<String>();
    let deliver: Deliver = Arc::new(move |t| {
        let _ = tx.send(t.to_owned());
    });
    let make: StepFactory = Box::new(move || {
        TurnEngine::new(
            CliDesktop::fake(),
            SystemClock::new(),
            CliLog::Memory(MemoryIntentLog::new()),
            TurnConfig {
                protection,
                ..TurnConfig::default()
            },
        )
    });
    let tasks = start(&dir, &deliver, &new_link(), make).unwrap();
    (tasks, rx, dir)
}

fn wait_state(t: &Tasks, id: TaskId, want: impl Fn(&TaskState) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        if t.runner().task(id).is_some_and(|x| want(&x.state)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn due_reminder_is_delivered_as_text() {
    let (tasks, rx, dir) = setup("say", ProtectionLevel::Normal);
    assert_eq!(tasks.runner().tasks().len(), 0);
    let at = WallClock::now(&SystemWall);
    tasks.runner().add(reminder(at, "выпить воды")).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        "выпить воды"
    );
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Таймер звенит и один раз говорится, а обычное напоминание идёт туда, где его повторят.
#[test]
fn a_timer_rings_and_a_reminder_is_handed_over_to_be_repeated() {
    let dir = tmp("bell");
    let (tx, rx) = channel::<String>();
    let (remind_tx, reminded) = channel::<String>();
    let deliver: Deliver = Arc::new(move |t| {
        let _ = tx.send(t.to_owned());
    });
    let (link, bell) = (new_link(), bell::FakeBell::default());
    link.ringing(bell.clone());
    let make: StepFactory = Box::new(|| unreachable!("шагов плана нет"));
    let tasks = start(&dir, &deliver, &link, make)
        .unwrap()
        .reminding(Arc::new(move |t| {
            let _ = remind_tx.send(t.to_owned());
        }));
    let at = WallClock::now(&SystemWall);
    let wait = Duration::from_secs(5);
    tasks.runner().add(reminder(at, "выпить воды")).unwrap();
    assert_eq!(reminded.recv_timeout(wait).unwrap(), "выпить воды");
    assert_eq!(link.hush(), None);
    let timer = crate::hands::tasks::TIMER_TEXT;
    tasks.runner().add(reminder(at, timer)).unwrap();
    assert_eq!(rx.recv_timeout(wait).unwrap(), timer);
    assert_eq!(link.hush(), Some(format!("Timer {timer}")));
    assert!(reminded.try_recv().is_err() && rx.try_recv().is_err());
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn plan_steps_run_through_the_turn_engine_and_report() {
    let (tasks, rx, dir) = setup("plan", ProtectionLevel::Normal);
    let id = tasks
        .add_plan("проба", &["say раз", "open notepad", "say три"], None)
        .unwrap();
    assert!(wait_state(&tasks, id, |s| matches!(s, TaskState::Done)));
    let said: Vec<String> = rx.try_iter().collect();
    assert_eq!(said.first().map(String::as_str), Some("раз"));
    assert!(said.iter().any(|t| t.contains("Блокнот")), "{said:?}");
    assert_eq!(said.last().map(String::as_str), Some("три"));
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn step_that_the_engine_cannot_do_fails_the_task_not_the_process() {
    let (tasks, _rx, dir) = setup("fail", ProtectionLevel::Normal);
    // Руки в мир не подключены, но фраза понятна: итог «не удалось».
    let id = tasks.add_plan("сайт", &["site youtube"], None).unwrap();
    assert!(wait_state(&tasks, id, |s| matches!(
        s,
        TaskState::Failed(_)
    )));
    let id = tasks.add_plan("мусор", &["explode now"], None).unwrap();
    assert!(wait_state(&tasks, id, |s| matches!(
        s,
        TaskState::Failed(_)
    )));
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn step_needing_consent_is_not_run_at_night() {
    let (tasks, _rx, dir) = setup("consent", ProtectionLevel::Careful);
    let id = tasks.add_plan("факт", &["remember тест"], None).unwrap();
    assert!(wait_state(&tasks, id, |s| matches!(
        s,
        TaskState::Failed(_)
    )));
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn offset_prefers_valid_env_then_system() {
    assert_eq!(pick_offset(Some("180"), 0), 180);
    assert_eq!(pick_offset(Some(" -300 "), 3600), -300);
    assert_eq!(pick_offset(Some("99999"), 3600), 60);
    assert_eq!(pick_offset(Some("мусор"), -7200), -120);
    assert_eq!(pick_offset(None, 10_800), 180);
    assert_eq!(pick_offset(None, 0), 0);
}

/// Глаза, которым показывают окна Блокнота.
#[derive(Default)]
struct Eyes(Mutex<Vec<(u64, u32)>>);

impl Senses for Eyes {
    fn windows(&self, _app: &alfred_domain::AppId) -> Option<Vec<(u64, u32)>> {
        Some(self.0.lock().unwrap().clone())
    }
    fn shown(&self, _window: u64) -> bool {
        false
    }
    fn downloads(&self) -> Option<Vec<crate::waits::FileSeen>> {
        Some(Vec::new())
    }
    fn installed(&self) -> Option<Vec<crate::waits::ProgramSeen>> {
        Some(Vec::new())
    }
    fn listen(
        &self,
        _signs: &crate::waits::Signs,
        _poke: crate::waits::Poke,
    ) -> Option<Box<dyn Send>> {
        None
    }
}

#[test]
fn a_wait_survives_a_restart_is_listed_and_does_what_was_asked() {
    use alfred_domain::{ActionKind, WaitOp, WaitPick};
    use alfred_exec::TaskHands as _;
    let plan = |text: &str| {
        let parsed = alfred_intent::Parser::default().parse(text).unwrap();
        let ActionKind::Wait { op } = parsed.kind else {
            panic!("не ожидание: {text}")
        };
        let WaitOp::Start(plan) = *op else {
            panic!("не просьба ждать: {text}")
        };
        plan
    };
    let dir = tmp("wait");
    let (tx, rx) = channel::<String>();
    let deliver: Deliver = Arc::new(move |t| {
        let _ = tx.send(t.to_owned());
    });
    let make = || -> StepFactory {
        Box::new(|| {
            TurnEngine::new(
                CliDesktop::fake(),
                SystemClock::new(),
                CliLog::Memory(MemoryIntentLog::new()),
                TurnConfig::default(),
            )
        })
    };
    let eyes = Arc::new(Eyes::default());
    *eyes.0.lock().unwrap() = vec![(7, 70)];
    let run = || {
        let senses = || Some(Arc::clone(&eyes) as Arc<dyn Senses>);
        let link = new_link();
        let hands = crate::hands::tasks::TaskAdapter::new(Arc::clone(&link)).with_senses(senses());
        let tasks = start(&dir, &deliver, &link, make())
            .unwrap()
            .watching(senses());
        (tasks, hands)
    };
    let (tasks, hands) = run();
    hands
        .wait(&plan("когда закроется блокнот, открой калькулятор"))
        .unwrap();
    hands.wait(&plan("скажи, когда скачается файл")).unwrap();
    assert_eq!(hands.waits().unwrap().len(), 2);
    assert_eq!(hands.cancel_waits(&WaitPick::Download).unwrap().len(), 1);
    drop(tasks);

    // Программу закрыли, пока Альфреда не было.
    eyes.0.lock().unwrap().clear();
    let (tasks, hands) = run();
    let said = rx.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(said.contains("Калькулятор"), "{said}");
    assert!(hands.waits().unwrap().is_empty());
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_planned_shutdown_asks_once_warns_and_is_called_off_or_missed() {
    use alfred_domain::{ActionKind, WaitOp, WaitPick};
    use alfred_exec::{FakeSystem, TaskHands as _};
    let kind = alfred_intent::Parser::default()
        .parse("через 11 секунд выключи компьютер")
        .unwrap()
        .kind;
    assert!(kind.always_asks());
    let ActionKind::Wait { op } = kind else {
        panic!("не ожидание")
    };
    let WaitOp::Start(plan) = *op else {
        panic!("не постановка")
    };
    let dir = tmp("power");
    let (tx, rx) = channel::<String>();
    let deliver: Deliver = Arc::new(move |t| {
        let _ = tx.send(t.to_owned());
    });
    let link = new_link();
    let hands = crate::hands::tasks::TaskAdapter::new(Arc::clone(&link));
    let system = Arc::new(FakeSystem::new());
    let tasks = start(
        &dir,
        &deliver,
        &link,
        Box::new(|| unreachable!("без движка")),
    )
    .unwrap()
    .with_system(Arc::clone(&system) as Arc<dyn alfred_exec::SystemHands>);
    let said = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let gone = || {
        let end = Instant::now() + Duration::from_secs(5);
        while !hands.waits().unwrap().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    // До предупреждения «стоп» не трогает назначенное, «не выключай» снимает.
    let mut later = plan.clone();
    later.until = alfred_domain::WaitUntil::After { secs: 3600 };
    hands.wait(&later).unwrap();
    assert!(hands.cancel_waits(&WaitPick::PowerNow).unwrap().is_empty());
    assert_eq!(hands.cancel_waits(&WaitPick::Power).unwrap().len(), 1);
    // Сняли словом «стоп», пока идёт предупреждение.
    hands.wait(&plan).unwrap();
    assert!(said().contains("«стоп»"));
    assert_eq!(hands.cancel_waits(&WaitPick::PowerNow).unwrap().len(), 1);
    gone();
    // Загрузка закончилась, пока Альфреда не было: сам не решает.
    let step = format!("{POWER}shutdown 0 60 download:all:1");
    let task = NewTask::new("выключить", None).step(&step, false);
    tasks.runner().add(task).unwrap();
    assert!(said().contains("скажите «выключи компьютер»"));
    // Срок прошёл без Альфреда.
    let past = WallClock::now(&SystemWall) - 600;
    let step = format!("{POWER}shutdown {past} 60");
    let task = NewTask::new("выключить", None).step(&step, false);
    tasks.runner().add(task).unwrap();
    assert!(said().contains("пропустил"));
    assert_eq!(system.ops(), []);
    // Не снимали.
    hands.wait(&plan).unwrap();
    assert!(said().contains("«стоп»"));
    gone();
    assert_eq!(system.ops(), [SystemOp::Shutdown]);
    drop(tasks);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Руки, которым «стоп» приходит, пока они начинают отсчёт.
struct Racing {
    cancel: CancelToken,
    counting: std::sync::atomic::AtomicBool,
}

impl alfred_exec::SystemHands for Racing {
    fn run(&self, _op: SystemOp) -> Result<(), alfred_exec::HandsError> {
        self.cancel.cancel();
        assert!(!self.call_off());
        self.counting
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn call_off(&self) -> bool {
        self.counting
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }
    fn facts(&self) -> Option<String> {
        None
    }
    fn load(&self) -> Option<alfred_domain::LoadReport> {
        None
    }
}

#[test]
fn a_stop_at_the_very_last_moment_still_calls_the_shutdown_off() {
    use alfred_exec::SystemHands as _;
    let cancel = CancelToken::new();
    let racing = Arc::new(Racing {
        cancel: cancel.clone(),
        counting: std::sync::atomic::AtomicBool::new(false),
    });
    let system = System::default();
    let _ = system.set(Arc::clone(&racing) as Arc<dyn alfred_exec::SystemHands>);
    let deliver: Deliver = Arc::new(|_| {});
    let steps = Steps {
        ring: Bells::default(),
        remind: Remind::default(),
        hook: None,
        deliver,
        make: Box::new(|| unreachable!("без движка")),
        engine: Mutex::new(None),
        found: Found::default(),
        system,
        report: Report::default(),
    };
    assert_eq!(
        steps.execute(&format!("{POWER}shutdown 0 10"), &cancel),
        StepResult::Failed(1)
    );
    assert!(!racing.call_off());
}

/// Дело с повтором видно в расписании, переживает перезапуск, а опоздав, называется пропущенным.
#[test]
fn a_daily_deed_is_listed_kept_missed_honestly_and_called_off() {
    use alfred_domain::{RemindDay, Target, WaitPlan, WaitThen, WaitUntil};
    use alfred_exec::{ComingKind, ReminderOff, TaskHands as _};
    let (tasks, _, dir) = setup("daily", ProtectionLevel::Normal);
    let link = new_link();
    let _ = link.set(Arc::downgrade(tasks.runner()));
    let hands = crate::hands::tasks::TaskAdapter::new(link);
    let daily = |minute, deed: &str| WaitPlan {
        until: WaitUntil::Day {
            minute,
            day: RemindDay::Every(RemindDay::ALL),
        },
        say: None,
        then: Some(WaitThen::Ask(Target::new(deed))),
    };
    hands.wait(&daily(480, "открой телеграм")).unwrap();
    hands.wait(&daily(1290, "закрой хром")).unwrap();
    let day = RemindDay::Every(RemindDay::WORKDAYS);
    hands.remind_at(540, false, day, "таблетки").unwrap();
    // «Не жди ничего» расписание не трогает.
    let none = hands.cancel_waits(&alfred_domain::WaitPick::All).unwrap();
    assert_eq!(none.len(), 0);
    drop(hands);
    drop(tasks);

    let deliver: Deliver = Arc::new(|_| {});
    let link = new_link();
    let hands = crate::hands::tasks::TaskAdapter::new(Arc::clone(&link));
    let again = start(&dir, &deliver, &link, Box::new(|| unreachable!())).unwrap();
    let mut listed = hands.agenda().unwrap();
    listed.sort();
    assert_eq!(
        listed.join("; "),
        "каждый день в 21:30 «закрой хром»; каждый день в 8:00 «открой телеграм»; \
         по будням в 9:00 напомнить «таблетки»"
    );
    // На листе те же три, но только вид и срок.
    let mut kinds: Vec<_> = hands.wait_rows(true).iter().map(|r| r.kind).collect();
    kinds.sort_by_key(|k| *k == ComingKind::Reminder);
    assert_eq!(
        kinds,
        [ComingKind::Deed, ComingKind::Deed, ComingKind::Reminder]
    );
    let off = |about: &str, all| hands.cancel_planned(about, all).unwrap();
    assert!(matches!(off("", false), ReminderOff::Which(all) if all.len() == 3));
    assert!(matches!(off("телеграм", false), ReminderOff::Gone(_)));
    hands.take_undo().unwrap()().unwrap();
    assert!(matches!(off("в 8", false), ReminderOff::Gone(_)));
    assert!(matches!(off("", true), ReminderOff::Gone(_)));
    assert_eq!(hands.agenda().unwrap().len(), 0);
    drop(again);
    std::fs::remove_dir_all(&dir).unwrap();

    // Срок прошёл без Альфреда: дело не делается, напоминание говорится с честным часом.
    let late = alfred_tasks::Due {
        at: WallClock::now(&SystemWall) - 3600,
        late: 3600,
        missed: 2,
    };
    let (tx, said) = channel::<String>();
    let steps = Steps {
        ring: Bells::default(),
        remind: Remind::default(),
        hook: None,
        deliver: Arc::new(move |t| tx.send(t.to_owned()).unwrap()),
        make: Box::new(|| unreachable!("опоздавшее не исполняется")),
        engine: Mutex::new(None),
        found: Found::default(),
        system: System::default(),
        report: Report::default(),
    };
    let cancel = CancelToken::new();
    steps.execute_due(&format!("{DO}0 открой телеграм"), late, &cancel);
    let missed = said.try_recv().unwrap();
    assert!(missed.starts_with("Пропустил «открой телеграм»") && missed.contains("ещё 2"));
    let done = steps.execute_due("say таблетки", late, &cancel);
    assert_eq!(done, StepResult::Done(0));
    assert!(said.try_recv().unwrap().starts_with("таблетки. Срок был"));
}

/// Удаление, спрятанное в отложенную просьбу, в срок не исполняется.
#[test]
fn a_deed_that_deletes_is_never_run_alone() {
    let files = Arc::new(alfred_exec::FakeFiles::with_names(&["отчёт.docx"]));
    let (tx, said) = channel::<String>();
    let hands = Arc::clone(&files);
    let steps = Steps {
        ring: Bells::default(),
        remind: Remind::default(),
        hook: None,
        deliver: Arc::new(move |t| tx.send(t.to_owned()).unwrap()),
        make: Box::new(move || {
            TurnEngine::new(
                CliDesktop::fake(),
                SystemClock::new(),
                CliLog::Memory(MemoryIntentLog::new()),
                TurnConfig {
                    protection: ProtectionLevel::Free,
                    final_mode: alfred_turn::FinalMode::AllClauses,
                    ..TurnConfig::default()
                },
            )
            .with_files(Arc::<alfred_exec::FakeFiles>::clone(&hands))
        }),
        engine: Mutex::new(None),
        found: Found::default(),
        system: System::default(),
        report: Report::default(),
    };
    let cancel = CancelToken::new();
    let run = |deed: &str| steps.execute(&format!("{DO}0 {deed}"), &cancel);
    for deed in [
        "открой блокнот и удали файл отчёт.docx",
        "удали файл отчёт.docx",
    ] {
        assert_eq!(run(deed), StepResult::Failed(4));
        assert!(said.try_recv().unwrap().starts_with("Не стал делать"));
    }
    // Страницы PDF режет только мозг при хозяине: в срок мозга нет, а код этой просьбы не знает.
    run("вырежи страницы 2-3 из договора в отдельный pdf");
    run("открой блокнот и объедини договор.pdf и отчёт.pdf");
    assert_eq!(files.calls(), [""; 0]);
    assert_eq!(run("открой блокнот"), StepResult::Done(0));
}

/// Отчёт о сообщениях: в расписании лежат только имена программ, а в срок просьба уходит циклу и
/// догоняет хозяина, который сел за компьютер позже.
#[test]
fn a_chat_report_is_kept_by_names_and_handed_over_when_due() {
    use alfred_domain::{RemindDay, Target, WaitPlan, WaitThen, WaitUntil};
    use alfred_exec::{ReminderOff, TaskHands as _};
    let (tasks, _, dir) = setup("report", ProtectionLevel::Normal);
    let (off_tx, off) = channel();
    let tasks = tasks.reporting(Arc::new(move |news, wish| {
        off_tx.send((news, wish.to_owned())).unwrap();
    }));
    let link = new_link();
    let _ = link.set(Arc::downgrade(tasks.runner()));
    let hands = crate::hands::tasks::TaskAdapter::new(link);
    let plan = |chats: &str| WaitPlan {
        until: WaitUntil::Day {
            minute: 480,
            day: RemindDay::Every(RemindDay::ALL),
        },
        say: None,
        then: Some(WaitThen::ChatReport(Target::new(chats))),
    };
    assert!(hands.wait(&plan("")).is_err());
    hands.wait(&plan("Телеграм и WhatsApp")).unwrap();
    assert_eq!(
        hands.agenda().unwrap().join("; "),
        "каждый день в 8:00 «отчёт о сообщениях: Телеграм и WhatsApp»"
    );
    let kept = tasks.runner().tasks()[0].steps[0].line.as_str().to_owned();
    assert!(matches!(
        hands
            .cancel_planned("отчёт о сообщениях WhatsApp", false)
            .unwrap(),
        ReminderOff::Gone(_)
    ));
    assert_eq!(hands.agenda().unwrap().len(), 0);

    // Тот же отчёт мог уже ждать свободного хозяина: цикл узнаёт, что он снят.
    assert_eq!(
        off.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
        (
            ReportNews::Off,
            alfred_intent::report_wish("Телеграм и WhatsApp")
        )
    );

    let (tx, said) = channel::<String>();
    let (wish_tx, wishes) = channel::<String>();
    let report = Report::default();
    let to: ReportTo = Arc::new(move |_, t| wish_tx.send(t.to_owned()).unwrap());
    let _ = report.set(to);
    let steps = Steps {
        ring: Bells::default(),
        remind: Remind::default(),
        hook: None,
        deliver: Arc::new(move |t| tx.send(t.to_owned()).unwrap()),
        make: Box::new(|| unreachable!("отчёт читает не этот движок")),
        engine: Mutex::new(None),
        found: Found::default(),
        system: System::default(),
        report,
    };
    let due = |late| alfred_tasks::Due {
        at: WallClock::now(&SystemWall) - late,
        late,
        missed: 0,
    };
    let cancel = CancelToken::new();
    assert_eq!(
        steps.execute_due(&kept, due(2 * 3600), &cancel),
        StepResult::Done(0)
    );
    let wish = wishes.try_recv().unwrap();
    assert_eq!(wish, alfred_intent::report_wish("Телеграм и WhatsApp"));
    assert_eq!(said.try_iter().count(), 0);
    // К ночи утренний отчёт уже не нужен: сказано, что пропущен.
    assert_eq!(
        steps.execute_due(&kept, due(14 * 3600), &cancel),
        StepResult::Failed(4)
    );
    assert!(wishes.try_recv().is_err());
    assert!(said.try_recv().unwrap().starts_with("Пропустил отчёт"));
    std::fs::remove_dir_all(&dir).unwrap();
}
