//! Дело мышью в программе, которая не называет ни одной кнопки: снимки, круги, вопрос хозяину.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alfred_desktop::{
    Desktop as _, FakeDesktop, FakeUiHands, LaunchScript, MOUSE_TAKEN, UiRect, WindowEyes,
    WindowFrame,
};
use alfred_domain::{
    ActionKind, AppId, Channel, MouseDo, Origin, ProtectionLevel, TurnEvent, WindowRef,
};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{PlanReply, Rounds, TurnConfig, TurnEngine, TurnInput, TurnReply};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const SIDE: i32 = 200;

/// Окно 200×200: сетка точек, а после работы мыши ещё и мазок. `silent`: мышь ничего не меняет.
struct Canvas {
    hands: Arc<FakeUiHands>,
    silent: AtomicBool,
}

impl WindowEyes for Canvas {
    fn picture(&self, _: &WindowFrame) -> Option<Vec<u8>> {
        Some(vec![7])
    }

    fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
        let done = if self.silent.load(Ordering::Relaxed) {
            0
        } else {
            i32::try_from(self.hands.moused().len()).unwrap_or(0)
        };
        let ink = |x: i32, y: i32| x % 9 == 0 && y % 7 == 0 || y < done * 3 && x < 40;
        let cells = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
        Some(WindowFrame {
            rect: UiRect {
                left: 0,
                top: 0,
                right: SIDE,
                bottom: SIDE,
            },
            width: usize::try_from(SIDE).unwrap_or(0),
            bgrx: cells
                .flat_map(|(x, y)| if ink(x, y) { [20; 4] } else { [230; 4] })
                .collect(),
        })
    }
}

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

/// Впереди `program` с листом и без единой названной кнопки.
fn engine(program: &str, opens: LaunchScript) -> (Engine, Arc<FakeUiHands>, Arc<Canvas>) {
    let d = FakeDesktop::new();
    d.install(app("notepad"), opens);
    let w = d.add_window(app(program));
    d.set_foreground(w);
    d.set_title(w, "Рисунок")
        .set_exe(w, &format!("{program}.exe"));
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_drag();
    let canvas = Arc::new(Canvas {
        hands: Arc::clone(&hands),
        silent: AtomicBool::new(false),
    });
    let cfg = TurnConfig {
        protection: ProtectionLevel::Normal,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_eyes(Arc::<Canvas>::clone(&canvas));
    (e, hands, canvas)
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

fn round(e: &mut Engine, rounds: &mut Rounds, lines: &str) -> PlanReply {
    e.run_round([lines], rounds, &CancelToken::new(), &mut |_| {})
}

const TASK: &str = "нарисуй домик";

/// Первый круг кончается просьбой о снимке, дальше снимок приходит сам после каждого шага: где имён
/// нет, слова на экране не меняются никогда, и «шаг не сработал» по ним было бы неправдой.
#[test]
fn every_step_by_the_mouse_brings_a_new_picture() {
    let (mut e, hands, _) = engine("krita", LaunchScript::NothingAppears);
    let mut rounds = Rounds::default();
    say(&mut e, TASK);
    e.screen_context_for(TASK);
    assert!(round(&mut e, &mut rounds, "look image\n").more);
    e.screen_context_round(TASK, &rounds);
    for lines in [
        "click 300 300 кисть\ndrag 200 600 > 800 600 > 500 300 крыша\nlook\n",
        "right 500 500 крыша\nlook\n",
    ] {
        let r = round(&mut e, &mut rounds, lines);
        assert!(r.more, "{r:?}");
        let screen = e
            .screen_context_round(TASK, &rounds)
            .unwrap_or_else(|| unreachable!("окно наше"));
        assert!(screen.image.is_some(), "{lines}");
        assert!(
            !screen.full.contains("the same as before"),
            "{}",
            screen.full
        );
    }
    let done: Vec<MouseDo> = hands.moused().iter().map(|m| m.0).collect();
    assert_eq!(done, [MouseDo::Click, MouseDo::Drag, MouseDo::Right]);
}

/// В рисунке штрихов больше, чем обычных шагов в одном ответе: все они идут подряд, без круга на
/// каждые восемь. Дела вне окна впереди сверх потолка по-прежнему ждут следующего круга.
#[test]
fn a_drawing_of_many_strokes_goes_in_one_answer() {
    let (mut e, hands, _) = engine("krita", LaunchScript::NothingAppears);
    let mut rounds = Rounds::default();
    say(&mut e, TASK);
    e.screen_context_for(TASK);
    assert!(round(&mut e, &mut rounds, "look image\n").more);
    e.screen_context_round(TASK, &rounds);
    let mut plan: Vec<String> = (1..=14)
        .map(|n| format!("drag {0} 200 > {0} 800 доска {n}\n", n * 60))
        .collect();
    plan.push("open notepad\n".to_owned());
    let r = round(&mut e, &mut rounds, &plan.concat());
    assert_eq!(hands.moused().len(), 14, "{r:?}");
    assert!(r.more, "{r:?}");
}

/// Клетка уже выбрана: щелчок по ней ничего не меняет, но остаток плана делается, а мозг узнаёт, что
/// перемены не было. Протяжка без следа план останавливает.
#[test]
fn a_silent_click_keeps_the_plan_and_a_silent_stroke_does_not() {
    let (mut e, hands, canvas) = engine("krita", LaunchScript::NothingAppears);
    canvas.silent.store(true, Ordering::Relaxed);
    let mut rounds = Rounds::default();
    say(&mut e, TASK);
    e.screen_context_for(TASK);
    round(&mut e, &mut rounds, "look image\n");
    e.screen_context_round(TASK, &rounds);
    let plan = "click 300 300 клетка\ndrag 200 600 > 800 600 пол\nclick 400 400 дверь\n";
    let r = round(&mut e, &mut rounds, plan);
    assert!(r.more, "{r:?}");
    assert_eq!(hands.moused().len(), 2);
    let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
    let screen = screen.unwrap_or_default();
    assert!(
        screen.contains("клетка - done, but the window shows no change"),
        "{screen}"
    );
    assert!(
        screen.contains("пол - the mouse did it, but the window shows no change"),
        "{screen}"
    );
}

/// Мышь взял хозяин: дело кончается, и он слышит почему. Место накрыло чужое окно: мозг смотрит
/// снова. Остаток плана не идёт ни там, ни там: начатый штрих мог лечь наполовину.
#[test]
fn an_interrupted_stroke_ends_the_plan() {
    for (why, more) in [
        (MOUSE_TAKEN, false),
        ("окно закрыто другим или не впереди", true),
    ] {
        let (mut e, hands, _) = engine("krita", LaunchScript::NothingAppears);
        let mut rounds = Rounds::default();
        say(&mut e, TASK);
        e.screen_context_for(TASK);
        round(&mut e, &mut rounds, "look image\n");
        e.screen_context_round(TASK, &rounds);
        hands.halt_mouse(why);
        let plan = "drag 200 600 > 800 600 пол\nclick 400 400 дверь\nlook\n";
        let r = round(&mut e, &mut rounds, plan);
        assert_eq!(hands.moused().len(), 1, "{r:?}");
        assert_eq!(r.more, more, "{r:?}");
        assert_eq!(r.text.contains(why), !more, "{r:?}");
    }
}

/// Хозяин сам назвал программу, и она молчит о своих кнопках: снимок приходит с первым же экраном.
#[test]
fn the_program_the_owner_opened_is_shown_at_once() {
    let (mut e, _, _) = engine("krita", LaunchScript::OpensWindowAfter { polls: 1 });
    assert!(e.screen_context_for(TASK).image.is_none());
    let asked = "открой блокнот и сделай красиво";
    let r = say(&mut e, asked);
    let rest = r.for_brain(asked).unwrap_or_default().to_owned();
    assert!(!rest.is_empty(), "{r:?}");
    let d = e.executor().desktop();
    let opened = d.find_app(&app("notepad")).unwrap_or_default();
    let w = opened.first().copied().unwrap_or(WindowRef::NONE);
    d.set_foreground(w);
    d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
    let screen = e.screen_context_for(&rest);
    assert!(screen.image.is_some(), "{}", screen.full);
    assert!(!screen.full.contains("покажет окно с номерами"));
}

/// Программа открывается дольше, чем ждут руки: просьба не пропадает, мозг получает её целиком. И без
/// дела в программе он сперва посмотрит, что на экране: окно могло прийти после срока.
#[test]
fn a_slow_start_does_not_lose_the_request() {
    let (mut e, _, _) = engine("krita", LaunchScript::NothingAppears);
    let asked = "открой блокнот и нарисуй домик";
    let r = say(&mut e, asked);
    assert!(!r.text.is_empty(), "{r:?}");
    assert_eq!(r.for_brain(asked), Some(asked), "{r:?}");
    let screen = e.screen_context_for(asked);
    assert!(
        screen.full.contains("has not opened yet"),
        "{}",
        screen.full
    );
    let bare = "открой блокнот";
    let r = say(&mut e, bare);
    assert_eq!(r.for_brain(bare), Some(bare), "{r:?}");
    let screen = e.screen_context_for(bare).full;
    assert!(screen.contains("look at the screen first"), "{screen}");
}

/// «Нарисуй …» перед программой, где рисуют, решает мозг, и отдельная картинка с первого раза не
/// получается: рисовать просили здесь.
#[test]
fn a_drawing_stays_in_the_program_in_front() {
    let (mut e, _, _) = engine("krita", LaunchScript::NothingAppears);
    assert!(say(&mut e, TASK).needs_brain);
    e.screen_context_for(TASK);
    let mut rounds = Rounds::default();
    let r = round(&mut e, &mut rounds, "draw домик\n");
    assert!(r.more && r.text.is_empty(), "{r:?}");
    let drew = |r: &PlanReply| {
        r.events.iter().any(|e| {
            matches!(
                e,
                TurnEvent::Intent {
                    kind: ActionKind::Draw { .. },
                    ..
                }
            )
        })
    };
    assert!(!drew(&r));
    let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
    assert!(screen.is_some_and(|s| s.contains("@ krita")));
    // Написал снова: значит, нужна и правда отдельная.
    assert!(drew(&round(&mut e, &mut rounds, "draw домик\n")));
}

/// Опасное место спрашивается, а «да» приходит, когда дело уже кончилось: нажимается то место, о
/// котором спросили.
#[test]
fn yes_presses_the_place_the_owner_was_asked_about() {
    for (answer, pressed) in [("да", 1), ("нет", 0)] {
        let (mut e, hands, _) = engine("krita", LaunchScript::NothingAppears);
        let mut rounds = Rounds::default();
        say(&mut e, TASK);
        e.screen_context_for(TASK);
        round(&mut e, &mut rounds, "look image\n");
        e.screen_context_round(TASK, &rounds);
        let r = round(&mut e, &mut rounds, "click 300 300 Отправить\n");
        assert!(r.pending_consent.is_some(), "{r:?}");
        assert!(r.text.contains("«Отправить»"), "{r:?}");
        e.end_rounds();
        assert_eq!(hands.moused().len(), 0);
        let r = say(&mut e, answer);
        assert_eq!(hands.moused().len(), pressed, "{answer}: {r:?}");
    }
}
