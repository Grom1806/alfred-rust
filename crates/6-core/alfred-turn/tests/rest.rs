//! «Открой блокнот и …»: программу открывает код, остаток во второй раз тоже делает он.

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin, ProtectionLevel};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{
    FinalMode, Learned, SkillBook, SkillRun, TurnConfig, TurnEngine, TurnInput, TurnReply,
};

const OWNER: Origin = Origin::Owner {
    channel: Channel::Text,
};
const WHOLE: &str = "открой блокнот и наведи порядок";
const REST: &str = "наведи порядок";

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

struct Rig {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    hands: Arc<FakeUiHands>,
}

/// Блокнот открыт, но впереди Хром.
fn rig(book: SkillBook) -> Rig {
    let d = FakeDesktop::new();
    for a in ["notepad", "chrome"] {
        d.install(app(a), LaunchScript::OpensWindowAfter { polls: 1 });
        d.set_foreground(d.add_window(app(a)));
    }
    let hands = Arc::new(FakeUiHands::new());
    let button = UiElement::new(vec![5, 1].into(), "Параметры", UiRole::Button, true);
    hands.add(button, UiScript::Done);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_skills(book);
    Rig { e, hands }
}

impl Rig {
    /// Код делает начало просьбы, остаток ищется среди выученного.
    fn ask(&mut self, whole: &str) -> SkillRun {
        let cancel = CancelToken::new();
        let input = TurnInput {
            text: whole,
            origin: OWNER,
        };
        let reply: TurnReply = self.e.handle(input, &cancel);
        let Some(rest) = reply.for_brain(whole) else {
            unreachable!("остатка нет: {reply:?}")
        };
        self.e.run_skill_rest((whole, rest), &reply, OWNER, &cancel)
    }

    /// Мозг доделывает остаток.
    fn brain(&mut self, rest: &str, lines: &str) -> Option<Learned> {
        self.e.screen_context_for(rest);
        let plan = self.e.run_plan([lines], false, &CancelToken::new());
        self.e.learn_rest(rest, &plan)
    }

    fn to_chrome(&self) {
        let d = self.e.executor().desktop();
        d.set_foreground(d.add_window(app("chrome")));
    }
}

#[test]
fn a_request_begun_by_code_is_finished_from_memory_next_time() {
    let mut r = rig(SkillBook::in_memory());
    assert_eq!(r.ask(WHOLE), SkillRun::Miss);
    let learned = r.brain(REST, "press Параметры\ndone\n");
    assert_eq!(learned, Some(Learned::New));
    r.to_chrome();
    let again = r.ask(WHOLE);
    assert!(matches!(again, SkillRun::Done(_)), "{again:?}");
    assert_eq!(r.hands.invoked().len(), 2);
    // Без начала фразы остаток мог бы значить другое.
    let alone = r.e.run_skill(REST, &CancelToken::new());
    assert_eq!(alone, SkillRun::Miss);
}

/// Выученное в программе отдельной просьбой годится и сразу после её открытия. С сайтом так
/// нельзя: просьба сама по себе искала бы не на нём.
#[test]
fn a_deed_known_in_the_program_follows_its_opening_but_not_a_site() {
    let mut book = SkillBook::in_memory();
    for app in ["notepad", "chrome"] {
        let known = book.learn(REST, app, &["press Параметры"], 1);
        assert!(known.is_ok());
    }
    let mut r = rig(book);
    let run = r.ask(WHOLE);
    assert!(matches!(run, SkillRun::Done(_)), "{run:?}");
    r.to_chrome();
    assert_eq!(r.ask("открой ютуб и наведи порядок"), SkillRun::Miss);
}

/// Способ сорвался: мозг узнаёт сделанное, а его доделка всей просьбой не считается.
#[test]
fn a_broken_way_is_told_to_the_brain_and_its_tail_is_not_learned() {
    let mut book = SkillBook::in_memory();
    let way = ["press Параметры", "press Нет такой кнопки"];
    assert!(book.learn(WHOLE, "notepad", &way, 1).is_ok());
    let mut r = rig(book);
    let run = r.ask(WHOLE);
    assert!(matches!(run, SkillRun::Failed(_)), "{run:?}");
    let screen = r.e.screen_context_for(REST).full;
    assert!(screen.contains("press Параметры\n"), "{screen}");
    let plan =
        r.e.run_plan(["press Параметры\ndone\n"], false, &CancelToken::new());
    assert_eq!(r.e.learn_rest(REST, &plan), None);
}
