//! Нечёткий разбор: ошибки слуха, пороги уверенности, отказ на чужих фразах.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use alfred_domain::{ActionKind, AppId};
use alfred_intent::{Parser, required_confidence};

fn id(n: &str) -> AppId {
    AppId::new(n).unwrap()
}

fn kind(p: &mut Parser, text: &str) -> Option<ActionKind> {
    p.parse(text).map(|x| x.kind)
}

#[test]
fn misheard_phrases_are_understood() {
    let mut p = Parser::default();
    let cases = [
        ("зокрой хроме", ActionKind::CloseApp { app: id("chrome") }),
        ("откой блакнот", ActionKind::OpenApp { app: id("notepad") }),
        (
            "альфрет переключись на тилиграм",
            ActionKind::FocusApp {
                app: id("telegram"),
            },
        ),
        (
            "сверни телегу",
            ActionKind::MinimizeApp {
                app: id("telegram"),
            },
        ),
        (
            "алфред пожалуйста открой калик",
            ActionKind::OpenApp {
                app: id("calculator"),
            },
        ),
        (
            "разверни блокнота на весь экран",
            ActionKind::MaximizeApp { app: id("notepad") },
        ),
        ("открой браузер", ActionKind::OpenApp { app: id("chrome") }),
        (
            "запусти тг",
            ActionKind::OpenApp {
                app: id("telegram"),
            },
        ),
        ("за крой хром", ActionKind::CloseApp { app: id("chrome") }),
    ];
    for (text, want) in cases {
        assert_eq!(kind(&mut p, text), Some(want), "{text}");
    }
}

#[test]
fn an_ordinary_word_is_not_a_request_by_its_sound() {
    let mut p = Parser::default();
    for text in [
        "сохрани блокнот",
        "Сохраните хром",
        "сократи документ",
        "согрей хром",
        "забить гвоздь",
        "утоли жажду",
        "Нашей компании нужен сайт",
        "начать запись",
        "перед телеграмом",
    ] {
        assert_eq!(kind(&mut p, text), None, "{text}");
    }
    // «Скрой» по звучанию почти «закрой», а просят убрать с глаз.
    let hide = ActionKind::MinimizeApp { app: id("notepad") };
    assert_eq!(kind(&mut p, "скрой блокнот"), Some(hide));
}

#[test]
fn exact_phrases_have_full_confidence_and_fuzzy_less() {
    let mut p = Parser::default();
    assert!((p.parse("открой блокнот").unwrap().confidence - 1.0).abs() < f32::EPSILON);
    let c = p.parse("откой блакнот").unwrap().confidence;
    assert!((0.72..1.0).contains(&c), "{c}");
}

#[test]
fn foreign_phrases_go_to_the_brain() {
    let mut p = Parser::default();
    for t in [
        "закат над морем",
        "блоха",
        "как дела",
        "какая погода завтра в берлине",
        // Напоминание «через …» и на точное время разбирает код (`reminders_at_clock_time`).
        "открой непонятнуюштуку",
        "закрой блокнот и отчёт",
        "включи свет",
        "",
        "альфред",
    ] {
        assert_eq!(kind(&mut p, t), None, "{t:?}");
    }
}

#[test]
fn close_needs_more_confidence_than_open() {
    assert!(required_confidence(&ActionKind::CloseApp { app: id("chrome") }) > 0.8);
    assert!(required_confidence(&ActionKind::OpenApp { app: id("chrome") }) < 0.8);
    let mut p = Parser::default();
    assert_eq!(kind(&mut p, "закрой хромиум"), None);
    assert_eq!(kind(&mut p, "закрой хранилище"), None);
}

#[test]
fn fuzzy_clause_keeps_the_tail() {
    let mut p = Parser::default();
    let parsed = p.parse("откой блакнот и закрой хром").unwrap();
    assert_eq!(parsed.kind, ActionKind::OpenApp { app: id("notepad") });
    assert_eq!(parsed.tail, Some("закрой хром"));
    // Хвост сам разбирается нечётко.
    let parsed = p.parse("откой блакнот потом зокрой хроме").unwrap();
    assert_eq!(parsed.tail, Some("зокрой хроме"));
    assert_eq!(
        p.parse(parsed.tail.unwrap()).unwrap().kind,
        ActionKind::CloseApp { app: id("chrome") }
    );
}

#[test]
fn trailing_connector_is_ignored() {
    let mut p = Parser::default();
    let parsed = p.parse("открой блокнот и").unwrap();
    assert_eq!(parsed.kind, ActionKind::OpenApp { app: id("notepad") });
    assert_eq!(parsed.tail, None);
}

#[test]
fn added_app_is_heard_fuzzily() {
    let mut p = Parser::default();
    p.add(id("tree"), &["ёлка"]);
    assert_eq!(
        kind(&mut p, "откой ёлку"),
        Some(ActionKind::OpenApp { app: id("tree") })
    );
}

/// Время нечёткого разбора в release: `cargo test -p alfred-intent --release -- --ignored --nocapture`.
#[test]
#[ignore = "замер времени: только в release"]
fn timing_of_a_six_word_fuzzy_phrase() {
    let mut p = Parser::default();
    let text = "альфрет пожалуйста откой блакнот и зокрой хроме";
    assert!(p.parse(text).is_some());
    let n = 20_000u32;
    let t = std::time::Instant::now();
    for _ in 0..n {
        std::hint::black_box(p.parse(std::hint::black_box(text)));
    }
    let per = t.elapsed() / n;
    #[allow(clippy::print_stdout)]
    {
        println!("fuzzy parse of 7 words: {per:?} per call");
    }
    assert!(per < std::time::Duration::from_millis(1), "{per:?}");
}
