//! Мозг делает начало фразы, пока хозяин говорит: что бывает сделано раньше конца и что мозг знает,
//! когда фраза дослушана.

use alfred_desktop::{FakeDesktop, LaunchScript};
use alfred_domain::{AppId, Origin, ProtectionLevel, TurnEvent};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_plan_cache::SkillBook;
use alfred_turn::{
    HeadStart, PartialKind, Phrase, PlanReply, Resume, Rounds, TurnConfig, TurnEngine, TurnInput,
    TurnReply,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const PART: &str = "открой мой редактор";

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

/// Стол с тремя программами; телеграм уже открыт.
fn engine() -> Engine {
    let d = FakeDesktop::new();
    for name in ["notepad", "calculator", "telegram"] {
        d.install(app(name), LaunchScript::OpensWindowAfter { polls: 1 });
    }
    let w = d.add_window(app("telegram"));
    d.set_foreground(w);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        ..TurnConfig::default()
    };
    let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg);
    e.begin_utterance();
    e
}

/// Мозг отвечает `lines` на законченное начало `part` фразы, которая ещё звучит.
fn head(e: &mut Engine, part: &str, lines: &str, cancel: &CancelToken) -> (HeadStart, PlanReply) {
    e.head_begins(part, &Phrase::default(), cancel);
    e.screen_context_for(part);
    let mut rounds = Rounds::default().with_own();
    let plan = e.run_round([lines], &mut rounds, cancel, &mut |_| {});
    e.checkpoint_round(part, &rounds, &plan, false);
    let head = e.head_ends(&rounds, &plan, !cancel.is_cancelled());
    (head, plan)
}

/// Фраза `whole` дослушана: с чем мозг берётся за остальное.
fn goes_on(e: &mut Engine, whole: &str, rest: Option<&str>, head: &HeadStart) -> Resume {
    let said = rest.map_or_else(
        || whole.to_owned(),
        |r| TurnReply::half_done(whole, r).into_owned(),
    );
    e.head_goes_on((whole, &said), rest, head, &CancelToken::new());
    e.checkpoint_resume(whole)
        .unwrap_or_else(|| unreachable!("дело начато"))
}

fn launches(e: &Engine, name: &str) -> u32 {
    e.executor().desktop().launches(&app(name))
}

/// Начало сделано до конца фразы, а остаток мозг делает по словам всей фразы и знает, что повторять
/// нечего.
#[test]
fn the_brain_begins_while_the_owner_goes_on() {
    let mut e = engine();
    let (head, _) = head(&mut e, PART, "open notepad\ndone\n", &CancelToken::new());
    assert_eq!(launches(&e, "notepad"), 1);
    assert!(head.is_whole());

    let whole = "открой мой редактор и закрой телеграм";
    let resume = goes_on(&mut e, whole, Some("закрой телеграм"), &head);
    assert_eq!(resume.words, whole);
    assert!(resume.request.contains("Do only the rest"));
    let screen = e.screen_context_resume(&resume);
    assert!(screen.full.contains("open notepad - "), "{}", screen.full);
    let mut rounds = Rounds::default();
    let end = CancelToken::new();
    let plan = e.run_round(["close telegram\ndone\n"], &mut rounds, &end, &mut |_| {});
    assert_ne!(plan.text, "");
    assert_eq!(e.executor().desktop().closes(&app("telegram")), 1);
    // «Нет, не то» после фразы относится к ней целиком, и мозг видит её всю.
    e.checkpoint_round(whole, &rounds, &plan, true);
    assert!(e.amends("нет, не так, верни телеграм"));
}

/// Шаг, который меняет, ждёт конца фразы; не дождался, и всё после него отменено тоже.
#[test]
fn what_changes_things_waits_for_the_end_of_the_phrase() {
    let mut e = engine();
    let cancel = CancelToken::new();
    let lines = "open notepad\ntype привет\nopen calculator\ndone\n";
    let (head, _) = head(&mut e, PART, lines, &cancel);
    assert_eq!(launches(&e, "notepad"), 1);
    assert_eq!(e.executor().desktop().typed().len(), 0);
    assert_eq!(launches(&e, "calculator"), 0);
    assert!(cancel.is_cancelled() && head.began() && !head.is_whole());
}

/// Фраза кончилась иначе: мозг получает её целиком и список того, что возвращать.
#[test]
fn a_phrase_that_turned_out_different_is_decided_anew() {
    let mut e = engine();
    let (head, _) = head(&mut e, PART, "open notepad\ndone\n", &CancelToken::new());
    let whole = "открой мой редактор, нет, лучше калькулятор";
    let resume = goes_on(&mut e, whole, None, &head);
    assert_eq!(resume.request, whole);
    let told = &resume.screen_block;
    assert!(
        told.contains("take back") && told.contains("open notepad - "),
        "{told}"
    );
}

/// Вопрос, заданный раньше конца фразы, хозяин не слышал: «да» к нему не относится, и начало не
/// считается сделанным. Ответ без единого шага считается, а молчание нет.
#[test]
fn an_answer_is_a_beginning_and_a_question_is_not() {
    let mut e = engine();
    let ask = "open notepad\nsay Какой из двух?\ndone\n";
    let (asked, _) = head(&mut e, PART, ask, &CancelToken::new());
    assert!(asked.began() && !asked.is_whole() && !e.awaiting_consent());

    let mut e = engine();
    let answer = "say Там три часа.\ndone\n";
    let (told, _) = head(&mut e, PART, answer, &CancelToken::new());
    assert!(told.is_whole());
    let resume = goes_on(
        &mut e,
        "который час в Токио и открой почту",
        Some("открой почту"),
        &told,
    );
    assert!(resume.screen_block.contains("You said: Там три часа."));
    // Фраза кончилась иначе: ответа хозяин не слышал, и мозг должен это знать.
    let resume = goes_on(&mut e, "который час в Токио и Осаке", None, &told);
    let block = &resume.screen_block;
    assert!(
        block.contains("NOT heard") && block.contains("Там три часа."),
        "{block}"
    );

    let (silent, _) = head(&mut e, PART, "done\n", &CancelToken::new());
    assert!(!silent.is_whole());
}

/// Последний шаг не вышел: начало не сделано, и мозг решает по всей фразе.
#[test]
fn a_failed_step_is_not_a_beginning_done() {
    let mut e = engine();
    e.executor()
        .desktop()
        .install(app("calculator"), LaunchScript::NothingAppears);
    let lines = "open notepad\nopen calculator\ndone\n";
    let (head, _) = head(&mut e, PART, lines, &CancelToken::new());
    assert!(head.began() && !head.is_whole());
}

/// Просьба, сделанная в два приёма, запоминается целиком: в следующий раз её дослушают и сделают без
/// мозга.
#[test]
fn a_request_done_in_two_goes_is_learned_as_one() {
    let mut e = engine().with_skills(SkillBook::in_memory());
    let whole = "открой мой редактор и открой калькулятор";
    let (head, _) = head(&mut e, PART, "open notepad\ndone\n", &CancelToken::new());
    assert!(!e.skill_begins(PART));
    let resume = goes_on(&mut e, whole, Some("открой калькулятор"), &head);
    e.screen_context_resume(&resume);
    let mut rounds = Rounds::default();
    let end = CancelToken::new();
    let plan = e.run_round(["open calculator\ndone\n"], &mut rounds, &end, &mut |_| {});
    e.learn_whole(whole, &plan);
    assert!(e.skill_begins(PART) && e.skill_matches(whole));
    assert!(!e.skill_matches("открой калькулятор"));
}

/// Договорённый поиск код начинает сам, пока звучит следующая просьба, и второй раз того же не ищет,
/// хотя слух к концу фразы уточнил слово. Без спроса раньше конца ищет только мозг.
#[test]
fn a_search_said_to_the_end_is_begun_once() {
    for follows in [true, false] {
        let mut e = engine();
        e.follow(follows);
        let cancel = CancelToken::new();
        let owner = Origin::OWNER_VOICE;
        let searches = |events: &[TurnEvent]| {
            let done = |e: &&TurnEvent| matches!(e, TurnEvent::Policy { .. });
            events.iter().filter(done).count()
        };
        let said = "найди в интернете рецепт борща и открой калькулятор";
        let early = e.handle_partial_as(said, PartialKind::Growing, owner, &cancel);
        assert_eq!(searches(&early), usize::from(follows), "{early:?}");
        let text = "найди в интернете рецепты борща и открой калькулятор";
        let input = TurnInput {
            text,
            origin: owner,
        };
        let reply = e.handle(input, &cancel);
        let reused = |e: &TurnEvent| matches!(e, TurnEvent::EarlyReused { .. });
        assert_eq!(reply.events.iter().any(reused), follows, "{reply:?}");
    }
}

/// Что код открыл сам, пока хозяин говорил, тоже в списке.
#[test]
fn the_list_has_what_the_code_did_as_well() {
    let mut e = engine();
    let said = "открой калькулятор, открой мой редактор";
    e.handle_partial_as(
        said,
        PartialKind::Growing,
        Origin::OWNER_VOICE,
        &CancelToken::new(),
    );
    assert_eq!(launches(&e, "calculator"), 1);
    let (head, _) = head(&mut e, said, "open notepad\ndone\n", &CancelToken::new());
    let resume = goes_on(&mut e, "открой калькулятор и блокнот", None, &head);
    let at = |what: &str| resume.screen_block.find(what);
    assert!(
        at("by the code - done: Открыл Калькулятор.") < at("open notepad - ")
            && at("by the code").is_some(),
        "{}",
        resume.screen_block
    );
}
