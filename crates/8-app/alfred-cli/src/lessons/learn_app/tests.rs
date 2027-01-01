//! Весь урок на поддельных окнах: настоящий движок, поддельные руки, мозг по сценарию.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use alfred_brains::{Brain as Model, BrainRequest, BrainRouter, ModelError, ModelInfo, Trust};
use alfred_claude::{BrainEvent, TurnStats};
use alfred_desktop::{ElementState, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_lessons::tasks::parse_tasks;
use alfred_run::StaticPrompt;
use alfred_turn::{FakeSettings, MemoryIntentLog, SkillBook, SystemClock, TurnConfig, TurnEngine};

use super::*;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

const TASK: &str = "\
task поставь ширину {0}
check field Ширина = {0}
data 11
data 12
data 13
data 14
data 15
data 16
data 17
data 18";

/// Мозг, который знает поле программы, но в первый раз пишет не туда.
struct Scripted {
    plan: fn(&str) -> String,
    queue: VecDeque<BrainEvent>,
}

impl Model for Scripted {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        let user = req.for_trust(Trust::Subscription).user.clone();
        self.queue = VecDeque::from([
            BrainEvent::TextDelta((self.plan)(&user)),
            BrainEvent::Done(TurnStats::default()),
        ]);
        Ok(())
    }
    fn next_event(&mut self, _t: Duration) -> Option<BrainEvent> {
        self.queue.pop_front()
    }
    fn interrupt(&mut self) {}
    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: "scripted".into(),
            trust: Trust::Subscription,
            ctx_tokens: 1000,
        }
    }
}

fn field(value: &str) -> ElementState {
    ElementState {
        enabled: true,
        value: Some(value.into()),
        ..ElementState::default()
    }
}

/// Поддельная программа с двумя полями; на новом листе они пустые.
struct FakeRoom {
    hands: Arc<FakeUiHands>,
    window: WindowRef,
    /// После стольких проверок впереди встаёт чужое окно.
    own_for: Cell<usize>,
    opened: Cell<usize>,
    /// После стольких проверок хозяин трогает мышь; `None`: не трогает.
    owner_in: Cell<Option<usize>>,
    /// Сколько раз урок дождался его ухода.
    waited: Rc<Cell<usize>>,
    /// Уйдёт ли чужое окно, пока урок ждёт после сбоя.
    passing: bool,
}

impl Room for FakeRoom {
    fn fresh(&mut self) -> Result<WindowRef, &'static str> {
        self.opened.set(self.opened.get() + 1);
        self.hands.set_state(&[1], field("0"));
        self.hands.set_state(&[2], field("0"));
        Ok(self.window)
    }
    fn leave(&mut self) -> bool {
        // Как вживую: под рукой хозяина лист не закрывается.
        !self.stopped()
    }
    fn front(&self) -> Front {
        match self.own_for.get() {
            0 => Front::Stranger("процесс 7, other.exe".to_owned()),
            n => {
                self.own_for.set(n - 1);
                Front::Own
            }
        }
    }
    fn will_type(&self, _: &str) {}
    fn asks(&self) -> bool {
        false
    }
    fn recover(&mut self, _: Duration) -> Result<(), String> {
        if self.passing {
            self.own_for.set(usize::MAX);
        }
        Ok(())
    }
    fn shot(&self) -> Option<Vec<u8>> {
        Some(vec![1])
    }
    fn resume(&mut self) -> Result<(), String> {
        self.waited.set(self.waited.get() + 1);
        self.owner_in.set(None);
        Ok(())
    }
    fn stopped(&self) -> bool {
        let left = self.owner_in.get().map(|n| n.saturating_sub(1));
        self.owner_in.set(left);
        left == Some(0)
    }
    fn watched(&self, step: &mut dyn FnMut(&CancelToken)) {
        step(&CancelToken::new());
    }
}

/// Что задано про сбои и судью.
#[derive(Default)]
struct Judging {
    passing: bool,
    /// Ответ второго судьи на каждый вопрос.
    referee: Option<&'static str>,
    /// Что скажет наставник.
    advice: Option<&'static str>,
    /// Сколько разговоров уже потрачено.
    asked: usize,
}

/// Пройти урок; отдаёт отчёт, итоги и чем кончилось.
fn lesson(plan: fn(&str) -> String, own_for: usize) -> (Vec<String>, Vec<Pupil>, Option<String>) {
    let (said, pupils, over, _) = lesson_beside(plan, own_for, None, &Judging::default());
    (said, pupils, over)
}

/// То же, но хозяин за соседним экраном; ещё отдаёт, сколько раз урок ему уступил.
fn lesson_beside(
    plan: fn(&str) -> String,
    own_for: usize,
    owner_in: Option<usize>,
    judging: &Judging,
) -> (Vec<String>, Vec<Pupil>, Option<String>, usize) {
    let waited = Rc::new(Cell::new(0));
    let app = AppId::new("editor").unwrap();
    let desktop = CliDesktop::fake();
    #[allow(irrefutable_let_patterns)]
    let CliDesktop::Fake(fake) = &desktop else {
        panic!("нужен поддельный стол");
    };
    let window = fake.add_window(app.clone());
    fake.set_foreground(window);
    // Окно без заголовка мозгу второй раз не показывают.
    fake.set_title(window, "Лист 1");
    let hands = Arc::new(FakeUiHands::new());
    for (id, name) in [(1, "Ширина"), (2, "Высота")] {
        let el = UiElement::new(vec![id].into(), name, UiRole::Edit, true);
        hands.add(el, UiScript::Done);
    }
    let engine = TurnEngine::new(
        desktop,
        SystemClock::new(),
        CliLog::Memory(MemoryIntentLog::new()),
        TurnConfig::default(),
    )
    .with_settings(Arc::new(FakeSettings::new()))
    .with_hands(hands.clone())
    .with_skills(SkillBook::in_memory());
    let deeds = Arc::new(std::sync::Mutex::new(Vec::new()));
    let engine = with_leaves(engine, &deeds);
    let said = RefCell::new(Vec::new());
    let print = |line: &str| said.borrow_mut().push(line.to_owned());
    let brains = || {
        let model = Scripted {
            plan,
            queue: VecDeque::new(),
        };
        Brain::from_inner(alfred_run::Brain::new(
            Box::new(BrainRouter::new(vec![Box::new(model)])),
            Box::new(StaticPrompt::new("sys")),
            &TurnConfig::default(),
        ))
    };
    let ask = |_: &str, _: &str| None;
    let referee = |asked: &str, shots: &[&[u8]]| {
        assert!(
            asked.contains("field Ширина = ") && shots.len() == 2,
            "{asked}"
        );
        judging.referee.map(str::to_owned)
    };
    let mentor = |asked: &str, shots: &[&[u8]]| {
        assert!(
            asked.contains("set Высота = ") && shots.len() == 2,
            "{asked}"
        );
        judging.advice.map(str::to_owned)
    };
    let room = FakeRoom {
        hands: hands.clone(),
        window,
        own_for: Cell::new(own_for),
        opened: Cell::new(0),
        owner_in: Cell::new(owner_in),
        waited: Rc::clone(&waited),
        passing: judging.passing,
    };
    let tasks = parse_tasks(TASK, &|_| true, &[]);
    let mut class = Classroom::new(
        room,
        engine,
        hands,
        app,
        Mind {
            labels: String::new(),
            brains: &brains,
            ask: &ask,
            referee: judging.referee.is_some().then_some(&referee),
            mentor: judging.advice.is_some().then_some(&mentor),
            leaf: &|| 0,
            reader: true,
        },
        Notes {
            print: &print,
            save: &|_| {},
            trace: &|t| assert!(!t.line(1).contains("ширину"), "просьба в дневнике"),
        },
    );
    class.asked = judging.asked;
    let mut course = Course::new(tasks);
    course.go(&mut class);
    let over = class.ended().map(str::to_owned);
    drop(class);
    said.borrow_mut().append(&mut deeds.lock().unwrap());
    (
        said.into_inner(),
        course.pupils().to_vec(),
        over,
        waited.get(),
    )
}

/// Дела, отданные листку, как их увидит разборщик.
fn with_leaves(engine: Engine, deeds: &Arc<std::sync::Mutex<Vec<String>>>) -> Engine {
    use alfred_turn::leaf::{Leaves, Places, brief};
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let one = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("alfred-class-{}-{one}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let leaves = Leaves::new(alfred_knowledge::Bank::at(&dir).unwrap());
    let (kit, inbox) = (leaves.clone(), Arc::clone(deeds));
    engine.with_leaves(leaves, Places::default(), move |news| {
        if let alfred_turn::LeafNews::Study(all) = news {
            let text = brief(&all, &Places::default(), &kit).unwrap();
            inbox.lock().unwrap().push(format!("ЛИСТКУ: {text}"));
        }
    })
}

/// Число из просьбы: она в конце запроса.
fn number(user: &str) -> &str {
    user.rsplit(' ').next().unwrap()
}

#[test]
fn a_wrong_first_try_is_corrected_learned_and_repeated_without_the_brain() {
    let (said, pupils, over) = lesson(
        |user| {
            // Первая попытка меняет не то поле; шаг при этом «удался».
            let name = if user.contains("прошлая попытка") {
                "Ширина"
            } else {
                "Высота"
            };
            format!("set {name} = {}\nsay Готово.\ndone\n", number(user))
        },
        usize::MAX,
    );
    let [p] = pupils.as_slice() else {
        panic!("{said:#?}");
    };
    assert_eq!(over, None);
    assert_eq!(p.before.verdict, Verdict::Fail, "{said:#?}");
    assert_eq!(p.learned, Some(1), "{said:#?}");
    let after = p.after.as_ref().unwrap();
    assert_eq!(
        (after.verdict, after.brain),
        (Verdict::Pass, false),
        "{said:#?}"
    );
    // В листок идёт только верное дело.
    let told: Vec<_> = said.iter().filter(|l| l.starts_with("ЛИСТКУ")).collect();
    assert!(!told.is_empty(), "{said:#?}");
    let right = |t: &&String| t.contains("set Ширина = ") && !t.contains("set Высота = ");
    assert!(told.iter().all(right), "{told:#?}");
}

#[test]
fn a_step_off_the_sheet_never_reaches_the_program() {
    let (said, pupils, _) = lesson(
        |_| "press Сохранить\nset Ширина = 11\n".to_owned(),
        usize::MAX,
    );
    assert!(pupils[0].before.lines.is_empty(), "{said:#?}");
    assert_eq!(pupils[0].learned, None);
}

#[test]
fn a_foreign_window_puts_the_deal_off_and_its_screen_never_reaches_the_brain() {
    // Проверок впереди: лист открыт, снимок до. Чужое окно встаёт, пока снимок делается.
    for own_for in [1, 2] {
        let (said, pupils, _) = lesson(|_| panic!("экран ушёл мозгу"), own_for);
        assert!(said.iter().any(|l| l.contains("other.exe")), "{said:#?}");
        assert!(pupils.iter().all(|p| p.before.lost && p.learned.is_none()));
    }
    // Чужое окно ушло само, пока урок ждал: он продолжается с той же попытки.
    let right = |user: &str| format!("set Ширина = {}\nsay Готово.\ndone\n", number(user));
    let judging = Judging {
        passing: true,
        ..Judging::default()
    };
    for own_for in 0..12 {
        let (said, pupils, over, _) = lesson_beside(right, own_for, None, &judging);
        assert_eq!(over, None, "{own_for}: {said:#?}");
        assert_eq!(pupils[0].learned, Some(1), "{own_for}: {said:#?}");
    }
}

#[test]
fn after_a_failure_the_advice_reaches_the_next_try_and_the_measure_stays_honest() {
    let plan = |user: &str| {
        // Без совета мозг ошибается полем и на замере до, и на учёбе.
        let name = if user.contains("Ширина, а не") {
            "Ширина"
        } else {
            "Высота"
        };
        format!("set {name} = {}\nsay Готово.\ndone\n", number(user))
    };
    let judging = Judging {
        advice: Some("нужно поле Ширина,\nа не Высота"),
        ..Judging::default()
    };
    let (said, pupils, over, _) = lesson_beside(plan, usize::MAX, None, &judging);
    assert_eq!(over, None);
    assert_eq!(pupils[0].before.verdict, Verdict::Fail, "{said:#?}");
    assert_eq!(pupils[0].learned, Some(1), "{said:#?}");
}

#[test]
fn a_deal_begun_near_the_ceiling_is_still_measured_after() {
    let judging = Judging {
        asked: attempt::ASKS - attempt::RESERVE - 1,
        ..Judging::default()
    };
    let wrong = |user: &str| format!("set Высота = {}\ndone\n", number(user));
    let (said, pupils, over, _) = lesson_beside(wrong, usize::MAX, None, &judging);
    assert_eq!(over, None, "{said:#?}");
    assert!(pupils[0].learned.is_none() && pupils[0].after.is_some());
}

#[test]
fn what_the_second_judge_did_not_confirm_is_not_learned() {
    let right = |user: &str| format!("set Ширина = {}\nsay Готово.\ndone\n", number(user));
    let told = |reply| {
        let judging = Judging {
            referee: Some(reply),
            ..Judging::default()
        };
        let (said, pupils, ..) = lesson_beside(right, usize::MAX, None, &judging);
        (pupils[0].learned, said)
    };
    assert_eq!(told("1: right - same number").0, Some(1));
    for doubt in ["1: wrong - 12 is shown", "1: unclear", "looks right"] {
        let (learned, said) = told(doubt);
        assert_eq!(learned, None, "{said:#?}");
        assert!(said.iter().any(|l| l.contains("второй раз подряд")));
    }
}

#[test]
fn a_window_that_flashed_by_does_not_end_the_lesson() {
    let stranger = || (Front::Stranger("процесс 7, other.exe".to_owned()), false);
    let mut seen = VecDeque::from([stranger(), (Front::Lost, false), (Front::Own, true)]);
    let front = settled_front(|| seen.pop_front().unwrap(), || false);
    assert!(matches!(front, Front::Own));
    assert!(matches!(
        settled_front(stranger, || false),
        Front::Stranger(_)
    ));
}

#[test]
fn only_a_plain_failure_lets_the_next_program_start() {
    let apps = ["first", "second"].map(|a| AppId::new(a).unwrap());
    let opened = |end: fn() -> End| {
        let mut opened = 0;
        let run = each(&apps, &|_| {}, &mut |_| {
            opened += 1;
            Err(end())
        });
        (opened, run.is_err())
    };
    assert_eq!(opened(|| End::This("нет заданий")), (2, false));
    assert_eq!(opened(|| End::All("чужое окно".to_owned())), (1, true));
}

#[test]
fn a_touch_of_the_mouse_costs_an_attempt_but_not_the_lesson() {
    let right = |user: &str| format!("set Ширина = {}\nsay Готово.\ndone\n", number(user));
    // Хозяин трогает мышь на разных шагах: до листа, перед строкой, при чтении итога, при уборке.
    for owner_in in 1..14 {
        let (said, pupils, over, waited) =
            lesson_beside(right, usize::MAX, Some(owner_in), &Judging::default());
        assert_eq!((over, waited), (None, 1), "{owner_in}: {said:#?}");
        let [p] = pupils.as_slice() else {
            panic!("{said:#?}");
        };
        assert_eq!(p.before.verdict, Verdict::Pass, "{owner_in}: {said:#?}");
        let after = p.after.as_ref().unwrap();
        assert!(after.verdict == Verdict::Pass && !after.brain, "{said:#?}");
        assert!(!said.iter().any(|l| l.contains("НЕВЕРНО")), "{said:#?}");
    }
}

#[test]
fn a_refused_step_comes_back_with_its_reason_and_the_same_try_goes_on() {
    let (said, pupils, over) = lesson(
        |user| {
            if user.contains("not executed") {
                assert!(user.contains("sheet itself"), "{user}");
                let from = user.rfind("ширину ").unwrap() + "ширину ".len();
                let n: String = user[from..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                return format!("set Ширина = {n}\ndone\n");
            }
            "press Плагины\ndone\n".to_owned()
        },
        usize::MAX,
    );
    assert_eq!(over, None);
    let p = &pupils[0];
    assert_eq!(p.before.verdict, Verdict::Pass, "{said:#?}");
    assert_eq!(p.learned, Some(1), "{said:#?}");
}
