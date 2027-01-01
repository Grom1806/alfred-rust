//! «Готово» только с доказательством: мозг пишет `need …`, код сам читает окно или файл. Рука,
//! которая соврала, пустого «готово» не даёт, а доказанное второй раз не рассматривают.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use alfred_desktop::{
    FakeDesktop, FakeUiHands, LaunchScript, OpenText, UiElement, UiRole, UiScript,
};
use alfred_domain::{AppId, CheckCode, EndedBy, Origin, ProtectionLevel, TurnEvent, WindowRef};
use alfred_exec::{ExecConfig, FakeFiles};
use alfred_turn::{
    CancelToken, FinalMode, Looked, ManualClock, MemoryIntentLog, PlanReply, Rounds, StepCheck,
    TurnConfig, TurnEngine, TurnInput,
};

/// Чем проверка кончается для хозяина, если доказать не вышло.
const NOT_SEEN: &str = "нужного результата не вижу";

/// Второй мозг, который смотрит на снимок и всем доволен; считает взгляды.
struct Look(Arc<AtomicUsize>);

impl StepCheck for Look {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        self.0.fetch_add(1, Ordering::Relaxed);
        Looked::Ok
    }
}

struct Deed {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    hands: Arc<FakeUiHands>,
    window: WindowRef,
    looks: Arc<AtomicUsize>,
    rounds: Rounds,
    task: &'static str,
}

/// Хозяин сказал `task`, впереди обычная программа с кнопкой «Далее».
fn deed(task: &'static str) -> Deed {
    let app = AppId::new("notepad").unwrap();
    let d = FakeDesktop::new();
    d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let window = d.add_window(app);
    d.set_foreground(window);
    d.set_title(window, "Без имени")
        .set_exe(window, "notepad.exe");
    let hands = Arc::new(FakeUiHands::new());
    let next = UiElement::new(vec![9, 1].into_boxed_slice(), "Далее", UiRole::Button, true);
    hands.add(next, UiScript::Done);
    let looks = Arc::new(AtomicUsize::new(0));
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig::default(),
        ..TurnConfig::default()
    };
    let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_files(Arc::new(FakeFiles::with_names(&["старый.txt"])))
        .with_check(Box::new(Look(Arc::clone(&looks))));
    let origin = Origin::OWNER_VOICE;
    e.handle(TurnInput { text: task, origin }, &CancelToken::new());
    e.screen_context_for(task);
    Deed {
        e,
        hands,
        window,
        looks,
        rounds: Rounds::default(),
        task,
    }
}

impl Deed {
    /// Что теперь написано в окне.
    fn shows(&self, text: &str) {
        let text = OpenText {
            text: text.into(),
            selected: false,
            cut: false,
        };
        self.hands.set_open_text(self.window, text);
    }

    fn round(&mut self, lines: &str) -> PlanReply {
        let stop = CancelToken::new();
        self.e
            .run_round([lines], &mut self.rounds, &stop, &mut |_| {})
    }

    fn screen(&mut self) -> String {
        let built = self.e.screen_context_round(self.task, &self.rounds);
        built.unwrap().full
    }

    fn looks(&self) -> usize {
        self.looks.load(Ordering::Relaxed)
    }
}

fn codes(reply: &PlanReply) -> Vec<CheckCode> {
    let code = |e: &TurnEvent| match e {
        TurnEvent::Checked { code, .. } => Some(*code),
        _ => None,
    };
    reply.events.iter().filter_map(code).collect()
}

#[test]
fn what_the_code_has_read_itself_needs_no_look() {
    // Нажатие руками не доказано: без `need` на окно смотрит второй мозг.
    let mut d = deed("листай дальше до второй страницы");
    d.shows("Страница 2");
    let reply = d.round("press Далее\nsay Готово\ndone\n");
    assert_eq!((d.looks(), codes(&reply)), (1, vec![CheckCode::Ok]));

    let mut d = deed("листай дальше до второй страницы");
    d.shows("Страница 2");
    let reply = d.round("press Далее\nneed text = Страница 2\nsay Готово\ndone\n");
    assert!(!reply.more && reply.text.contains("Готово"), "{reply:?}");
    assert_eq!((d.looks(), codes(&reply)), (0, vec![CheckCode::Proven]));
}

#[test]
fn a_lying_hand_gives_no_empty_ready() {
    let mut d = deed("листай дальше до второй страницы");
    d.shows("Страница 1");
    for lines in [
        "press Далее\nneed text = Страница 2\nsay Готово\ndone\n",
        "need text = «Страница 2»\nsay Готово\ndone\n",
    ] {
        let reply = d.round(lines);
        assert!(reply.more && !reply.text.contains("Готово"), "{reply:?}");
        assert_eq!(codes(&reply), [CheckCode::Unproven], "{lines}");
        let screen = d.screen();
        assert!(screen.contains("Страница 2"), "{screen}");
        assert!(screen.contains("not so"), "{screen}");
    }
    // Мозг стоит на своём, а доказательства всё нет: молчанием от него не отделаться.
    let last = d.round("say Готово\ndone\n");
    assert!(!last.more && last.text.contains(NOT_SEEN), "{last:?}");
    assert!(!last.text.contains("Готово"), "{last:?}");
    let by_check = |e: &TurnEvent| {
        matches!(
            e,
            TurnEvent::Ended {
                by: EndedBy::Check,
                ..
            }
        )
    };
    assert!(last.events.iter().any(by_check), "{last:?}");
    assert_eq!(d.looks(), 0);
}

#[test]
fn a_file_is_proven_by_the_disk_and_a_wrong_line_can_be_put_right() {
    let mut d = deed("запиши молоко в файл покупки");
    // Такого файла на диске нет, что бы ни сказала рука.
    let first = d.round("write_file покупки > downloads | молоко\nneed file продукты\ndone\n");
    assert!(first.more, "{first:?}");
    assert_eq!(codes(&first), [CheckCode::Unproven]);
    d.screen();
    // Мозг назвал не то имя и поправил строку: прежняя больше не мешает.
    let second = d.round("need file покупки\nsay Записал\ndone\n");
    assert!(
        !second.more && second.text.contains("Записал"),
        "{second:?}"
    );
    assert_eq!(codes(&second), [CheckCode::Proven]);
}

#[test]
fn a_field_is_read_and_its_value_goes_back_to_the_brain() {
    let mut d = deed("поставь в поле итог 120");
    let total = UiElement::new(vec![9, 2].into_boxed_slice(), "Итог", UiRole::Edit, true);
    d.hands.add(total, UiScript::Done);
    let wrong = d.round("set Итог = 120\nneed field Итог = 1200\ndone\n");
    assert!(wrong.more, "{wrong:?}");
    let screen = d.screen();
    assert!(screen.contains("now there is: 120"), "{screen}");
    let right = d.round("need field Итог = 120\ndone\n");
    assert!(!right.more, "{right:?}");
    assert_eq!((d.looks(), codes(&right)), (0, vec![CheckCode::Proven]));
}

/// Прочитать окно нельзя или доказана половина просьбы: решает взгляд, как раньше.
#[test]
fn half_a_proof_does_not_replace_the_look() {
    let mut d = deed("листай дальше до второй страницы");
    let blind = d.round("press Далее\nneed text = Страница 2\ndone\n");
    assert!(!blind.more, "{blind:?}");
    assert_eq!((d.looks(), codes(&blind)), (1, vec![CheckCode::Ok]));

    let mut d = deed("дополни вторую страницу и исправь подпись");
    d.shows("Страница 2");
    d.round("press Далее\nneed text = Страница 2\ndone\n");
    assert_eq!(d.looks(), 1);
}

/// То, что было и до дела, «готово» не доказывает: дальше смотрит взгляд, и дело не повторяется.
#[test]
fn what_was_there_before_proves_nothing() {
    let theme = UiElement::new(
        vec![9, 3].into_boxed_slice(),
        "Тёмная",
        UiRole::ListItem,
        true,
    );
    for need in [
        "need text = Тёмная",
        "need text = Далее",
        "need file старый",
        "need not file старый",
    ] {
        let mut d = deed("листай дальше");
        d.hands.add(theme.clone(), UiScript::Done);
        d.e.screen_context_for(d.task);
        // Слово с первого экрана нашлось и в тексте окна.
        d.shows("Далее");
        let reply = d.round(&format!("press Далее\n{need}\nsay Готово\ndone\n"));
        assert!(!reply.more, "{need}: {reply:?}");
        assert_eq!(
            (d.looks(), codes(&reply)),
            (1, vec![CheckCode::Ok]),
            "{need}"
        );
    }
}
