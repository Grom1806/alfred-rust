//! Листок в живом деле: где идёт шаг, что записано, что закрыто и какая строка уходит.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use alfred_desktop::{
    FakeDesktop, FakeUiHands, LaunchScript, OpenText, UiElement, UiRole, UiScript,
};
use alfred_domain::{AppId, Origin, ProtectionLevel, WindowRef};
use alfred_knowledge::Bank;
use alfred_turn::leaf::{Deed, Leaves, Place, Places, brief};
use alfred_turn::{
    CancelToken, FinalMode, LeafNews, ManualClock, MemoryIntentLog, PlanReply, Rounds, TurnConfig,
    TurnEngine, TurnInput,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

struct Rig {
    e: Engine,
    hands: Arc<FakeUiHands>,
    window: WindowRef,
    leaves: Leaves,
    deeds: Arc<Mutex<Vec<Vec<Deed>>>>,
}

fn element(id: i32, name: &str, role: UiRole) -> UiElement {
    UiElement::new(vec![9, id].into_boxed_slice(), name, role, true)
}

/// Впереди программа `app` с окном `title`: кнопка «Списать», список с человеком.
fn rig(app: &str, title: &str) -> Rig {
    let app = AppId::new(app).unwrap();
    let d = FakeDesktop::new();
    d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let window = d.add_window(app.clone());
    d.set_foreground(window);
    d.set_title(window, title)
        .set_exe(window, &format!("{}.exe", app.as_str()));
    let hands = Arc::new(FakeUiHands::new());
    hands.add(element(1, "Списать", UiRole::Button), UiScript::Done);
    hands.add(element(2, "Лена Орлова", UiRole::ListItem), UiScript::Done);
    let dir = std::env::temp_dir().join(format!(
        "alfred-leaves-{}-{}",
        std::process::id(),
        window_id(title)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let leaves = Leaves::new(Bank::at(&dir).unwrap());
    let deeds = Arc::new(Mutex::new(Vec::new()));
    let inbox = Arc::clone(&deeds);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_leaves(leaves.clone(), Places::default(), move |news| {
            if let LeafNews::Study(one) = news {
                inbox.lock().unwrap().push(one);
            }
        });
    Rig {
        e,
        hands,
        window,
        leaves,
        deeds,
    }
}

fn window_id(title: &str) -> usize {
    title.bytes().map(usize::from).sum()
}

impl Rig {
    /// Просьба `task` целиком, ответ мозга `lines`. Возвращает первый экран.
    fn ask(&mut self, task: &str, lines: &str) -> (String, PlanReply) {
        let stop = CancelToken::new();
        let origin = Origin::OWNER_VOICE;
        self.e.handle(TurnInput { text: task, origin }, &stop);
        let screen = self.e.screen_context_for(task).full;
        let mut rounds = Rounds::default();
        let reply = self.e.run_round([lines], &mut rounds, &stop, &mut |_| {});
        self.e.end_rounds();
        self.e.checkpoint_round(task, &rounds, &reply, !reply.more);
        (screen, reply)
    }

    fn shows(&self, text: &str) {
        let text = OpenText {
            text: text.into(),
            selected: false,
            cut: false,
        };
        self.hands.set_open_text(self.window, text);
    }

    fn studied(&self) -> Vec<Vec<Deed>> {
        std::mem::take(&mut self.deeds.lock().unwrap())
    }
}

const DONE: &str = "press Списать\nneed text = Списано\ndone\n";

/// Ответ разбора с одной строкой о программе `prog`.
fn line(prog: &str, text: &str, quote: &str) -> String {
    format!(
        r#"[{{"prog":"{prog}","kind":"порядок","line":"{text}","seen":[{{"id":"а1","quote":"{quote}"}}]}}]"#
    )
}

#[test]
fn a_proven_deed_is_studied_once_and_the_leaf_comes_back() {
    let mut r = rig("sklad", "Склад");
    r.shows("Списано");
    r.ask("спиши гайки", "press Списать\ndone\n");
    assert!(r.studied().is_empty(), "без доказательства учиться нечему");
    let (_, reply) = r.ask("спиши гайки", DONE);
    assert!(!reply.more, "{reply:?}");
    let deeds = r.studied().remove(0);
    let text = brief(&deeds, &Places::default(), &r.leaves).unwrap();
    assert!(text.contains("press Списать  →  "), "{text}");
    // То же самое второй раз не разбирают.
    r.ask("спиши гайки", DONE);
    assert!(r.studied().is_empty());

    let said = text.split("press Списать  →  ").nth(1).unwrap();
    let quote: String = said.lines().next().unwrap().chars().take(20).collect();
    // Второе дело с отметкой «б»: чётное.
    let learn = |text: &str| {
        let reply = line("sklad", text, quote.trim()).replace("а1", "б1");
        r.leaves.learn(&deeds, &Places::default(), &reply).unwrap()
    };
    assert_eq!(learn("Лена Орлова списывает кнопкой").kept, 0);
    assert_eq!(learn("открой строку: лена орлова первая").kept, 0);
    assert_eq!(learn("списание кнопкой «Списать»").kept, 1);

    // Теперь листок на первом экране, а гладкое дело только подтверждает строку.
    let (screen, _) = r.ask("спиши болты", DONE);
    assert!(screen.contains("списание кнопкой «Списать»"), "{screen}");
    assert!(r.studied().is_empty());
    let place = Place::app("sklad", "sklad", "");
    assert_eq!(r.leaves.get(&place).unwrap().lines[0].helped, 1);

    let origin = Origin::OWNER_VOICE;
    let text = "что ты знаешь про sklad?";
    let told = r.e.handle(TurnInput { text, origin }, &CancelToken::new());
    assert!(told.text.contains("Списать"), "{}", told.text);

    // Кнопки больше нет: строка подвела дважды и ушла.
    r.hands.clear();
    r.ask("спиши шайбы", "press Списать\n");
    assert_eq!(r.leaves.get(&place).unwrap().lines[0].failed, 1);
    r.ask("спиши шайбы", "press Списать\n");
    assert!(r.leaves.get(&place).is_none());
}

#[test]
fn a_step_belongs_to_the_program_it_was_made_in() {
    let mut r = rig("sklad", "Склад 2");
    r.shows("Списано");
    let calc = AppId::new("calculator").unwrap();
    let desk = r.e.executor().desktop();
    desk.install(calc.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    r.window = desk.add_window(calc);
    desk.set_title(r.window, "Калькулятор")
        .set_exe(r.window, "calculator.exe");
    r.shows("Списано");
    // Слова сказаны при складе, а программа открыта другая.
    r.ask(
        "спиши гайки",
        "open calc\npress Списать\nneed text = Списано\ndone\n",
    );
    let deeds = r.studied().remove(0);
    let only = |name: &str| brief(&deeds, &Places::parse(name), &r.leaves).unwrap_or_default();
    let (sklad, calc) = (only("sklad"), only("calculator"));
    assert!(!sklad.contains("ДЕЛО"), "{sklad}");
    assert!(
        calc.contains("open calc") && calc.contains("press Списать"),
        "{calc}"
    );
}

#[test]
fn a_bank_and_a_password_leave_no_record() {
    for (app, title, task) in [
        ("sklad", "Сбербанк Онлайн", "спиши гайки"),
        ("keepass", "База", "спиши гайки"),
        ("sklad", "Склад 3", "введи пароль от склада"),
    ] {
        let mut r = rig(app, title);
        r.shows("Списано");
        let (_, reply) = r.ask(task, DONE);
        assert!(r.studied().is_empty(), "{app} {title} {task}: {reply:?}");
    }
}

#[test]
fn the_owners_correction_removes_the_line_and_is_studied_first() {
    let mut r = rig("sklad", "Склад 4");
    r.shows("Списано");
    r.ask("спиши гайки", DONE);
    let deeds = r.studied().remove(0);
    let text = brief(&deeds, &Places::default(), &r.leaves).unwrap();
    let quote = text.split("press Списать  →  ").nth(1).unwrap();
    let quote: String = quote.lines().next().unwrap().chars().take(20).collect();
    let reply = line("sklad", "списание кнопкой «Списать»", quote.trim());
    assert_eq!(
        r.leaves
            .learn(&deeds, &Places::default(), &reply)
            .unwrap()
            .kept,
        1
    );
    r.ask("спиши болты", DONE);
    r.ask("не так, спиши шайбы", DONE);
    let place = Place::app("sklad", "sklad", "");
    assert!(r.leaves.get(&place).is_none());
    let deeds = r.studied().remove(0);
    let text = brief(&deeds, &Places::default(), &r.leaves).unwrap();
    assert!(
        text.contains("Человек поправил: «не так, спиши шайбы»"),
        "{text}"
    );
}
