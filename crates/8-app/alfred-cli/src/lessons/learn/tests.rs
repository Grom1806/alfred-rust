//! Проверки файла `learn.rs`.

use std::cell::{Cell, RefCell};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_app_maps::MapStore;
use alfred_desktop::{FakeExplore, FakeSnapshot, RawNode, UiRole};

use super::*;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя верное"))
}

fn front(n: &str, handle: u64) -> Front {
    Front {
        app: app(n),
        version: "1".into(),
        window: WindowRef { handle, pid: 7 },
    }
}

/// Стол с заранее заданным окном впереди; считает осмотры.
struct FakeProbe<'a> {
    front: &'a RefCell<Option<Front>>,
    looks: &'a Cell<u32>,
    game: &'a Cell<bool>,
    gate: Arc<AtomicBool>,
}

impl Probe for FakeProbe<'_> {
    fn foreground(&self) -> Option<Front> {
        self.looks.set(self.looks.get() + 1);
        self.front.borrow().clone()
    }
    fn fullscreen(&self, _window: WindowRef) -> bool {
        self.game.get()
    }
    fn explore_gate(&self, _window: WindowRef) -> Box<dyn Fn() -> bool + Send> {
        let gate = Arc::clone(&self.gate);
        Box::new(move || gate.load(Ordering::Relaxed))
    }
}

struct World {
    front: RefCell<Option<Front>>,
    looks: Cell<u32>,
    game: Cell<bool>,
    /// Пускает ли изучение «хозяин молчит, питание сети» (общий с потоком изучения).
    gate: Arc<AtomicBool>,
    dir: PathBuf,
}

impl World {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("alfred-learn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self {
            front: RefCell::new(Some(front("notepad", 1))),
            looks: Cell::new(0),
            game: Cell::new(false),
            gate: Arc::new(AtomicBool::new(true)),
            dir,
        }
    }

    fn learner<'a>(
        &'a self,
        snap: &'a FakeSnapshot,
    ) -> Learner<FakeProbe<'a>, &'a FakeSnapshot, Arc<FakeExplore>> {
        let explored = alfred_desktop::Explored {
            nodes: Vec::new(),
            done: Vec::new(),
            revealed: 0,
            skipped: 0,
            stop: None,
        };
        Learner::new(
            MapScheduler::new(MapStore::new(&self.dir), READ_BUDGET),
            FakeProbe {
                front: &self.front,
                looks: &self.looks,
                game: &self.game,
                gate: Arc::clone(&self.gate),
            },
            snap,
            Arc::new(FakeExplore::new(Ok(explored))),
        )
        .opening_menus(true)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn snapshot() -> FakeSnapshot {
    FakeSnapshot::new(vec![RawNode {
        name: "Файл".into(),
        role: UiRole::MenuItem,
        accelerator: None,
        access_key: Some("Alt+F".into()),
        automation_id: None,
        parent: None,
        value: None,
        help: None,
        via: alfred_desktop::Via::Direct,
    }])
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn sleeping_loop_never_looks_at_the_desktop() {
    let w = World::new("sleep");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let t0 = Instant::now();
    // Без пробуждения события не значат ничего: ни осмотра, ни чтения окна.
    for i in 0..10 {
        assert_eq!(l.beat(Beat::Activity, t0 + secs(i * 5), 100), None);
    }
    assert_eq!(w.looks.get(), 0);
    assert_eq!(snap.calls(), 0);
}

#[test]
fn learns_on_waking_after_silence_and_only_then() {
    let w = World::new("wake");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let t0 = Instant::now();
    // Первое пробуждение: хозяин молчал «всегда», окно впереди выучено.
    assert_eq!(
        l.beat(Beat::Wake, t0, 1000),
        Some(Tick::Learned { nodes: 1 })
    );
    assert_eq!(snap.calls(), 1);
    assert_eq!(
        l.beat(Beat::Done, t0 + secs(3), 1003),
        None,
        "та же программа"
    );
    // Другая программа сразу после хода: хозяин занят, окно не читается.
    *w.front.borrow_mut() = Some(front("calculator", 2));
    assert_eq!(l.beat(Beat::Wake, t0 + secs(10), 1010), Some(Tick::NotIdle));
    assert_eq!(snap.calls(), 1);
    // После долгой тишины то же окно получает своё чтение.
    l.beat(Beat::Done, t0 + secs(12), 1012);
    assert_eq!(
        l.beat(Beat::Wake, t0 + secs(100), 1100),
        Some(Tick::Learned { nodes: 1 })
    );
    assert_eq!(snap.calls(), 2);
}

#[test]
fn nothing_is_read_during_a_turn() {
    let w = World::new("turn");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let t0 = Instant::now();
    l.beat(Beat::Wake, t0, 1000);
    l.beat(Beat::Done, t0 + secs(1), 1001);
    assert_eq!(snap.calls(), 1);
    // Хозяин вернулся после паузы к другой программе: в миг пробуждения её читаем.
    *w.front.borrow_mut() = Some(front("calculator", 9));
    l.beat(Beat::Wake, t0 + secs(60), 1060);
    assert_eq!(snap.calls(), 2);
    // Дальше ход, в котором хозяин часто меняет программы: окна не читаются ни разу.
    let looks_at_wake = w.looks.get();
    for (i, name) in ["calculator", "chrome", "telegram", "explorer"]
        .iter()
        .enumerate()
    {
        *w.front.borrow_mut() = Some(front(name, 10 + i as u64));
        l.beat(Beat::Activity, t0 + secs(60 + 3 * (i as u64 + 1)), 1100);
    }
    assert_eq!(snap.calls(), 2, "посреди хода окна не читались");
    assert!(w.looks.get() > looks_at_wake);
}

#[test]
fn looks_at_most_every_two_seconds_while_awake() {
    let w = World::new("rate");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let t0 = Instant::now();
    l.beat(Beat::Wake, t0, 1000);
    let base = w.looks.get();
    for ms in [100, 400, 900, 1500, 1900] {
        l.beat(Beat::Activity, t0 + Duration::from_millis(ms), 1000);
    }
    assert_eq!(w.looks.get(), base, "быстрее двух секунд не смотрим");
    l.beat(Beat::Activity, t0 + Duration::from_millis(2100), 1002);
    assert_eq!(w.looks.get(), base + 1);
    // После хода осмотр ровно один, без оглядки на двухсекундный срок.
    l.beat(Beat::Done, t0 + Duration::from_millis(2200), 1002);
    assert_eq!(w.looks.get(), base + 2);
    // Ход закончен: бодрствования нет, осмотров больше нет.
    l.beat(Beat::Activity, t0 + secs(30), 1030);
    assert_eq!(w.looks.get(), base + 2);
}

#[test]
fn game_in_front_is_never_read_and_retried_after() {
    let w = World::new("game");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let t0 = Instant::now();
    w.game.set(true);
    assert_eq!(l.beat(Beat::Wake, t0, 1000), Some(Tick::GameForeground));
    assert_eq!(snap.calls(), 0);
    // Игра закрылась, программа впереди та же: осмотр повторяется и теперь учит.
    w.game.set(false);
    l.beat(Beat::Done, t0 + secs(1), 1001);
    assert_eq!(snap.calls(), 0, "хозяин только что говорил");
    assert_eq!(
        l.beat(Beat::Wake, t0 + secs(90), 1090),
        Some(Tick::Learned { nodes: 1 })
    );
}

#[test]
fn maps_live_in_local_app_data() {
    assert_eq!(
        maps_dir(Some(r"C:\Users\x\AppData\Local".into())),
        Some(
            PathBuf::from(r"C:\Users\x\AppData\Local")
                .join("alfred")
                .join("maps")
        )
    );
    assert_eq!(maps_dir(None), None);
    assert_eq!(maps_dir(Some(OsString::new())), None);
}

/// Право раскрывать меню одно на процесс: проверки, которые его берут, идут по одной.
fn only_explorer() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
fn exploring_starts_after_a_turn_and_yields_to_the_owner() {
    let _turn = only_explorer();
    let w = World::new("explore");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    l.explore_after = Duration::from_millis(1);
    let t0 = Instant::now();
    l.beat(Beat::Wake, t0, 1000);
    l.beat(Beat::Done, t0 + secs(1), 1001);
    l.settle(1001);
    assert_eq!(l.explorer.calls(), 1, "после хода изучили окно впереди");
    // Хозяин заговорил раньше, чем кончилась пауза: изучения нет.
    *w.front.borrow_mut() = Some(front("calculator", 2));
    l.explore_after = Duration::from_secs(300);
    l.beat(Beat::Done, t0 + secs(5), 1005);
    l.beat(Beat::Wake, t0 + secs(6), 1006);
    l.settle(1006);
    assert_eq!(l.explorer.calls(), 1);
}

/// Учитель на автообучении: изучение назначается сразу, а не через сорок пять секунд.
fn auto_learner<'a>(
    w: &'a World,
    snap: &'a FakeSnapshot,
) -> Learner<FakeProbe<'a>, &'a FakeSnapshot, Arc<FakeExplore>> {
    let mut l = w.learner(snap);
    l.focus_explore_after = Duration::from_millis(1);
    l
}

#[test]
fn focus_burst_is_debounced_into_one_look() {
    let w = World::new("debounce");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let (tx, rx) = channel();
    std::thread::scope(|s| {
        s.spawn(move || {
            // Быстрый Alt+Tab: три смены подряд, каждая короче срока.
            for _ in 0..3 {
                let _ = tx.send(Msg::Focus);
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(400));
        });
        drive(&rx, &mut l, Duration::from_millis(100), || 1000, None);
    });
    assert_eq!(w.looks.get(), 1, "один осмотр после затишья");
    assert_eq!(snap.calls(), 1);
}

#[test]
fn focus_without_settling_reads_nothing() {
    let w = World::new("nosettle");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let (tx, rx) = channel();
    let _ = tx.send(Msg::Focus);
    drop(tx);
    // Канал закрылся раньше срока: окно осталось нетронутым.
    drive(&rx, &mut l, Duration::from_secs(60), || 1000, None);
    assert_eq!((w.looks.get(), snap.calls()), (0, 0));
}

#[test]
fn voice_stops_a_solo_lesson_and_is_not_lost() {
    let w = World::new("solo");
    let snap = snapshot();
    let mut l = w.learner(&snap);
    let (tx, rx) = channel();
    let _ = tx.send(Msg::Focus);
    let mut voice = Some(tx);
    let step: SoloStep = Box::new(move |called| {
        assert!(!called());
        // Урок сам меняет окна, это не повод останавливаться.
        let Some(tx) = voice.take() else {
            return Rest::Idle;
        };
        let _ = tx.send(Msg::Focus);
        assert!(!called());
        let _ = tx.send(Msg::Beat(Beat::Wake));
        assert!(called());
        Rest::Idle
    });
    let ms = Duration::from_millis(1);
    drive(&rx, &mut l, ms, || 1000, Some((ms, step)));
    assert!(l.awake, "голос дошёл до учителя");
}

#[test]
fn deep_explore_on_focus_needs_idle_owner_and_no_game_and_never_repeats() {
    let _turn = only_explorer();
    let w = World::new("autoexplore");
    let snap = snapshot();
    let mut l = auto_learner(&w, &snap);
    let t0 = Instant::now();
    // Хозяин работает: окно прочитано, меню не раскрывалось.
    w.gate.store(false, Ordering::Relaxed);
    assert_eq!(l.focus(t0, 1000), Some(Tick::Learned { nodes: 1 }));
    l.settle(1000);
    assert_eq!(l.explorer.calls(), 0);
    // Игра впереди: ни чтения, ни изучения.
    w.gate.store(true, Ordering::Relaxed);
    w.game.set(true);
    *w.front.borrow_mut() = Some(front("calculator", 2));
    assert_eq!(l.focus(t0, 1001), Some(Tick::GameForeground));
    l.settle(1001);
    assert_eq!(l.explorer.calls(), 0);
    // Тишина и нормальное окно: изучили.
    w.game.set(false);
    *w.front.borrow_mut() = Some(front("notepad", 1));
    l.focus(t0, 1002);
    l.settle(1002);
    assert_eq!(l.explorer.calls(), 1);
    // Вернулись в ту же программу той же версии: второго изучения нет.
    l.focus(t0, 1003);
    l.settle(1003);
    assert_eq!(l.explorer.calls(), 1);
}

#[test]
fn menus_are_opened_only_by_an_explicit_word() {
    let how = |v: &str| SelfStudy::from_var(Some(&v.into()));
    assert_eq!(SelfStudy::from_var(None), SelfStudy::Reads);
    assert_eq!((how(""), how("2")), (SelfStudy::Reads, SelfStudy::Reads));
    assert_eq!(
        (how("1"), how("ON")),
        (SelfStudy::OpensMenus, SelfStudy::OpensMenus)
    );
    assert_eq!((how("0"), how("off")), (SelfStudy::Off, SelfStudy::Off));
}

/// Без разрешения окно читается, а меню не раскрываются; личная программа не читается вовсе.
#[test]
fn nothing_opens_by_itself_and_a_private_program_is_not_even_read() {
    let _turn = only_explorer();
    let w = World::new("quiet");
    let snap = snapshot();
    for (menus, name, reads, opens) in [
        (false, "notepad", 1, 0),
        (true, "telegram", 1, 0),
        (true, "chrome", 1, 0),
        (true, "keepassxc", 1, 0),
        (true, "outlook", 1, 0),
        (true, "calculator", 2, 1),
    ] {
        *w.front.borrow_mut() = Some(front(name, 5));
        let mut l = auto_learner(&w, &snap).opening_menus(menus);
        l.explore_after = Duration::from_millis(1);
        let t0 = Instant::now();
        l.focus(t0, 1000);
        l.settle(1000);
        l.beat(Beat::Wake, t0 + secs(60), 1060);
        l.beat(Beat::Done, t0 + secs(61), 1061);
        l.settle(1061);
        assert_eq!((snap.calls(), l.explorer.calls()), (reads, opens), "{name}");
    }
}
