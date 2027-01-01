//! Свои окна Альфреда: какое из них «это окно», чем кончаются дела в нём и что забывается голосом.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, FakeDesktop};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, Origin, Pane,
    PaneOp, Target, TurnId, WindowCmd,
};
use alfred_exec::{
    Answer, CancelToken, ExecConfig, Executor, FakeMemory, InWindow, ManualClock, MemoryIntentLog,
    OpenWindow, OwnName, OwnWindows, Shown,
};
use alfred_pocket::{Part, Pocket, Secret, Shelf, ShelfError};

/// Окна, которые всегда открываются и помнят, о чём им сказали.
#[derive(Default)]
struct Panes {
    forgot: Mutex<Vec<Part>>,
    /// Чем кончится дело; `None`: окно упало.
    did: Mutex<Option<InWindow>>,
    /// Нажато по слову хозяина.
    pressed: Mutex<Vec<String>>,
    /// Хозяин сейчас в окне Альфреда.
    is_inside: Mutex<bool>,
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl OwnWindows for Panes {
    fn run(&self, op: &PaneOp, _: Duration) -> Shown {
        match op {
            PaneOp::Close(_) => Shown::Closed,
            PaneOp::Do(..) => lock(&self.did).clone().map_or(Shown::Failed, Shown::Did),
            _ => Shown::Opened("Покупки".into()),
        }
    }
    fn names(&self) -> Vec<OwnName> {
        Vec::new()
    }
    fn has_last(&self) -> bool {
        true
    }
    fn show_brain(&self, _: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        Vec::new()
    }
    fn forgot(&self, part: Part) {
        lock(&self.forgot).push(part);
    }
    fn open(&self) -> Vec<OpenWindow> {
        vec![OpenWindow {
            name: Some("Покупки".into()),
            is_front: *lock(&self.is_inside),
            brief: "empty".into(),
        }]
    }
    fn press_for_him(&self, phrase: &str) {
        lock(&self.pressed).push(phrase.to_owned());
    }
}

/// Хранилище Windows на один адрес.
#[derive(Clone, Default)]
struct Disk(Arc<Mutex<Vec<(Part, String)>>>);

impl Disk {
    fn parts(&self) -> Vec<Part> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.iter().map(|(part, _)| *part).collect()
    }
}

impl Shelf for Disk {
    fn read(&self, part: Part) -> Result<Option<Secret>, ShelfError> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = all.iter().find(|(known, _)| *known == part);
        Ok(found.map(|(_, value)| Secret::new(value.clone())))
    }
    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError> {
        self.erase(part)?;
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((part, value.to_owned()));
        Ok(())
    }
    fn erase(&mut self, part: Part) -> Result<(), ShelfError> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(known, _)| *known != part);
        Ok(())
    }
}

type Exec<'a> = Executor<&'a FakeDesktop, ManualClock, MemoryIntentLog>;

fn exec(d: &FakeDesktop) -> Exec<'_> {
    let (clock, log) = (ManualClock::new(), MemoryIntentLog::new());
    Executor::new(d, clock, log, ExecConfig::default())
}

const OWNER: Origin = Origin::Owner {
    channel: Channel::Voice,
};

fn run(ex: &Exec<'_>, kind: ActionKind) -> ActionOutcome {
    run_as(ex, OWNER, kind)
}

fn run_as(ex: &Exec<'_>, origin: Origin, kind: ActionKind) -> ActionOutcome {
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind,
        origin,
    };
    ex.execute(&req, &CancelToken::new())
}

/// Своё окно вперёд не выходит, и «закрой окно» сразу после него закрыло бы программу хозяина.
#[test]
fn the_own_window_is_this_window_until_he_moves_on() {
    let app = |name| AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"));
    let d = FakeDesktop::new();
    let editor = d.add_window(app("notepad"));
    let other = d.add_window(app("chrome"));
    assert_eq!(d.set_state(editor, WindowCmd::Focus), Ok(()));
    let panes = Arc::new(Panes::default());
    let ex = exec(&d).with_own_windows(Arc::<Panes>::clone(&panes));
    assert!(!ex.own_window_is_last(), "своего окна ещё не было");
    let show = || ActionKind::OwnWindow {
        op: Box::new(PaneOp::Show(Pane::Own(Target::new("покупки")))),
    };
    assert!(run(&ex, show()).is_success());
    assert!(ex.own_window_is_last());
    assert_eq!(d.set_state(other, WindowCmd::Focus), Ok(()));
    assert!(!ex.own_window_is_last(), "хозяин уже в другой программе");
    assert!(run(&ex, show()).is_success());
    let larger = ActionKind::MaximizeApp { app: app("chrome") };
    assert!(run(&ex, larger).is_success());
    assert!(!ex.own_window_is_last(), "последнее дело было с программой");
    assert!(run(&ex, show()).is_success());
    ex.clock().advance(Duration::from_secs(3600));
    assert!(!ex.own_window_is_last(), "это было давно");
    *lock(&panes.is_inside) = true;
    assert!(ex.own_window_is_last(), "он вошёл в это окно сам");
}

/// Содержимое окна доходит до мозга как есть: числа и время в нём не секрет.
const NOW: &str = concat!(
    r#"list "Утро" 2 rows, 1 ticked: +хлеб, сыр; timer "Чай" running, 4:12 left of 10:00; "#,
    r#"count "Подходы" 2 of 5; slider "Громкость" from 0 to 100, now 40; buttons "Старт""#,
);

/// Итог дела это то, что сменилось в окне. Мозг читает и чего в окне нет, а журнал слов хозяина не
/// видит.
#[test]
fn a_deed_in_a_window_ends_with_what_changed_there() {
    let d = FakeDesktop::new();
    let panes = Arc::new(Panes::default());
    let ex = exec(&d).with_own_windows(Arc::<Panes>::clone(&panes));
    let act = |origin, did: Option<(bool, &[&str], &[&str])>| {
        let words = |all: &[&str]| all.iter().map(|word| Box::from(*word)).collect();
        *lock(&panes.did) = did.map(|(changed, missed, asks)| InWindow {
            name: Some("Покупки".into()),
            changed,
            missed: words(missed),
            asks: words(asks),
            handed: false,
            now: NOW.into(),
        });
        let op = Box::new(PaneOp::Do(Pane::Last, Target::new("{}")));
        let outcome = run_as(&ex, origin, ActionKind::OwnWindow { op });
        let told = ex.take_detail().map(|detail| detail.answer());
        (outcome, told)
    };
    let local = |told: &str| {
        let told = format!("window \"Покупки\": {told}; in it now: {NOW}");
        Some(Answer::Local(told))
    };
    let failed = |detail: &str| {
        let detail = detail.to_owned();
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
    };
    let brain = Origin::Model {
        foreign_seen: false,
    };

    let (outcome, told) = act(brain, Some((true, &[], &[])));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(told, local("done"));
    let (outcome, told) = act(brain, Some((false, &[], &[])));
    assert!(matches!(outcome, ActionOutcome::AlreadyDone { .. }));
    assert_eq!(told, local("it was so already"));

    let missed = ["press старт", "tick молоко", "tick чай"];
    let (outcome, told) = act(brain, Some((false, &missed, &[])));
    let why = "not in the window: press, tick; name a thing that is in it";
    assert_eq!(outcome, failed(why));
    let all = "nothing changed; not done: press старт, tick молоко, tick чай";
    assert_eq!(told, local(all));
    let missed = ["go: several parts can, name one in \"of\""];
    let (outcome, _) = act(brain, Some((true, &missed, &[])));
    let why = "done only in part; not in the window: go; say in \"of\" which part you mean";
    assert_eq!(outcome, failed(why));

    // Кнопку просил нажать мозг: её фразу он прочтёт и сделает сам, под обычными проверками.
    let press: Option<(bool, &[&str], &[&str])> = Some((false, &[], &["включи нашиды"]));
    let (outcome, told) = act(brain, press);
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let asks = "done; the button asks you: \"включи нашиды\"; do it yourself now";
    assert_eq!(told, local(asks));
    assert!(lock(&panes.pressed).is_empty());
    // Просил сам хозяин: фраза идёт так же, как после его руки, и второй раз её никто не делает.
    let (outcome, told) = act(OWNER, press);
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(told, local("done"));
    assert_eq!(*lock(&panes.pressed), ["включи нашиды"]);

    let (outcome, told) = act(brain, None);
    assert!(matches!(outcome, ActionOutcome::Failed(_)) && told.is_none());
}

/// Адрес он вписал в окно, а стирает голосом: и хранилище, и открытое окно узнают об этом.
#[test]
fn his_address_is_forgotten_by_voice_too() {
    let (d, disk) = (FakeDesktop::new(), Disk::default());
    let mut pocket = Pocket::open(Box::new(disk.clone())).unwrap_or_else(|_| unreachable!());
    assert!(pocket.remember(Part::City, "Берлин").is_ok());
    assert!(pocket.remember(Part::Phone, "+49 30 1234567").is_ok());
    let panes = Arc::new(Panes::default());
    let ex = exec(&d)
        .with_memory(Arc::new(FakeMemory::new()))
        .with_own_windows(Arc::<Panes>::clone(&panes))
        .with_pocket(Arc::new(Mutex::new(pocket)));
    let forget = ActionKind::Forget {
        query: Target::new("мой адрес"),
    };
    assert!(run(&ex, forget).is_success());
    assert_eq!(disk.parts(), [Part::Phone]);
    assert_eq!(*lock(&panes.forgot), [Part::City]);
}
