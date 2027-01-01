//! Нечёткий слух и исполнение по ходу речи: каждая законченная часть стартует сразу, один раз.

use alfred_desktop::{Desktop, FakeDesktop, LaunchScript};
use alfred_domain::{ActionKind, ActionOutcome, AppId, Channel, Origin, TurnEvent};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{FinalMode, PartialKind, TurnConfig, TurnEngine, TurnInput, TurnReply};

const APPS: [&str; 5] = ["notepad", "calculator", "telegram", "chrome", "explorer"];

const OWNER: Origin = Origin::Owner {
    channel: Channel::Voice,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn desk() -> FakeDesktop {
    let d = FakeDesktop::new();
    for a in APPS {
        d.install(app(a), LaunchScript::OpensWindowAfter { polls: 1 });
    }
    d
}

fn engine(d: FakeDesktop) -> Engine {
    TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
}

/// Движок голоса: финальная фраза исполняется цепочкой целиком.
fn chain_engine(d: FakeDesktop) -> Engine {
    let cfg = TurnConfig {
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    e.handle(
        TurnInput {
            text,
            origin: OWNER,
        },
        &CancelToken::new(),
    )
}

/// Сколько событий дало частичное: 0 — ничего не начато.
fn partial(e: &mut Engine, text: &str) -> usize {
    e.handle_partial(text, OWNER, &CancelToken::new()).len()
}

fn partial_as(e: &mut Engine, text: &str, kind: PartialKind) -> usize {
    e.handle_partial_as(text, kind, OWNER, &CancelToken::new())
        .len()
}

fn launches(e: &Engine, a: &str) -> u32 {
    e.executor().desktop().launches(&app(a))
}

fn closes(e: &Engine, a: &str) -> u32 {
    e.executor().desktop().closes(&app(a))
}

fn reused(r: &TurnReply) -> usize {
    r.events
        .iter()
        .filter(|x| matches!(x, TurnEvent::EarlyReused { .. }))
        .count()
}

// Нечёткий слух сквозь весь ход.

#[test]
fn misheard_close_chrome_closes_it() {
    let d = desk();
    d.add_window(app("chrome"));
    let mut e = engine(d);
    let r = say(&mut e, "зокрой хроме");
    assert_eq!(r.text, "Закрыл Chrome.");
    assert_eq!(closes(&e, "chrome"), 1);
    assert!(!r.needs_brain);
}

/// Слово лишь похоже на знакомое: решает мозг. «Смета» по звуку это «сети», и «найди в смете» искало в
/// интернете (25.12: верной из шести таких догадок была одна).
#[test]
fn a_phrase_known_only_by_sound_is_left_to_the_brain() {
    for said in ["откой блакнот", "найди в смете сумму за плитку"]
    {
        let mut e = engine(desk());
        assert!(say(&mut e, said).needs_brain, "{said}");
        assert_eq!(e.executor().desktop().total_launches(), 0, "{said}");
    }
}

#[test]
fn misheard_switch_and_minimize_telegram() {
    let d = desk();
    d.add_window(app("telegram"));
    let mut e = engine(d);
    let r = say(&mut e, "альфрет переключись на тилиграм");
    assert!(r.text.starts_with("Переключился на Телеграм") || r.text.contains("в фокусе"));
    assert!(!r.needs_brain);
    let r = say(&mut e, "сверни телегу");
    assert_eq!(r.text, "Свернул.");
}

#[test]
fn foreign_phrases_still_go_to_the_brain() {
    let mut e = engine(desk());
    for t in ["закат над морем", "блоха", "закрой блок и всё"] {
        let r = say(&mut e, t);
        assert!(r.needs_brain || r.text.is_empty(), "{t}: {}", r.text);
    }
    assert_eq!(e.executor().desktop().total_commands(), 0);
}

#[test]
fn empty_or_punctuation_only_phrase_does_not_wake_the_brain() {
    let mut e = engine(desk());
    for t in ["", "  ", "...", "?!"] {
        let r = say(&mut e, t);
        assert!(!r.needs_brain && r.text.is_empty(), "{t:?}");
    }
    // Одно короткое слово ещё может быть командой или просьбой: мозгу оно уходит.
    assert!(say(&mut e, "блоха").needs_brain);
}

// Исполнение по ходу речи.

#[test]
fn complete_clause_runs_before_the_final_and_only_once() {
    let d = desk();
    d.add_window(app("chrome"));
    let mut e = engine(d);
    // Хвост «закрой» уже виден: «открой блокнот» закончена и стартует сразу.
    assert_ne!(partial(&mut e, "открой блокнот и закрой"), 0);
    assert_eq!(launches(&e, "notepad"), 1);
    assert_eq!(partial(&mut e, "открой блокнот и закрой"), 0);
    // Закрытие рано не идёт, даже когда закончено.
    assert_eq!(partial(&mut e, "открой блокнот и закрой хром и"), 0);
    assert_eq!(closes(&e, "chrome"), 0);

    let r = say(&mut e, "открой блокнот и закрой хром");
    assert_eq!(launches(&e, "notepad"), 1);
    assert_eq!(closes(&e, "chrome"), 1);
    assert_eq!(reused(&r), 1);
    assert_eq!(r.text, "Открыл Блокнот. Закрыл Chrome.");
    assert!(r.tail.is_none() && !r.needs_brain);
    // Фраза кончилась: ничего не осталось для следующей.
    let r = say(&mut e, "открой блокнот");
    assert_eq!(reused(&r), 0);
    assert_eq!(launches(&e, "notepad"), 1);
}

#[test]
fn growing_last_clause_needs_the_same_parse_twice() {
    let mut e = engine(desk());
    assert_eq!(partial(&mut e, "открой блокнот"), 0);
    assert_eq!(launches(&e, "notepad"), 0);
    // Текст чуть изменился, разбор тот же: второй раз подряд.
    assert_ne!(partial(&mut e, "открой блокнот и"), 0);
    assert_eq!(launches(&e, "notepad"), 1);
    assert_eq!(partial(&mut e, "открой блокнот и"), 0);
    assert_eq!(launches(&e, "notepad"), 1);
}

#[test]
fn growing_clause_that_changes_is_not_started() {
    let mut e = engine(desk());
    partial(&mut e, "открой блокнот");
    partial(&mut e, "открой калькулятор");
    assert_eq!(launches(&e, "notepad") + launches(&e, "calculator"), 0);
}

#[test]
fn final_marked_partial_starts_the_last_clause_at_once() {
    let mut e = engine(desk());
    assert_ne!(partial_as(&mut e, "открой блокнот", PartialKind::Final), 0);
    assert_eq!(launches(&e, "notepad"), 1);
}

#[test]
fn close_is_never_early_and_holds_later_clauses_back() {
    let d = desk();
    d.add_window(app("chrome"));
    let mut e = chain_engine(d);
    for _ in 0..3 {
        assert_eq!(partial(&mut e, "закрой хром"), 0);
    }
    assert_eq!(partial_as(&mut e, "закрой хром", PartialKind::Final), 0);
    // Порядок важен: открытие после закрытия не обгоняет его.
    for _ in 0..3 {
        assert_eq!(partial(&mut e, "закрой хром и открой блокнот и закрой"), 0);
    }
    assert_eq!(closes(&e, "chrome"), 0);
    assert_eq!(launches(&e, "notepad"), 0);
    let r = say(&mut e, "закрой хром и открой блокнот");
    assert_eq!(r.text, "Закрыл Chrome. Открыл Блокнот.");
    assert_eq!((closes(&e, "chrome"), launches(&e, "notepad")), (1, 1));
}

#[test]
fn corrected_phrase_is_reported_honestly_without_undo() {
    let mut e = engine(desk());
    partial(&mut e, "открой блокнот");
    partial(&mut e, "открой блокнот");
    assert_eq!(launches(&e, "notepad"), 1);
    let r = say(&mut e, "открой калькулятор");
    assert_eq!(r.text, "Блокнот уже открыл, открываю Калькулятор.");
    assert_eq!(launches(&e, "calculator"), 1);
    // Блокнот не закрывали и не запускали заново.
    assert_eq!(launches(&e, "notepad"), 1);
    assert_eq!(closes(&e, "notepad"), 0);
    assert_eq!(reused(&r), 0);
}

#[test]
fn clause_dropped_by_the_final_is_mentioned() {
    let mut e = engine(desk());
    partial(&mut e, "открой блокнот и открой калькулятор и закрой");
    assert_eq!(
        (launches(&e, "notepad"), launches(&e, "calculator")),
        (1, 1)
    );
    let r = say(&mut e, "открой блокнот");
    assert_eq!(r.text, "Открыл Блокнот. Калькулятор уже открыл.");
    assert_eq!(launches(&e, "calculator"), 1);
}

#[test]
fn foreign_origin_never_starts_early() {
    let mut e = engine(desk());
    let c = CancelToken::new();
    for _ in 0..3 {
        e.handle_partial("открой блокнот и закрой", Origin::Foreign, &c);
    }
    assert_eq!(launches(&e, "notepad"), 0);
}

#[test]
fn new_utterance_forgets_unfinished_results() {
    let mut e = engine(desk());
    partial(&mut e, "открой блокнот и закрой");
    assert_eq!(launches(&e, "notepad"), 1);
    // Фраза не дошла до финала (например, «стоп»); следующая начинается с нуля.
    e.begin_utterance();
    let r = say(&mut e, "открой калькулятор");
    assert_eq!(r.text, "Открыл Калькулятор.");
}

#[test]
fn chain_clauses_runs_every_part_of_a_plain_final() {
    let d = desk();
    d.add_window(app("chrome"));
    let mut e = chain_engine(d);
    let r = say(&mut e, "открой блокнот и зокрой хроме и найди погоду");
    assert_eq!(r.text, "Открыл Блокнот. Закрыл Chrome.");
    assert_eq!(r.tail.as_deref(), Some("найди погоду"));
    assert!(matches!(
        r.events.iter().find_map(|x| match x {
            TurnEvent::Outcome { outcome, .. } => Some(outcome),
            _ => None,
        }),
        Some(ActionOutcome::Done { .. })
    ));
}

/// «Открой телеграм на втором экране»: двигается окно Телеграма, а не то, что было впереди.
#[test]
fn a_place_is_for_the_window_just_opened() {
    let on_second = |e: &Engine, w| e.executor().desktop().observe(w).map(|s| s.second_screen);
    let telegram = |e: &Engine| {
        let all = e.executor().desktop().find_app(&app("telegram"));
        all.ok().and_then(|all| all.first().copied())
    };
    let phrase = "открой телеграм на втором экране";

    let d = desk();
    let other = d.add_window(app("notepad"));
    let mut e = chain_engine(d);
    let r = say(&mut e, phrase);
    assert_eq!(r.text, "Открыл Телеграм. Перенёс на второй экран.");
    assert_eq!(telegram(&e).map(|w| on_second(&e, w)), Some(Ok(Some(true))));
    assert_eq!(on_second(&e, other), Ok(Some(false)));
    // Само по себе место ничего не двигает: так отвечают и на вопрос.
    assert!(say(&mut e, "на втором экране").needs_brain);

    // Телеграм открылся ещё по ходу речи, а хозяин уже в другом окне: оно не наше.
    let d = desk();
    let other = d.add_window(app("notepad"));
    let mut e = chain_engine(d);
    partial(&mut e, "открой телеграм");
    partial(&mut e, "открой телеграм");
    e.executor().desktop().set_foreground(other);
    let r = say(&mut e, phrase);
    assert_eq!(
        (reused(&r), r.for_brain(phrase)),
        (1, Some("на втором экране"))
    );
    assert_eq!(on_second(&e, other), Ok(Some(false)));
}

/// После своей программы код печатает сам, а в переписке «напиши ивану привет» это чат и поле:
/// их видит только мозг. Место окна код понимает и с глаголом.
#[test]
fn after_opening_a_chat_the_words_go_to_the_brain() {
    let mut e = chain_engine(desk());
    for phrase in [
        "открой телеграм, напиши ивану привет",
        "открой телеграм и напиши ивану привет",
    ] {
        let r = say(&mut e, phrase);
        assert_eq!(
            r.for_brain(phrase),
            Some("напиши ивану привет"),
            "{}",
            r.text
        );
    }
    assert_eq!(launches(&e, "telegram"), 1);
    let r = say(&mut e, "открой блокнот, перенеси на второй экран");
    assert_eq!(r.text, "Открыл Блокнот. Перенёс на второй экран.");
}

/// Блокнот начал открываться ещё по ходу речи, а его окна нет: «привет» не ложится в окно, которое
/// впереди. Открылся, как обычно: текст в нём.
#[test]
fn words_never_go_to_the_window_in_front_when_the_program_began_early_and_did_not_come() {
    for (script, typed) in [
        (LaunchScript::NothingAppears, 0),
        (
            LaunchScript::OpensOther {
                app: app("explorer"),
            },
            0,
        ),
        (LaunchScript::OpensWindowAfter { polls: 1 }, 1),
    ] {
        let d = desk();
        d.install(app("notepad"), script);
        d.set_foreground(d.add_window(app("chrome")));
        let mut e = chain_engine(d);
        assert_ne!(partial(&mut e, "открой блокнот, напиши"), 0);
        let r = say(&mut e, "открой блокнот, напиши привет");
        assert_eq!(reused(&r), 1, "{}", r.text);
        let desktop = e.executor().desktop();
        assert_eq!(desktop.typed().len(), typed, "{}", r.text);
    }
}

/// «Открой телеграм, калькулятор и хром»: открываются все, хотя глагол сказан один раз и первая
/// программа открылась ещё по ходу речи.
#[test]
fn programs_in_a_row_share_the_verb() {
    let mut e = chain_engine(desk());
    let _ = partial(&mut e, "открой телеграм, калькулятор");
    let r = say(&mut e, "открой телеграм, калькулятор и хром");
    assert_eq!(r.tail, None, "{r:?}");
    let open = e.executor().desktop().open_apps().unwrap_or_default();
    for name in ["telegram", "calculator", "chrome"] {
        assert!(open.contains(&app(name)), "{name}: {open:?}");
    }
}

/// Окно без имени находится на экране: прошлое по порядку окон, игра по тому, что она во весь экран.
#[test]
fn a_window_without_a_name_is_found_on_the_screen() {
    let kinds = |r: &TurnReply| -> Vec<ActionKind> {
        r.events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Intent { kind, .. } => Some(kind.clone()),
                _ => None,
            })
            .collect()
    };
    let d = desk();
    let back = d.add_window(app("telegram"));
    let front = d.add_window(app("chrome"));
    d.set_foreground(back);
    d.set_foreground(front);
    let mut e = chain_engine(d);
    assert!(say(&mut e, "сверни игру").needs_brain);
    let r = say(&mut e, "переключись на предыдущее окно");
    assert_eq!(
        kinds(&r),
        [ActionKind::FocusApp {
            app: app("telegram")
        }]
    );
    let d = desk();
    let game = d.add_window(app("chrome"));
    d.set_foreground(game);
    d.fill_screen(game);
    let r = say(&mut chain_engine(d), "сверни игру");
    assert_eq!(
        kinds(&r),
        [ActionKind::FrontWindow {
            op: alfred_domain::FrontOp::Minimize
        }]
    );
}
