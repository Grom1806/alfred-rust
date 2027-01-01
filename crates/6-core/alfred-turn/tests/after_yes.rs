//! Вопрос хозяину посреди дела мозга: что делается после «да».

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin, ProtectionLevel};
use alfred_exec::{CancelToken, FakeWeb, ManualClock, MemoryIntentLog};
use alfred_turn::{PlanReply, Rounds, SkillRun, TurnConfig, TurnEngine, TurnInput, TurnReply};

const OWNER: Origin = Origin::Owner {
    channel: Channel::Text,
};
const TASK: &str = "закончи покупку и вернись к началу списка";

struct Rig {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    hands: Arc<FakeUiHands>,
}

impl Rig {
    /// Хозяин попросил [`TASK`], и мозг взялся за дело.
    fn new() -> Self {
        Self::asked(TASK)
    }

    /// То же с другой просьбой.
    fn asked(task: &str) -> Self {
        let app = AppId::new("notepad").unwrap_or_else(|| unreachable!("имя в тесте верное"));
        let d = FakeDesktop::new();
        d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
        let w = d.add_window(app);
        d.set_foreground(w);
        d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
        let hands = Arc::new(FakeUiHands::new());
        for (id, name) in [(1, "Далее"), (2, "Оплатить"), (3, "Назад")] {
            let button = UiElement::new([9, id].into(), name, UiRole::Button, true);
            hands.add(button, UiScript::Done);
        }
        let cfg = TurnConfig {
            protection: ProtectionLevel::Free,
            ..TurnConfig::default()
        };
        let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
            .with_web(Arc::new(FakeWeb::new().with_page("Курс 90.")))
            .with_hands(Arc::<FakeUiHands>::clone(&hands));
        let mut rig = Self { e, hands };
        rig.say(task);
        rig
    }

    fn say(&mut self, text: &str) -> TurnReply {
        let input = TurnInput {
            text,
            origin: OWNER,
        };
        self.e.handle(input, &CancelToken::new())
    }

    /// Ответ мозга, каким его кусками отдаёт поток; о конце дела цикл сообщает движку.
    fn plan(&mut self, chunks: &[&str]) -> PlanReply {
        let mut rounds = Rounds::default();
        self.e.screen_context_for(TASK);
        let cancel = CancelToken::new();
        let plan = self.e.run_round(chunks, &mut rounds, &cancel, &mut |_| {});
        self.e.deed_waits((TASK, TASK), &rounds);
        self.e.checkpoint_round(TASK, &rounds, &plan, true);
        plan
    }

    /// Что из просьбы достанется мозгу после ответа хозяина.
    fn left(&mut self, answer: &str) -> Option<String> {
        let reply = self.say(answer);
        let whole = self.e.whole(answer);
        let rest = reply.for_brain(&whole)?.to_owned();
        let run = self
            .e
            .run_skill_rest((&whole, &rest), &reply, OWNER, &CancelToken::new());
        assert_eq!(run, SkillRun::Miss);
        Some(rest)
    }

    /// Нажатые кнопки по порядку.
    fn pressed(&self) -> Vec<i32> {
        let ids = self.hands.invoked();
        ids.iter().filter_map(|id| id.last().copied()).collect()
    }
}

/// «Да» исполняло только спрошенный шаг, а строки мозга после него пропадали.
#[test]
fn the_brain_does_the_rest_after_yes() {
    // Остаток ответа мог ещё не прийти.
    let whole: &[&str] = &["press Далее\npress Оплатить\npress Назад\ndone\n"];
    let pieces: &[&str] = &[
        "press Далее\npress Опла",
        "тить\nsay Готово.\npre",
        "ss Назад",
    ];
    for chunks in [whole, pieces] {
        let mut r = Rig::new();
        let asked = r.plan(chunks);
        assert!(asked.pending_consent.is_some(), "{asked:?}");
        assert_eq!(r.pressed(), [1]);
        assert_eq!(r.left("да").as_deref(), Some(TASK));
        assert_eq!(r.pressed(), [1, 2]);

        let resume =
            r.e.checkpoint_resume(TASK)
                .unwrap_or_else(|| unreachable!("дело не кончено"));
        assert_eq!((&*resume.request, &*resume.words), (TASK, TASK));
        let told = &resume.screen_block;
        assert!(
            told.contains("press Далее - ") && told.contains("press Оплатить - done"),
            "{told}"
        );
        assert!(!told.contains("Назад"), "{told}");
        // Подписи с прежнего экрана чужие и после «да».
        assert!(resume.seen.contains("Назад"), "{}", resume.seen);
        assert!(r.e.checkpoint_resume(TASK).is_none(), "один раз");

        // Согласие было на один шаг: второй такой же спрашивает снова, и дело помнит всё сделанное.
        let again = r.plan(&["press Назад\npress Оплатить\nlook\n"]);
        assert!(again.pending_consent.is_some(), "{again:?}");
        assert_eq!(r.pressed(), [1, 2, 3]);
        assert!(r.left("да").is_some());
        let resume =
            r.e.checkpoint_resume(TASK)
                .unwrap_or_else(|| unreachable!());
        assert_eq!(
            resume.screen_block.matches("press Оплатить - done").count(),
            2
        );
        assert!(resume.screen_block.contains("press Далее - "));
    }
}

/// Мозга не зовут, если делать больше нечего, хозяин отказался или сказал другое.
#[test]
fn nothing_is_left_without_yes_or_without_steps() {
    let mut r = Rig::new();
    assert!(
        r.plan(&["press Оплатить\nsay Оплатил.\n", "done\n"])
            .pending_consent
            .is_some()
    );
    assert_eq!(r.left("да"), None);
    assert_eq!(r.pressed(), [2]);
    assert!(r.e.checkpoint_resume(TASK).is_none());

    for answer in ["нет", "который час"] {
        let mut r = Rig::new();
        r.plan(&["press Оплатить\npress Назад\n"]);
        for said in [answer, "да"] {
            let _ = r.left(said);
            assert!(r.pressed().is_empty(), "{answer}, {said}");
            assert!(r.e.checkpoint_resume(TASK).is_none(), "{answer}, {said}");
        }
    }
}

/// «Повтори» продлевает только сам вопрос, а просроченный не выдаёт за живой.
#[test]
fn a_question_said_again_waits_again_unless_it_is_stale() {
    const ASKED: &str = "Нажать «Оплатить»? Скажите «да».";
    let late = std::time::Duration::from_secs(20);
    let mut r = Rig::new();
    r.plan(&["press Оплатить\n"]);
    r.e.executor().clock().advance(late);
    assert!(r.e.repeat_question(ASKED));
    // Повторено другое: вопрос ждёт столько, сколько ждал.
    r.e.executor().clock().advance(late);
    assert!(r.e.repeat_question("Таймер закончился."));
    r.e.executor().clock().advance(late);
    assert!(!r.e.repeat_question(ASKED));
}

/// Мозг прочитал ответ из интернета, а «да» хозяина на вопрос о его же просьбе остаётся в силе.
#[test]
fn yes_counts_after_a_foreign_text() {
    let task = "узнай курс евро и потом нажми оплатить";
    let mut rig = Rig::asked(task);
    let (mut rounds, stop) = (Rounds::default(), CancelToken::new());
    rig.e.screen_context_for(task);
    for lines in ["lookup курс евро\n", "press Оплатить\ndone\n"] {
        rig.e.run_round([lines], &mut rounds, &stop, &mut |_| {});
        rig.e.screen_context_round(task, &rounds);
    }
    assert!(rig.pressed().is_empty() && rig.e.awaiting_consent());
    rig.say("да");
    assert_eq!(rig.pressed(), [2]);
}
