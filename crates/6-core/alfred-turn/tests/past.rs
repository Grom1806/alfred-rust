//! «Что мы делали вчера» и «на чём я остановился»: отвечает код, оборванное дело остаётся.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use alfred_desktop::{FakeDesktop, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin, PaneOp};
use alfred_exec::{
    CancelToken, DiaryLine, FakeMemory, ManualClock, MemoryIntentLog, OpenWindow, OwnName,
    OwnWindows, Past, PastDeed, Shown,
};
use alfred_turn::{Rounds, TurnConfig, TurnEngine, TurnInput, TurnReply};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const TASK: &str = "пройди мастер до конца";
const LEFT: &str = "на чём я остановился";
/// Кнопок хватает на долгое дело: короткое точки продолжения не заводит.
const STEPS: u32 = 12;

fn engine() -> (Engine, Arc<FakeMemory>) {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное")));
    d.set_foreground(w);
    d.set_title(w, "Мастер").set_exe(w, "notepad.exe");
    let hands = Arc::new(FakeUiHands::new());
    for i in 1..=STEPS {
        let name = format!("Шаг {i}");
        let button = UiElement::new([9, i.cast_signed()].into(), &name, UiRole::Button, true);
        hands.add(button, UiScript::Done);
    }
    let memory = Arc::new(FakeMemory::new());
    let e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_memory(Arc::<FakeMemory>::clone(&memory));
    (e, memory)
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    let origin = Origin::Owner {
        channel: Channel::Text,
    };
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

fn deed(said: &str, when: &str, failed: bool) -> PastDeed {
    PastDeed {
        said: said.to_owned(),
        when: when.to_owned(),
        failed,
    }
}

#[test]
fn the_past_is_told_by_code_and_an_unfinished_deed_stays() {
    let (mut e, memory) = engine();
    let mut past = Past {
        when: "вчера".to_owned(),
        total: 9,
        hours: Some(("10:05".to_owned(), "18:20".to_owned())),
        deeds: vec![
            deed("собери таблицу", "в 10:05", false),
            deed("переведи договор", "в 18:20", true),
        ],
        ..Past::default()
    };
    memory.set_past("итоги", past.clone());
    let r = say(&mut e, "итоги");
    assert_eq!(
        r.text,
        "Вчера у меня записано 9 ваших просьб, с 10:05 до 18:20. Главные: «собери таблицу», \
         «переведи договор» (не вышло)."
    );
    assert!(!r.needs_brain && r.for_brain("итоги").is_none());
    past.deeds.clear();
    memory.set_past("итоги", past.clone());
    assert!(
        say(&mut e, "итоги")
            .text
            .starts_with("Вчера ваших дел у меня не записано.")
    );

    past = Past {
        left_off: true,
        till_now: true,
        total: 1,
        deeds: vec![deed("собери таблицу", "вчера в 10:05", false)],
        ..Past::default()
    };
    memory.set_past(LEFT, past);
    assert_eq!(
        say(&mut e, LEFT).text,
        "Последнее дело было вчера в 10:05: «собери таблицу»."
    );
    // Дело мозга оборвалось: о нём и речь, и «продолжи» после вопроса его находит.
    cut_off(&mut e, TASK);
    for _ in 0..2 {
        let told = say(&mut e, LEFT).text;
        assert!(told.contains(TASK) && told.contains("«продолжи»"), "{told}");
    }
    assert!(e.checkpoint_resume("продолжи").is_some());

    // Просьба с паролем вслух не читается.
    let (mut e, memory) = engine();
    memory.set_past(
        LEFT,
        Past {
            left_off: true,
            till_now: true,
            ..Past::default()
        },
    );
    cut_off(&mut e, "пройди мастер, пароль зимадуб");
    let told = say(&mut e, LEFT).text;
    assert!(
        !told.contains("зимадуб") && told.contains("«продолжи»"),
        "{told}"
    );
}

/// «Где мы бросили» и «давай дальше то дело» код не понял и закрыл прежнее дело как при новой
/// просьбе. Мозг узнал в них умение, и дело снова на месте.
#[test]
fn an_unfinished_deed_comes_back_when_the_brain_knows_the_question() {
    let (mut e, memory) = engine();
    let past = Past {
        left_off: true,
        till_now: true,
        ..Past::default()
    };
    memory.set_past(LEFT, past);
    cut_off(&mut e, TASK);
    let own = |e: &mut Engine, said: &str, plan: &str| {
        assert!(say(e, said).needs_brain);
        let mut rounds = Rounds::default().with_own();
        let r = e.run_round([plan], &mut rounds, &CancelToken::new(), &mut |_| {});
        e.checkpoint_round(said, &rounds, &r, true);
        rounds.take_own().unwrap_or_default()
    };
    let phrase = own(&mut e, "на каком месте мы бросили", "own did last\n");
    let told = say(&mut e, &phrase).text;
    assert!(told.contains(TASK), "{told}");
    let phrase = own(&mut e, "вернись к тому делу", "own resume\n");
    assert!(say(&mut e, &phrase).needs_brain);
    let resumed = e.checkpoint_resume(&phrase).map(|r| r.request);
    assert_eq!(resumed.as_deref(), Some(TASK));
    // Настоящая новая просьба дело закрывает.
    say(&mut e, "нарисуй дом");
    say(&mut e, "покажи дом");
    let next = e.checkpoint_resume("продолжи").map(|r| r.request);
    assert!(!next.is_some_and(|r| r.contains(TASK)));
}

/// Мозг взялся за долгое дело и не закончил его.
fn cut_off(e: &mut Engine, task: &str) {
    say(e, task);
    let mut rounds = Rounds::default();
    e.screen_context_for(task);
    for i in 1..=STEPS {
        let line = format!("press Шаг {i}\n");
        e.run_round(
            [line.as_str()],
            &mut rounds,
            &CancelToken::new(),
            &mut |_| {},
        );
    }
    assert!(e.has_checkpoint());
}

/// Окно собирает код: просьбы и чем они кончились, новые первыми. На диск его содержимое не идёт.
#[test]
fn the_diary_window_shows_requests_and_how_they_ended() {
    #[derive(Default)]
    struct Windows(std::sync::Mutex<Vec<String>>);
    impl OwnWindows for Windows {
        fn run(&self, op: &PaneOp, _: Duration) -> Shown {
            if let PaneOp::Build(plan) = op {
                let mut built = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                built.push(plan.as_str().to_owned());
            }
            Shown::Opened("Журнал".into())
        }
        fn names(&self) -> Vec<OwnName> {
            Vec::new()
        }
        fn has_last(&self) -> bool {
            false
        }
        fn show_brain(&self, _: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
            Vec::new()
        }
        fn forgot(&self, _: alfred_pocket::Part) {}
        fn open(&self) -> Vec<OpenWindow> {
            Vec::new()
        }
        fn press_for_him(&self, _: &str) {}
    }
    let (e, memory) = engine();
    let windows = Arc::new(Windows::default());
    let mut e = e.with_own_windows(Arc::<Windows>::clone(&windows));
    for (said, end) in [
        ("закрой диспетчер задач", "не вышло: не получилось"),
        ("открой хром", ""),
    ] {
        memory.add_diary(DiaryLine {
            when: "сегодня в 22:05".to_owned(),
            said: said.to_owned(),
            end: end.to_owned(),
        });
    }
    let r = say(&mut e, "покажи журнал");
    assert!(!r.needs_brain, "{r:?}");
    let built = windows.0.lock().unwrap_or_else(PoisonError::into_inner);
    let plan = built.join("");
    let rows = r#"[["сегодня в 22:05","открой хром","сделано"],["сегодня в 22:05","закрой диспетчер задач","не вышло: не получилось"]]"#;
    assert!(plan.contains(rows), "{plan}");
    assert!(plan.contains(r#""passing":true"#), "{plan}");
}
