//! Самопроверка шага: запретные окна не снимаются, поправок не больше двух.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use alfred_app_maps::{AppMap, MapNode, MapStore};
use alfred_desktop::{FakeDesktop, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, CheckCode, Origin, TurnEvent, WindowRef};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{Looked, SkillBook, StepCheck, TurnConfig, TurnEngine, TurnInput};

/// Всегда просит поправку и помнит, что ему показали.
struct Always(Arc<Mutex<Vec<String>>>, &'static str);

impl StepCheck for Always {
    fn check(&mut self, _: WindowRef, task: &str, step: &str, _: &CancelToken) -> Looked {
        self.0.lock().unwrap().push(format!("{task}|{step}"));
        Looked::Fix(self.1.into())
    }
}

fn codes(app: &str, task: Option<&str>) -> (usize, Vec<CheckCode>) {
    let (shown, codes, _) = fixed(app, task, "press Фигуры", "press Параметры");
    (shown, codes)
}

/// Ещё и строки, исполненные планом.
fn fixed(
    app: &str,
    task: Option<&str>,
    step: &str,
    fix: &'static str,
) -> (usize, Vec<CheckCode>, usize) {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new(app).unwrap());
    d.set_foreground(w);
    d.set_title(w, "Документ");
    let hands = Arc::new(FakeUiHands::new());
    for (id, name) in [(1, "Фигуры"), (2, "Параметры"), (3, "Да")] {
        hands.add(
            UiElement::new(vec![5, id].into_boxed_slice(), name, UiRole::Button, true),
            UiScript::Done,
        );
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_check(Box::new(Always(Arc::clone(&seen), fix)))
    .with_skills(SkillBook::in_memory());
    if let Some(text) = task {
        let input = TurnInput {
            text,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        };
        e.handle(input, &CancelToken::new());
    }
    let plan = e.run_plan([format!("{step}\ndone\n")], false, &CancelToken::new());
    let codes: Vec<CheckCode> = plan
        .events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Checked { code, .. } => Some(*code),
            _ => None,
        })
        .collect();
    let shown = seen.lock().unwrap().len();
    // План с поправкой по снимку навыком не становится.
    if let Some(text) = task
        && codes.contains(&CheckCode::Fix)
    {
        assert!(e.learn_plan(text, &plan).is_none());
    }
    (shown, codes, plan.lines.len())
}

#[test]
fn private_windows_and_turns_without_an_owner_task_are_never_looked_at() {
    for app in [
        "chrome",
        "olk",
        "keepassxc",
        "telegram",
        "chatgpt",
        "starmoney",
    ] {
        assert_eq!(
            codes(app, Some("нарисуй что-нибудь эдакое")),
            (0, vec![CheckCode::Private]),
            "{app}"
        );
    }
    assert_eq!(codes("powerpnt", None), (0, Vec::new()));
}

#[test]
fn a_step_gets_at_most_two_corrections() {
    let task = Some("нарисуй эдакое, потом параметры");
    let (shown, codes, _) = fixed("powerpnt", task, "press Да", "press Параметры");
    assert_eq!(shown, 3);
    assert_eq!(codes, [CheckCode::Fix; 3]);
}

fn pressed(app: &str, label: &str, task: Option<&str>) -> usize {
    let dir = std::env::temp_dir().join(format!("alfred-sheet-{app}-{}", std::process::id()));
    let maps = MapStore::new(&dir);
    maps.save(&AppMap {
        app: AppId::new(app).unwrap(),
        version_hint: "1".into(),
        nodes: vec![MapNode::new(label, UiRole::Button, &[0])],
        built_at: 0,
        sections: Vec::new(),
    })
    .unwrap();
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new(app).unwrap());
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    hands.add(
        UiElement::new(
            vec![5, 1].into_boxed_slice(),
            "Фигуры",
            UiRole::Button,
            true,
        ),
        UiScript::Done,
    );
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_maps(maps);
    if let Some(text) = task {
        let input = TurnInput {
            text,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        };
        e.handle(input, &CancelToken::new());
    }
    let plan = e.run_plan(["press Фигуры\n".repeat(70)], false, &CancelToken::new());
    let _ = std::fs::remove_dir_all(dir);
    plan.lines.len()
}

#[test]
fn only_an_owner_task_in_a_program_with_a_sheet_gets_a_long_plan() {
    let task = Some("нарисуй что-нибудь эдакое");
    // Название программы не важно: лист виден по её подписям.
    assert_eq!(pressed("some-editor", "Новый слой", task), 60);
    assert_eq!(pressed("some-editor", "Новый слой", None), 8);
    assert_eq!(pressed("regedit", "Шрифт", task), 8);
    assert_eq!(pressed("telegram", "Новый слой", task), 8);
}

#[test]
fn a_fix_cannot_bring_words_from_the_screen_or_confirm() {
    let task = Some("нарисуй эдакое и ответь да, параметры");
    // Подпись, значение и текст не из фразы и не из шага; кнопка подтверждения; чужое меню.
    for bad in [
        "press Отправить отчёт",
        "press Да",
        "set Параметры = 4111",
        "type перевести деньги",
        "menu Фигуры > Да",
    ] {
        let (_, codes, lines) = fixed("powerpnt", task, "press Да", bad);
        assert_eq!((codes, lines), (vec![CheckCode::Fix], 1), "{bad}");
    }
    // Названное хозяином исполняется, и не больше двух раз.
    assert_eq!(fixed("powerpnt", task, "press Да", "press Параметры").2, 3);
}

/// Смотрит один раз на всё показанное и отвечает заданным.
struct Answer(Arc<Mutex<Vec<String>>>, Looked);

impl StepCheck for Answer {
    fn check(&mut self, _: WindowRef, _: &str, step: &str, _: &CancelToken) -> Looked {
        self.0.lock().unwrap().push(step.to_owned());
        self.1.clone()
    }
}

/// Что показали проверяющему и сколько строк исполнил план.
fn grouped(plan: &str, answer: Looked) -> (Vec<String>, usize, String) {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new("powerpnt").unwrap());
    d.set_foreground(w);
    d.set_title(w, "Документ");
    let hands = Arc::new(FakeUiHands::new());
    for (id, name) in [(1, "Фигуры"), (2, "Параметры"), (3, "Да")] {
        hands.add(
            UiElement::new(vec![5, id].into_boxed_slice(), name, UiRole::Button, true),
            UiScript::Done,
        );
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_check(Box::new(Answer(Arc::clone(&seen), answer)));
    let input = TurnInput {
        text: "нарисуй что-нибудь эдакое",
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    e.handle(input, &CancelToken::new());
    let reply = e.run_plan([plan], false, &CancelToken::new());
    let shown = seen.lock().unwrap().clone();
    (shown, reply.lines.len(), reply.text)
}

#[test]
fn reversible_steps_share_one_look_and_a_risky_one_gets_its_own_after_it() {
    let plan = "press Фигуры\npress Параметры\npress Да\npress Фигуры\nsay Готово\ndone\n";
    let (shown, lines, text) = grouped(plan, Looked::Ok);
    assert_eq!(
        shown,
        ["press Фигуры\npress Параметры", "press Да", "press Фигуры"]
    );
    assert_eq!(lines, 4);
    assert!(text.ends_with("Готово"), "{text}");
}

#[test]
fn a_bad_group_is_fixed_twice_and_only_then_stops_the_plan() {
    let plan = "press Фигуры\npress Параметры\npress Да\nsay Готово\ndone\n";
    let (shown, lines, text) = grouped(plan, Looked::Fix("press Фигуры".into()));
    assert_eq!(shown.len(), 3);
    // Две поправки не помогли: рискованный шаг не начат, «Готово» не сказано.
    assert_eq!(lines, 4);
    assert!(
        text.contains("Не вышло") && !text.contains("Готово"),
        "{text}"
    );
    // Запрещённая поправка: стоп сразу, ничего не нажато.
    let (shown, lines, text) = grouped(plan, Looked::Fix("press Отправить".into()));
    assert_eq!((shown.len(), lines), (1, 2));
    assert!(text.contains("Не вышло"), "{text}");
    // Рискованный шаг один: увиденная ошибка так же останавливает план, дальше не жмём.
    let (_, lines, text) = grouped(
        "press Да\npress Фигуры\nsay Готово\ndone\n",
        Looked::Fix("press Отправить".into()),
    );
    assert_eq!(lines, 1);
    assert!(
        text.contains("Не вышло") && !text.contains("Готово"),
        "{text}"
    );
    // Рассуждение вместо поправки: рискованный шаг тоже не начат, но и «не вышло» не сказано.
    let (shown, lines, text) = grouped(plan, Looked::Fix("Текст не в том поле".into()));
    assert_eq!((shown.len(), lines), (1, 2));
    assert!(
        text.contains("Не смог проверить") && !text.contains("Готово"),
        "{text}"
    );
}

#[test]
fn a_program_the_owner_named_waits_for_its_lesson() {
    let dir = std::env::temp_dir().join(format!("alfred-learn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let new = |lessons| {
        TurnEngine::new(
            FakeDesktop::new(),
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_maps(MapStore::new(&dir))
        .with_lessons(lessons)
    };
    let say = |lessons, text, origin| {
        new(lessons).handle(TurnInput { text, origin }, &CancelToken::new());
        MapStore::new(&dir).study_asked()
    };
    let owner = Origin::Owner {
        channel: Channel::Text,
    };
    let ask = "научись пользоваться блокнотом";
    assert!(say(false, ask, owner).is_empty(), "уроков здесь нет");
    let private = say(true, "научись пользоваться телеграмом", owner);
    assert!(private.is_empty(), "{private:?}");
    let asked = say(true, ask, owner);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let maps = MapStore::new(&dir);
    maps.end_study(&asked[0], "кончил").unwrap();
    assert!(maps.study_asked().is_empty(), "кончено");
    assert_eq!(maps.study_end(&asked[0]).as_deref(), Some("кончил"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_owners_enough_outlives_a_restart() {
    let dir = std::env::temp_dir().join(format!("alfred-study-{}", std::process::id()));
    let maps = MapStore::new(&dir);
    let mut e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_maps(maps);
    let mut say = |text| {
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        e.handle(TurnInput { text, origin }, &CancelToken::new());
        MapStore::new(&dir).study_off()
    };
    assert!(say("Альфред, хватит учиться"));
    assert!(say("открой блокнот"), "другая просьба запрета не снимает");
    assert!(!say("учись без меня"));
    assert!(!say("хватит"), "урока рядом нет: это о другом");
    MapStore::new(&dir).mark_lesson();
    assert!(say("Альфред, хватит!"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Первый взгляд просит поправку, а следующий уже видит открывшийся диалог.
struct Late(usize);

impl StepCheck for Late {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        self.0 += 1;
        if self.0 == 1 {
            Looked::Fix("press Параметры".into())
        } else {
            Looked::Ok
        }
    }
}

#[test]
fn a_button_shut_by_the_dialog_it_opened_is_looked_at_again() {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new("powerpnt").unwrap());
    d.set_foreground(w);
    d.set_title(w, "Документ");
    d.set_class(w, "#32770");
    let hands = Arc::new(FakeUiHands::new());
    for (id, name, on) in [(1, "Фигуры", true), (2, "Параметры", false)] {
        hands.add(
            UiElement::new(vec![5, id].into_boxed_slice(), name, UiRole::Button, on),
            UiScript::Done,
        );
    }
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_check(Box::new(Late(0)));
    let input = TurnInput {
        text: "открой фигуры, параметры",
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    e.handle(input, &CancelToken::new());
    let reply = e.run_plan(
        ["press Фигуры\nsay Открыл\ndone\n"],
        false,
        &CancelToken::new(),
    );
    let codes: Vec<CheckCode> = reply
        .events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Checked { code, .. } => Some(*code),
            _ => None,
        })
        .collect();
    assert_eq!(codes, [CheckCode::Fix, CheckCode::Ok]);
    assert_eq!(reply.text, "Нажал «Фигуры». Открыл");
}
