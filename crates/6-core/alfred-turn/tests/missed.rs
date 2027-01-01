//! Просьбу узнал код, взялся и не смог: дело уходит мозгу с тем, что уже пробовали и чем это кончилось.
//! Последнее слово остаётся за кодом только там, где другой дороги нет.

use std::sync::Arc;

use alfred_desktop::{
    CloseScript, DesktopError, FakeDesktop, FakeUiHands, LaunchScript, UiElement, UiRect, UiRole,
    UiScript,
};
use alfred_domain::{AppId, Origin, ProtectionLevel, TurnEvent};
use alfred_exec::{CancelToken, FakeFiles, FakeWeb, HandsError, ManualClock, MemoryIntentLog};
use alfred_turn::{FinalMode, TurnConfig, TurnEngine, TurnInput, TurnReply};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

/// Начало строки мозгу о промахе кода.
const TRIED: &str = "The code has just tried this itself and failed.";
/// Что с ним делать: искать иначе, выбрать из нескольких, сперва посмотреть.
const OTHER: &str = "Go another way";
const ONE: &str = "Take the one";
const LOOK: &str = "look at the screen first";
const REST: &str = "type only what is missing";

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn engine(d: FakeDesktop, web: FakeWeb, files: &[&str]) -> Engine {
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_web(Arc::new(web))
        .with_files(Arc::new(FakeFiles::with_names(files)))
        .with_hands(Arc::new(FakeUiHands::new()))
}

/// Впереди окно блокнота; `script`: как он закрывается, `opens`: что выходит из запуска калькулятора.
fn notepad(script: CloseScript, opens: LaunchScript) -> FakeDesktop {
    let d = FakeDesktop::new();
    d.install(app("calculator"), opens);
    let w = d.add_window(app("notepad"));
    d.set_exe(w, "notepad.exe").set_title(w, "Список");
    d.set_close_script(app("notepad"), script);
    d.fail_typing().set_foreground(w);
    d
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    let origin = Origin::OWNER_VOICE;
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

#[test]
fn what_the_code_could_not_do_goes_to_the_brain_with_the_reason() {
    use LaunchScript::{Fails, NothingAppears};
    let names = ["счёт за воду.pdf", "счёт за воду 2.pdf"];
    let refused = || Fails(DesktopError::Refused("файл не найден"));
    let cases = [
        (
            "открой файл рецепт пирога",
            NothingAppears,
            "Не нашёл",
            OTHER,
        ),
        (
            "открой файл счёт за воду",
            NothingAppears,
            "воду 2.pdf",
            ONE,
        ),
        ("открой ютуб", NothingAppears, "Не удалось открыть", OTHER),
        ("закрой блокнот", NothingAppears, "не закрылся", LOOK),
        ("открой калькулятор", NothingAppears, "не появилось", LOOK),
        ("открой калькулятор", refused(), "файл не найден", OTHER),
        ("напечатай привет", NothingAppears, "ввод отклонён", REST),
    ];
    for (ask, opens, why, advice) in cases {
        let web = FakeWeb::new().failing(HandsError::Unavailable);
        let mut e = engine(notepad(CloseScript::Ignores, opens), web, &names);
        let r = say(&mut e, ask);
        assert_eq!(r.for_brain(ask), Some(ask), "{ask}: {r:?}");
        let screen = e.screen_context_for(ask);
        let full = &screen.full;
        let told = [TRIED, why, advice].map(|w| full.contains(w));
        assert_eq!(told, [true; 3], "{ask}: {full}");
        // Имя файла видит только главный мозг.
        let less = &screen.redacted;
        assert!(less.contains(TRIED) && !less.contains("воду"), "{less}");
        // К следующей просьбе это не относится.
        let next = "сделай как удобнее";
        assert!(say(&mut e, next).needs_brain);
        let full = e.screen_context_for(next).full;
        assert!(!full.contains(TRIED), "{ask}: {full}");
    }
}

/// Запрет, вопрос программы к хозяину, выбор, что удалить, и неясный итог мозг не обходит.
#[test]
fn the_code_keeps_the_last_word_where_there_is_no_other_way() {
    let names = ["счёт за воду.pdf", "счёт за воду 2.pdf"];
    for ask in [
        "закрой блокнот",
        "удали файл счёт за воду",
        "верни как было",
        "открой ютуб",
    ] {
        let web = FakeWeb::new().failing(HandsError::Unclear);
        let d = notepad(CloseScript::AsksToSave, LaunchScript::NothingAppears);
        let r = say(&mut engine(d, web, &names), ask);
        assert!(!r.needs_brain && !r.text.is_empty(), "{ask}: {r:?}");
        assert_eq!(r.for_brain(ask), None, "{ask}: {r:?}");
    }
}

/// Программу начали открывать, пока хозяин ещё говорил, и окна она не показала. Итог этого шага стоит под
/// другим номером, и просьба целиком терялась. А программы, которой нет, мозг не ждёт.
#[test]
fn a_program_begun_by_ear_that_never_came_does_not_lose_the_request() {
    let ask = "открой калькулятор и посчитай плитку для ванной";
    let d = notepad(CloseScript::Ignores, LaunchScript::NothingAppears);
    let mut e = engine(d, FakeWeb::new(), &[]);
    let hear = |e: &mut Engine| {
        let heard = "открой калькулятор и";
        e.handle_partial(heard, Origin::OWNER_VOICE, &CancelToken::new())
    };
    assert!(!(hear(&mut e).is_empty() && hear(&mut e).is_empty()));
    let r = say(&mut e, ask);
    assert_eq!(r.for_brain(ask), Some(ask), "{r:?}");
    let full = e.screen_context_for(ask).full;
    assert!(full.contains("has not opened yet"), "{full}");

    let ask = "открой калькулятор";
    let mut e = engine(FakeDesktop::new(), FakeWeb::new(), &[]);
    let r = say(&mut e, ask);
    assert_eq!(r.for_brain(ask), Some(ask), "{r:?}");
    let full = e.screen_context_for(ask).full;
    let waits = full.contains("has not opened yet");
    assert!(full.contains(TRIED) && !waits, "{full}");
}

/// Последняя вкладка с набранным текстом: закрыть браузер другой дорогой значило бы стереть его.
#[test]
fn a_tab_with_typed_text_is_not_closed_another_way() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("chrome"));
    d.set_exe(w, "chrome.exe")
        .set_title(w, "Письмо - Google Chrome");
    d.set_foreground(w);
    let hands = FakeUiHands::new();
    for (id, name, role, left, top, right, bottom) in [
        (1, "Письмо", UiRole::Tab, 200, 5, 400, 25),
        (2, "Закрыть", UiRole::Button, 370, 5, 390, 25),
        (3, "Письмо", UiRole::Document, 0, 100, 2000, 1000),
        (4, "Текст", UiRole::Edit, 100, 200, 900, 600),
    ] {
        let mut e = UiElement::new(vec![id].into_boxed_slice(), name, role, true);
        e.rect = Some(UiRect {
            left,
            top,
            right,
            bottom,
        });
        hands.add(e, UiScript::Done);
    }
    let selected = alfred_desktop::ElementState {
        enabled: true,
        selected: Some(true),
        ..alfred_desktop::ElementState::default()
    };
    hands.set_state(&[1], selected);
    let mut e = engine(d, FakeWeb::new(), &[]).with_hands(Arc::new(hands));
    let ask = "закрой вкладку";
    let r = say(&mut e, ask);
    assert!(r.text.contains("набранный текст"), "{r:?}");
    assert_eq!(r.for_brain(ask), None, "{r:?}");
}

/// Первая часть сорвалась совсем, а вторая от неё не зависит: её код делает всё равно.
#[test]
fn the_next_part_is_done_when_the_first_one_has_no_other_way() {
    for ask in [
        "закрой блокнот и открой калькулятор",
        "закрой блокнот и закрой хром",
    ] {
        let opens = LaunchScript::OpensWindowAfter { polls: 0 };
        let mut e = engine(notepad(CloseScript::AsksToSave, opens), FakeWeb::new(), &[]);
        let r = say(&mut e, ask);
        let tried = |e: &&TurnEvent| matches!(e, TurnEvent::Outcome { .. });
        assert_eq!(r.events.iter().filter(tried).count(), 2, "{ask}: {r:?}");
    }
}

/// Код и дальше помнит о срыве: удачное дело между ними его не отменяет.
#[test]
fn what_leans_on_the_missed_part_is_left_to_the_brain() {
    for (ask, left) in [
        ("закрой блокнот и удали файл отчёт", "удали файл отчёт"),
        (
            "закрой блокнот, открой калькулятор и удали файл отчёт",
            "удали файл отчёт",
        ),
    ] {
        let opens = LaunchScript::OpensWindowAfter { polls: 0 };
        let desktop = notepad(CloseScript::AsksToSave, opens);
        let mut e = engine(desktop, FakeWeb::new(), &["отчёт.docx"]);
        let r = say(&mut e, ask);
        assert_eq!(r.tail.as_deref(), Some(left), "{ask}: {r:?}");
    }
}
