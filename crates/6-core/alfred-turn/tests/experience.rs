//! Опыт после каждого дела мозга: что записано, чего в записи нет и что из неё видит мозг.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin, ProtectionLevel};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{Diary, Rounds, SkillBook, SkillRun, TurnConfig, TurnEngine, TurnInput};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn engine(name: &str) -> Engine {
    let app = AppId::new(name).unwrap();
    let d = FakeDesktop::new();
    d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let w = d.add_window(app);
    d.set_foreground(w);
    d.set_title(w, "Без имени");
    let el = |id: i32, name: &str, role| UiElement::new(Box::new([5, id]), name, role, true);
    let hands = FakeUiHands::new();
    hands
        .add(el(1, "Регистр", UiRole::Button), UiScript::Done)
        .add(el(2, "Письмо Ивану", UiRole::Button), UiScript::Done)
        .add(el(3, "Поле", UiRole::Edit), UiScript::Done);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        ..TurnConfig::default()
    };
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::new(hands))
        .with_skills(SkillBook::in_memory())
        .with_diary(Diary::in_memory())
}

/// Мозг документа, у которого часть не вышла.
struct Halfway;

impl alfred_exec::DrawHands for Halfway {
    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        Ok(alfred_exec::Drew::NoUndo(Box::new(
            alfred_exec::Drew::Short {
                place: "Excel".into(),
                missing: "проверка нашла: у Петрова 500".into(),
            },
        )))
    }
}

/// Дело в несколько кругов: по одному плану на круг.
fn deed(e: &mut Engine, ask: &str, plans: &[&str]) -> String {
    let cancel = CancelToken::new();
    let mut rounds = Rounds::default();
    let screen = e.screen_context_for(ask).full;
    let mut all = e.run_round([plans[0]], &mut rounds, &cancel, &mut |_| {});
    for plan in &plans[1..] {
        assert!(all.more, "{}", all.text);
        e.screen_context_round(ask, &rounds).unwrap();
        all.join(e.run_round([*plan], &mut rounds, &cancel, &mut |_| {}));
    }
    e.end_rounds();
    e.note_deed(ask, &all);
    screen
}

#[test]
fn a_corrected_deed_is_noted_without_unknown_labels_and_is_forgotten_by_a_word() {
    let mut e = engine("notepad");
    let ask = "сделай текст заглавными";
    deed(
        &mut e,
        ask,
        &["press Верхний регистр\ndone\n", "press Регистр\ndone\n"],
    );
    let deeds = e.diary().unwrap().deeds();
    let steps = &deeds[0].last.steps;
    assert_eq!(steps.len(), 2, "{steps:?}");
    // Подписи нет в карте программы: её мог подсказать чужой текст или имя с экрана.
    assert_eq!(steps[0].does, "press …");
    assert_eq!(steps[0].why.as_deref(), Some("not found"));
    let said = e.handle(
        TurnInput {
            text: "Забудь свой опыт.",
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        },
        &CancelToken::new(),
    );
    assert!(said.text.starts_with("Стёр"), "{}", said.text);
    assert_eq!(e.diary().unwrap().deeds(), []);
}

#[test]
fn screen_words_and_typed_text_stay_out() {
    let mut e = engine("notepad");
    deed(
        &mut e,
        "открой письмо",
        &["press Письмо Ивану\nset Поле = тайна\ndone\n"],
    );
    let deeds = e.diary().unwrap().deeds();
    let written = format!("{deeds:?}").to_lowercase();
    assert_eq!(deeds.len(), 1);
    assert!(
        !written.contains("иван") && !written.contains("тайна"),
        "{written}"
    );
}

#[test]
fn private_programs_and_dangerous_requests_are_never_noted() {
    let mut e = engine("telegram");
    deed(&mut e, "нажми регистр", &["press Регистр\ndone\n"]);
    assert_eq!(e.diary().unwrap().deeds(), []);
    let mut e = engine("notepad");
    deed(
        &mut e,
        "удали файл и нажми регистр",
        &["press Регистр\ndone\n"],
    );
    assert_eq!(e.diary().unwrap().deeds(), []);
}

#[test]
fn a_document_done_halfway_is_not_a_success_and_its_words_stay_out() {
    let mut e = engine("excel").with_draw(Arc::new(Halfway));
    deed(&mut e, "оформи таблицу", &["draw оформи таблицу\ndone\n"]);
    let deeds = e.diary().unwrap().homework(5);
    assert_eq!(deeds[0].last.steps[0].why.as_deref(), Some("not complete"));
    assert!(!format!("{deeds:?}").contains("Петров"));
}

/// Хозяин поправил выученное: прежний способ сам больше не идёт, мозг знает о поправке, новый
/// запоминается после двух удач с разными данными.
#[test]
fn the_owners_correction_replaces_the_learned_way() {
    let mut e = engine("notepad");
    let say = |e: &mut Engine, text: &str| {
        let input = TurnInput {
            text,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        };
        e.handle(input, &CancelToken::new()).needs_brain
    };
    // Мозг сделал дело целиком; `true`: способ запомнился.
    let brain = |e: &mut Engine, said: &str, plan: &str| {
        let resume = e.checkpoint_resume(said);
        let mut rounds = Rounds::default();
        let screen = match &resume {
            Some(r) => e.screen_context_resume(r).full,
            None => e.screen_context_for(said).full,
        };
        let done = e.run_round([plan], &mut rounds, &CancelToken::new(), &mut |_| {});
        e.end_rounds();
        e.checkpoint_round(said, &rounds, &done, true);
        let learned = resume.is_none() && e.learn_plan(said, &done).is_some();
        if resume.is_none() {
            e.note_deed(said, &done);
        }
        (learned, screen)
    };
    let replays = |e: &mut Engine, text: &str| {
        assert!(say(e, text), "{text}");
        e.run_skill(text, &CancelToken::new()) != SkillRun::Miss
    };
    let first = "оформи отчёт размером 12";
    assert!(!replays(&mut e, first));
    assert!(brain(&mut e, first, "set Поле = 12\ndone\n").0);
    assert!(replays(&mut e, "оформи отчёт размером 14"));
    // Исправлена просьба, а не способ.
    assert!(say(&mut e, "не 14, а 15"));
    assert!(replays(&mut e, "оформи отчёт размером 16"));

    let fix = "не так, сначала регистр для Петрова";
    assert!(say(&mut e, fix));
    brain(&mut e, fix, "press Регистр\ndone\n");
    let last = e.diary().unwrap().deeds().remove(0).last;
    let whys: Vec<_> = last.steps.iter().map(|s| s.why.as_deref()).collect();
    assert_eq!(whys, [Some("owner corrected"), None]);
    let written = format!("{last:?}").to_lowercase();
    assert!(!written.contains("петров"), "{written}");

    let ask = |n: u32| format!("оформи отчёт размером {n}");
    let read = |n: u32| format!("press Регистр\nset Поле = {n}\ndone\n");
    // Последний шаг лишь нажат: вышло ли, никто не прочитал.
    let unread = |n: u32| format!("set Поле = {n}\npress Регистр\ndone\n");
    assert!(!replays(&mut e, &ask(18)), "прежний способ пошёл снова");
    let (learned, screen) = brain(&mut e, &ask(18), &unread(18));
    assert!(screen.contains("хозяин поправил"), "{screen}");
    assert!(!learned);
    // Вопрос не согласие.
    assert!(say(&mut e, "Верно?"));
    assert!(!replays(&mut e, &ask(19)));
    assert!(!brain(&mut e, &ask(19), &unread(19)).0, "молчание не «за»");
    // Хозяин сказал сам, и ещё одна удача с другими данными.
    assert!(!say(&mut e, "Да, верно."));
    assert!(!replays(&mut e, &ask(20)));
    assert!(brain(&mut e, &ask(20), &unread(20)).0);
    assert!(replays(&mut e, &ask(21)));

    // Вторая поправка: прочитанного итога больше мало, дальше только урок.
    assert!(say(&mut e, "неправильно, сначала регистр"));
    brain(
        &mut e,
        "неправильно, сначала регистр",
        "press Регистр\ndone\n",
    );
    for n in [22, 23, 24] {
        assert!(!replays(&mut e, &ask(n)));
        assert!(!brain(&mut e, &ask(n), &read(n)).0);
    }
}

/// Дело длиннее одного ответа мозга запоминается целиком и повторяется без него.
#[test]
fn a_deed_longer_than_one_reply_is_learned_whole() {
    let mut e = engine("notepad");
    let cancel = CancelToken::new();
    let run = |e: &mut Engine, rounds: &mut Rounds, plan: &str| {
        e.run_round([plan], rounds, &cancel, &mut |_| {})
    };
    let said = "приведи отчёт в порядок";
    let mut rounds = Rounds::default();
    e.screen_context_for(said);
    let pair = "press Регистр\npress Письмо Ивану\n";
    let mut done = run(&mut e, &mut rounds, &format!("{}done\n", pair.repeat(5)));
    assert!(done.more && done.lines.len() == 8, "{done:?}");
    e.screen_context_round(said, &rounds).unwrap();
    done.join(run(&mut e, &mut rounds, &format!("{pair}done\n")));
    e.end_rounds();
    assert_eq!(done.lines.len(), 10);
    assert!(e.learn_plan(said, &done).is_some());
    let SkillRun::Done(again) = e.run_skill(said, &CancelToken::new()) else {
        unreachable!("способ не повторился")
    };
    assert_eq!(again.lines.len(), 10);
}
