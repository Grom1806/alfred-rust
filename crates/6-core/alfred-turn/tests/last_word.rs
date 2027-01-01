//! Код спросил или отказал, а хозяин отвечает: мозг получает и прежнюю просьбу, и слова кода.

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{CloseScript, FakeDesktop, LaunchScript};
use alfred_domain::{AppId, Origin, PolicyDecision, TurnEvent};
use alfred_exec::{FakeFiles, FakeWeb, HandsError};
use alfred_turn::{
    CancelToken, FinalMode, ManualClock, MemoryIntentLog, TurnConfig, TurnEngine, TurnInput,
    TurnReply,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const TWO: [&str; 2] = ["смета на кухню.xlsx", "смета на ванную.xlsx"];

fn notepad() -> AppId {
    AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное"))
}

/// Впереди блокнот, который спрашивает о сохранении; сайты не отвечают ясно.
fn engine() -> Engine {
    closing(CloseScript::AsksToSave)
}

/// То же, а просьбу закрыться блокнот понимает как `script`.
fn closing(script: CloseScript) -> Engine {
    let app = notepad();
    let d = FakeDesktop::new();
    d.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let w = d.add_window(app.clone());
    d.set_close_script(app, script);
    d.set_foreground(w);
    let cfg = TurnConfig {
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_web(Arc::new(FakeWeb::new().failing(HandsError::Unclear)))
        .with_files(Arc::new(FakeFiles::with_names(&TWO)))
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    let origin = Origin::OWNER_VOICE;
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

/// Взялся ли код за дело сам.
fn began(r: &TurnReply) -> bool {
    r.events
        .iter()
        .any(|e| matches!(e, TurnEvent::Intent { .. }))
}

/// Слова мозгу и экран, если фраза `text` уходит ему.
fn asked(e: &mut Engine, text: &str) -> (String, String, String) {
    let resume = e.checkpoint_resume(text);
    let request = resume.as_ref().map(|r| r.request.clone());
    let built = match &resume {
        Some(r) => e.screen_context_resume(r),
        None => e.screen_context_for(text),
    };
    (request.unwrap_or_default(), built.full, built.redacted)
}

#[test]
fn an_answer_to_the_code_reaches_the_brain_with_its_question() {
    for (ask, answer, heard) in [
        ("удали файл смета", "на кухню", "смета на ванную.xlsx"),
        ("удали файл смета", "нет, вторую", "Назовите точнее"),
        ("закрой блокнот", "не сохраняй", "сохранить ли"),
        // «Отмену» нажимают в вопросе блокнота, а не Ctrl+Z в окне впереди.
        ("закрой блокнот", "отмена", "сохранить ли"),
        ("выключи компьютер", "лучше перезагрузи", "Скажите"),
        ("открой ютуб", "попробуй ещё раз", "Не уверен"),
    ] {
        let mut e = engine();
        let r = say(&mut e, ask);
        assert_eq!(r.for_brain(ask), None, "{r:?}");
        let r = say(&mut e, answer);
        assert!(r.needs_brain && !began(&r), "{answer}: {r:?}");
        let (request, full, less) = asked(&mut e, answer);
        for part in [ask, answer, "не закончена"] {
            assert!(request.contains(part), "{request}");
        }
        assert!(
            full.contains("NOT finished") && full.contains(heard),
            "{full}"
        );
        // Имена с диска видит только главный мозг.
        assert!(
            less.contains("NOT finished") && !less.contains("смета"),
            "{less}"
        );
        // Второй раз прежняя просьба не идёт.
        let next = "сделай как удобнее";
        assert!(say(&mut e, next).needs_brain);
        assert_eq!(e.checkpoint_resume(next), None, "{ask}");
    }
}

/// Дело, о котором сказали «да» или «нет», следующая просьба и прошедшая минута вопрос закрывают.
#[test]
fn a_settled_question_is_not_brought_up_again() {
    let mut e = engine();
    let ask = "удали файл смета";
    let next = "сделай как удобнее";
    // «Отмена» здесь ответ на вопрос, а не Ctrl+Z в окне впереди.
    for after in ["отмена", "не надо", "открой блокнот"] {
        say(&mut e, ask);
        let r = say(&mut e, after);
        assert_eq!(began(&r), after.starts_with("открой"), "{r:?}");
        assert!(!e.has_last_word(), "{after}");
    }
    for nothing in ["выключи компьютер", "верни как было"] {
        say(&mut e, nothing);
        assert!(!began(&say(&mut e, "отмена")), "{nothing}");
        assert!(!e.has_last_word());
    }

    say(&mut e, ask);
    assert!(e.has_last_word());
    e.executor().clock().advance(Duration::from_secs(61));
    assert!(say(&mut e, next).needs_brain);
    assert_eq!(e.checkpoint_resume(next), None);

    // Просьбу с паролем код мозгу не отдавал, и вместе со следующей она к нему не уйдёт.
    say(&mut e, "удали файл смета, пароль 1234");
    assert!(!e.has_last_word());
}

/// Имя из вопроса кода мозг вправе взять в дело: о нём просил сам хозяин. А «да» на необратимое
/// по-прежнему слышит только движок: он спросит ещё раз.
#[test]
fn the_brain_finishes_the_deed_and_the_consent_stays_with_the_engine() {
    for (ask, answer, line, decision) in [
        (
            "удали файл смета",
            "на кухню",
            "delete_file смета на кухню.xlsx\n",
            PolicyDecision::Allow,
        ),
        (
            "выключи компьютер",
            "ага, давай",
            "power shutdown 60\n",
            PolicyDecision::Ask,
        ),
    ] {
        let mut e = engine();
        say(&mut e, ask);
        assert!(say(&mut e, answer).needs_brain);
        asked(&mut e, answer);
        let plan = e.run_plan([line], false, &CancelToken::new());
        let decided: Vec<_> = (plan.events.iter())
            .filter_map(|e| match e {
                TurnEvent::Policy { decision, .. } => Some(decision),
                _ => None,
            })
            .collect();
        assert_eq!(decided, [&decision], "{plan:?}");
    }
}

/// Окно закрыто, а программа осталась у часов. Просьба исполнена, и об этом сказано честно: «да»
/// закрывает и саму программу, «нет» оставляет, другие слова понимает мозг.
#[test]
fn a_program_left_by_the_clock_is_named_and_a_yes_closes_it() {
    for (answer, runs, by_brain) in [
        ("да", false, false),
        ("закрой блокнот", false, false),
        ("нет", true, false),
        ("давай", true, true),
    ] {
        let mut e = closing(CloseScript::ToTray);
        let r = say(&mut e, "закрой блокнот");
        let told = "Закрыл окно Блокнот, а сама программа осталась у часов. Закрыть совсем?";
        assert_eq!(r.text, told);
        assert!(e.awaiting_consent());
        let r = say(&mut e, answer);
        assert_eq!(r.needs_brain, by_brain, "{answer}: {r:?}");
        assert_eq!(e.executor().desktop().is_background(&notepad()), runs);
        assert!(!by_brain || asked(&mut e, answer).1.contains(told));
    }
    // За закрытием просят другое: вопрос посреди ответа был бы лишним.
    let mut e = closing(CloseScript::ToTray);
    let r = say(&mut e, "закрой блокнот и открой блокнот");
    assert!(
        !r.text.contains("совсем?") && !e.awaiting_consent(),
        "{r:?}"
    );
}
