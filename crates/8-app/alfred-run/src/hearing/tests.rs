#![allow(clippy::assert_is_empty)]

use super::text::{diff_segments, strip_correction};
use super::*;
use alfred_domain::{ActionKind, AppId};
use alfred_fuzzy::HotKind;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap()
}

fn known(n: &str, trivial: bool) -> Probe {
    Probe::Known {
        kind: Some(ActionKind::CloseApp { app: app(n) }),
        trivial,
        parts: 1,
    }
}

fn hearing() -> Hearing {
    let mut h = Hearing::new();
    h.set_second_wait(Duration::from_millis(20));
    h.refresh(1, |hot| {
        hot.add(HotKind::App, &["блокнот", "notepad"]);
        hot.add(HotKind::App, &["блокнок"]);
        hot.add(HotKind::App, &["хром", "chrome"]);
        hot.add(HotKind::Name, &["маша"]);
        hot.keep("закрой");
        hot.keep("открой");
    });
    h
}

#[test]
fn correction_prefixes_are_cut() {
    assert_eq!(
        strip_correction("Нет, я сказал открой блокнот"),
        ("открой блокнот", true)
    );
    assert_eq!(
        strip_correction("не то, закрой хром"),
        ("закрой хром", true)
    );
    assert_eq!(
        strip_correction("открой блокнот"),
        ("открой блокнот", false)
    );
    // Одно «не то» без команды — не исправление.
    assert_eq!(strip_correction("не то"), ("не то", false));
}

#[test]
fn diff_pairs_by_position_or_middle() {
    assert_eq!(
        diff_segments("открой пукнот", "открой блокнот"),
        [("пукнот".to_owned(), "блокнот".to_owned())]
    );
    assert_eq!(
        diff_segments("открой гугл хрон сейчас", "открой хром сейчас"),
        [("гугл хрон".to_owned(), "хром".to_owned())]
    );
    assert!(diff_segments("а б в г д", "ж").is_empty());
}

#[test]
fn lexicon_ambiguity_with_risky_action_asks_and_one_word_picks() {
    let mut h = hearing();
    let mut probe = |t: &str| {
        if t.contains("блокнок") {
            known("blog", false)
        } else if t.contains("блокнот") {
            known("notepad", false)
        } else {
            Probe::Unknown
        }
    };
    let d = h.decide("закрой блокнос", None, &mut probe);
    let Decision::Ask { question, .. } = d else {
        unreachable!("ждали вопрос: {d:?}");
    };
    assert!(
        question == "Блокнот или блокнок?" || question == "Блокнок или блокнот?",
        "{question}"
    );
    // Новая просьба с тем же словом или с числом ответом не считается: иначе вместо «открой»
    // исполнилось бы предложенное «закрой».
    let c = h.clarify.take().unwrap();
    // И отказ от названного не выбирает его.
    for other in [
        "открой блокнот",
        "открой второй результат",
        "ещё раз",
        "не блокнот",
        "нет, не второй",
        "только не блокнот",
        "блокнот не надо",
        "блокнот нет",
    ] {
        assert_eq!(h.pick(&c, other), None, "{other}");
    }
    assert!(h.pick(&c, "нет, закрой блокнот").is_some());
    for second in [
        "давай второй",
        "ну второй",
        "лучше второй",
        "не то, я сказал второй",
    ] {
        assert_eq!(h.pick(&c, second), Some(1), "{second}");
    }
    h.clarify = Some(c);
    // Ответ одним словом: выбран «блокнот», исполняется вся фраза с ним.
    let d = h.decide("блокнот", None, &mut probe);
    let Decision::Run { text, lessons, .. } = d else {
        unreachable!("ждали исполнение: {d:?}");
    };
    assert_eq!(text, "закрой блокнот");
    // И звучание «блокнос» запоминается как «блокнот» (если этот вариант был выбран).
    assert!(lessons.iter().all(|(_, t)| t == "блокнот"));
}

#[test]
fn lexicon_ambiguity_with_trivial_actions_does_not_ask() {
    let mut h = hearing();
    let mut probe = |t: &str| {
        if t.contains("блокнок") {
            known("blog", true)
        } else if t.contains("блокнот") {
            known("notepad", true)
        } else {
            Probe::Unknown
        }
    };
    assert!(matches!(
        h.decide("закрой блокнос", None, &mut probe),
        Decision::Run { .. }
    ));
}

#[test]
fn a_dangerous_guess_of_the_dictionary_is_not_executed() {
    let mut h = hearing();
    let mut probe = |t: &str| match t {
        "закрой блокнот" => known("notepad", false),
        "открой блокнот" => known("notepad", true),
        _ => Probe::Unknown,
    };
    let Decision::Run { text, said, .. } = h.decide("закрой блакнот", None, &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(text, "закрой блакнот");
    assert_eq!(said, "услышано: закрой блакнот / закрой блокнот");
    assert_eq!(
        h.fix_partial("закрой блакнот", &mut probe),
        "закрой блакнот"
    );
    // Безопасная догадка по-прежнему исполняется сразу.
    let Decision::Run { text, .. } = h.decide("открой блакнот", None, &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(text, "открой блокнот");
    assert_eq!(
        h.fix_partial("открой блакнот", &mut probe),
        "открой блокнот"
    );
}

#[test]
fn the_dictionary_corrects_only_what_the_code_would_not_understand() {
    let mut h = Hearing::new();
    h.refresh(1, |hot| {
        hot.add(HotKind::App, &["блокнот", "notepad"]);
        hot.add(HotKind::App, &["калькулятор", "калик"]);
        hot.keep("открой");
    });
    let mut probe = |t: &str| {
        let parts = usize::from(t.starts_with("открой блокнот")) + usize::from(t.ends_with("тише"));
        match parts {
            0 => Probe::Unknown,
            _ => Probe::Known {
                kind: Some(ActionKind::OpenApp {
                    app: app("notepad"),
                }),
                trivial: true,
                parts,
            },
        }
    };
    let mut ran = |heard: &str| match h.decide(heard, None, &mut probe) {
        Decision::Run { text, said, .. } => (text, said),
        d @ Decision::Ask { .. } => unreachable!("{d:?}"),
    };
    let alone = |t: &str| (t.to_owned(), t.to_owned());
    // Начало понятно и так: остаток уйдёт мозгу словами хозяина, без «калик».
    let whole = "открой блокнот и напиши для коллег";
    assert_eq!(ran(whole), alone(whole));
    // С догадкой код понимает больше.
    assert_eq!(ran("открой блакнот").0, "открой блокнот");
    // Не понял ни так ни так: коду сказанное, мозгу оба варианта.
    assert_eq!(
        ran("напиши для коллег"),
        (
            "напиши для коллег".to_owned(),
            "услышано: напиши для коллег / напиши для калик".to_owned()
        )
    );
    // Тот же «блокнот» в другом падеже мозгу ничего не говорит.
    assert_eq!(ran("что в блокноте"), alone("что в блокноте"));
}

#[test]
fn the_second_ear_alone_never_closes() {
    let mut h = hearing();
    let mut probe = |t: &str| match t {
        "закрой блокнот" => known("notepad", false),
        _ => Probe::Unknown,
    };
    let alt = Pending::ready(Some("закрой блокнот"));
    let Decision::Run { text, said, .. } = h.decide("не закрывай блокнот", Some(&alt), &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(text, "не закрывай блокнот");
    assert_eq!(said, "услышано: не закрывай блокнот / закрой блокнот");
}

#[test]
fn the_second_ear_neither_closes_a_tab_nor_deletes_a_file() {
    use alfred_domain::{ActionKind, AppId, Target, WebTabOp};
    let mut h = hearing();
    let kind = |kind| Probe::Known {
        kind: Some(kind),
        trivial: true,
        parts: 1,
    };
    let mut probe = |t: &str| match t {
        "закрой вкладку" => kind(ActionKind::WebTab {
            op: WebTabOp::Close,
        }),
        "удали файл отчёт" => kind(ActionKind::DeleteFile {
            query: Target::new("отчёт"),
        }),
        "открой блокнот" => kind(ActionKind::OpenApp {
            app: AppId::new("notepad").unwrap_or_else(|| unreachable!()),
        }),
        "закрой хром" => known("chrome", false),
        _ => Probe::Unknown,
    };
    let mut run = |heard: &str, second: &str| {
        let alt = Pending::ready(Some(second));
        match h.decide(heard, Some(&alt), &mut probe) {
            Decision::Run { text, .. } => Some(text),
            Decision::Ask { .. } => None,
        }
    };
    for (heard, second) in [
        ("прикрой вкладку", "закрой вкладку"),
        ("не удаляй файл отчёт", "удали файл отчёт"),
        ("не открывай блокнот", "открой блокнот"),
    ] {
        assert_eq!(run(heard, second).as_deref(), Some(heard));
    }
    // Безобидное второе мнение по-прежнему помогает.
    let helped = run("отрой блокнотик", "открой блокнот");
    assert_eq!(helped.as_deref(), Some("открой блокнот"));
    // «Не» расслышал только второй: вопрос вместо закрытия.
    assert_eq!(run("закрой хром", "не закрой хром"), None);
    assert_eq!(run("закрой вкладку", "не закрывай вкладку"), None);
}

#[test]
fn a_word_of_a_request_is_never_taught_to_be_a_name() {
    let mut h = hearing();
    h.refresh(2, |hot| {
        hot.add(HotKind::Name, &["ключи"]);
        hot.keep("включи");
    });
    h.after_turn("включи свет", false);
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run { lessons, .. } = h.decide("ключи свет", None, &mut probe) else {
        unreachable!();
    };
    assert_eq!(lessons, []);
}

#[test]
fn ordinal_reply_picks_option() {
    let mut h = hearing();
    let mut probe = |t: &str| {
        if t.contains("блокнок") {
            known("blog", false)
        } else if t.contains("блокнот") {
            known("notepad", false)
        } else {
            Probe::Unknown
        }
    };
    assert!(matches!(
        h.decide("закрой блокнос", None, &mut probe),
        Decision::Ask { .. }
    ));
    let Decision::Run { text, .. } = h.decide("второй", None, &mut probe) else {
        unreachable!();
    };
    assert!(text.starts_with("закрой "));
}

#[test]
fn unrelated_reply_drops_the_question() {
    let mut h = hearing();
    let mut probe = |t: &str| {
        if t.contains("блокнок") || t.contains("блокнот") {
            known("notepad", false)
        } else {
            Probe::Unknown
        }
    };
    // Оба варианта дают одно действие: вопроса нет вовсе.
    assert!(matches!(
        h.decide("закрой блокнос", None, &mut probe),
        Decision::Run { .. }
    ));
    assert!(h.clarify.is_none());
}

#[test]
fn brain_gets_both_hypotheses_when_code_understands_neither() {
    let mut h = hearing();
    let alt = Pending::ready(Some("позвони маша"));
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run {
        said, text, info, ..
    } = h.decide("позвони маше", Some(&alt), &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(said, "услышано: позвони маше / позвони маша");
    assert_eq!(text, "позвони маше");
    assert_eq!(info.second, Some(false));
}

#[test]
fn single_hypothesis_goes_to_brain_as_is() {
    let mut h = hearing();
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run { said, .. } = h.decide("сделай что-нибудь", None, &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(said, "сделай что-нибудь");
}

#[test]
fn late_second_is_ignored_without_blocking() {
    let mut h = hearing();
    let (_tx, pending) = Pending::channel();
    let mut probe = |_: &str| Probe::Unknown;
    let t = Instant::now();
    let d = h.decide("сделай что-нибудь", Some(&pending), &mut probe);
    assert!(t.elapsed() < Duration::from_millis(500));
    assert!(matches!(
        d,
        Decision::Run {
            info: Info { second: None, .. },
            ..
        }
    ));
}

#[test]
fn rephrase_after_failure_yields_lesson_only_for_similar_sounding_dictionary_words() {
    let mut h = hearing();
    h.after_turn("открой пукнот", false);
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run { lessons, .. } = h.decide("открой блокнот", None, &mut probe)
    else {
        unreachable!();
    };
    assert_eq!(lessons.len(), 1);
    assert_eq!(lessons[0].1, "блокнот");
    // Совсем другое слово по звучанию (перефраз, а не исправление слуха) не учится.
    h.after_turn("запусти калькулятор", false);
    let Decision::Run { lessons, .. } = h.decide("открой хром", None, &mut probe) else {
        unreachable!();
    };
    assert!(lessons.is_empty());
}

#[test]
fn old_failure_is_not_a_correction() {
    let mut h = hearing();
    h.after_turn("открой пукнот", false);
    h.last.as_mut().unwrap().at = Instant::now()
        .checked_sub(CORRECTION_WINDOW + Duration::from_secs(1))
        .unwrap();
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run { lessons, .. } = h.decide("открой блокнот", None, &mut probe)
    else {
        unreachable!();
    };
    assert!(lessons.is_empty());
}

#[test]
fn commit_persists_only_keys_and_survives_restart() {
    let dir = std::env::temp_dir().join(format!("alfred-hearing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = hearing();
    h.set_store(HeardStore::open(&dir).unwrap());
    let key = key_of_phrase("пукнот");
    assert_eq!(h.commit(&[(key.clone(), "блокнот".to_owned())]), 1);
    assert_eq!(h.commit(&[(key, "блокнот".to_owned())]), 0);
    let raw = std::fs::read_to_string(dir.join("heard.jsonl")).unwrap();
    assert!(
        !raw.contains("пукнот"),
        "сырое слово хозяина на диске: {raw}"
    );
    let mut again = Hearing::new();
    again.set_store(HeardStore::open(&dir).unwrap());
    assert_eq!(again.learned_len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_from_memory_join_the_dictionary() {
    let mut h = Hearing::new();
    h.set_names(&["Мария Ивановна"]);
    h.refresh(5, |_| {});
    assert!(h.hot().contains("мария ивановна"));
    assert_eq!(
        h.fix("позвони мария иванова").text,
        "позвони мария ивановна"
    );
}
fn flags(h: &mut Hearing, said: &str) -> (bool, bool) {
    let mut probe = |_: &str| Probe::Unknown;
    let Decision::Run {
        own_words,
        corrects,
        ..
    } = h.decide(said, None, &mut probe)
    else {
        unreachable!();
    };
    (own_words, corrects)
}

#[test]
fn correction_flag_needs_similar_sounding_difference() {
    let mut h = hearing();
    h.after_turn("открой пукнот", false);
    assert_eq!(flags(&mut h, "нет я сказал открой блокнот"), (false, true));
    // Другое слово по звуку: это новая просьба, а не поправка слуха.
    let mut h = hearing();
    h.after_turn("открой блокнот", true);
    assert_eq!(flags(&mut h, "нет я сказал закрой хром"), (false, false));
}

#[test]
fn plain_rephrase_counts_only_after_a_failed_turn_and_keeps_own_words() {
    let mut h = hearing();
    h.after_turn("открой пукнот", false);
    assert_eq!(flags(&mut h, "открой блокнот"), (true, true));
    let mut h = hearing();
    h.after_turn("открой пукнот", true);
    assert_eq!(
        flags(&mut h, "открой блокнот"),
        (true, false),
        "прошлое удалось"
    );
    assert_eq!(flags(&mut hearing(), "открой блокнот"), (true, false));
}

#[test]
fn answer_to_a_question_is_not_the_owners_own_phrase() {
    let mut h = hearing();
    h.clarify = Some(Clarify {
        options: vec![
            Choice::new("блокнот", "закрой блокнот", None),
            Choice::new("блог", "закрой блог", None),
        ],
        at: Instant::now(),
    });
    assert_eq!(flags(&mut h, "первый"), (false, false));
}
