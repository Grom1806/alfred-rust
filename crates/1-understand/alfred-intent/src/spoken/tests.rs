use super::*;

fn fixed(text: &str) -> Option<String> {
    match repair(text) {
        Repair::Fixed(t) => Some(t),
        _ => None,
    }
}

#[test]
fn a_correction_replaces_what_it_corrects() {
    for (said, meant) in [
        ("открой хром, ой, то есть блокнот", "открой блокнот"),
        ("закрой хром, а не блокнот", "закрой хром"),
        ("не хром, а блокнот открой", "блокнот открой"),
        (
            "поставь громкость на пятьдесят, нет, на тридцать",
            "поставь громкость на тридцать",
        ),
        (
            "поставь таймер на пять минут, вернее десять",
            "поставь таймер на десять минут",
        ),
        ("открой хром, нет, закрой блокнот", "закрой блокнот"),
        (
            "напомни в пять купить 2 батона, нет, в шесть",
            "напомни в шесть купить 2 батона",
        ),
    ] {
        assert_eq!(fixed(said).as_deref(), Some(meant), "{said}");
    }
}

#[test]
fn unclear_corrections_go_to_the_brain_and_content_is_left_alone() {
    for t in ["удали договор, нет, не надо", "открой хром, нет"] {
        assert_eq!(repair(t), Repair::Unclear, "{t}");
    }
    for t in [
        "напиши нет хлеба",
        "напомни сказать что нет хлеба",
        "почему нет звука",
        "напомни в 5 что нет 2 билетов",
        "напомни в 5 купить хлеб нет 2 батона",
        "открой блокнот",
    ] {
        assert_eq!(repair(t), Repair::Absent, "{t}");
    }
}

#[test]
fn questions_and_negations_never_become_commands() {
    for t in [
        "как закрыть хром",
        "не закрывай хром",
        "хром не закрой",
        "мама сказала закрой дверь",
        "напечатай ну привет",
    ] {
        assert!(as_command(t).is_empty(), "{t}");
    }
    assert!(forbids("удалить договор нельзя") && !forbids("найди почему нельзя"));
    assert!(asks_ability("а можно закрыть хром") && !asks_ability("не мог бы ты закрыть"));
    assert!(forbids("не открывай хром") && forbids("нет, не закрывай"));
    assert!(!forbids("не мог бы ты открыть хром") && !forbids("включи не беспокоить"));
}

fn said(text: &str) -> Option<(String, bool, bool)> {
    match correction(text)? {
        Correction::Bare => None,
        Correction::Said {
            fix, sure, vague, ..
        } => Some((fix, sure, vague)),
    }
}

#[test]
fn a_correction_of_what_is_done_is_told_from_other_talk() {
    for t in ["нет, не так", "Не то.", "неправильно", "ты не понял"]
    {
        assert_eq!(correction(t), Some(Correction::Bare), "{t}");
    }
    for (t, fix, sure) in [
        ("нет, не так, а вот так: на тридцать", "на тридцать", true),
        ("нет, на тридцать", "на тридцать", false),
        ("не то, я просил блокнот", "блокнот", true),
        ("нет, не хром, а блокнот", "блокнот", false),
        ("блокнот, а не хром", "блокнот", false),
        ("не так, закрой хром", "закрой хром", true),
    ] {
        assert_eq!(said(t), Some((fix.to_owned(), sure, false)), "{t}");
    }
    assert_eq!(said("не так громко"), Some(("громко".into(), true, true)));
    assert_eq!(
        said("нет, ещё тише"),
        Some(("ещё тише".into(), false, true))
    );
    for t in [
        "нет",
        "нет, спасибо",
        "нет, не надо",
        "не так ли",
        "нет ли у меня файла",
        "открой хром",
        "не закрывай хром, а открой блокнот",
    ] {
        assert_eq!(correction(t), None, "{t}");
    }
}

#[test]
fn names_keep_the_letters_the_owner_said() {
    assert_eq!(
        said("нет, создай папку Ёлка").map(|s| s.0).as_deref(),
        Some("создай папку Ёлка")
    );
    assert_eq!(
        amended("создай папку Архив", "Ёлка", None).as_deref(),
        Some("создай Ёлка")
    );
    assert_eq!(as_command("папку Ёлка создай"), ["создай папку Ёлка"]);
}

#[test]
fn a_fix_takes_its_place_in_the_previous_request() {
    let ok = |r, f, w| amended(r, f, w);
    assert_eq!(
        ok("поставь громкость на 50", "на 30", None).as_deref(),
        Some("поставь громкость на 30")
    );
    assert_eq!(
        ok("открой хром", "блокнот", Some("хром")).as_deref(),
        Some("открой блокнот")
    );
    // Названо то, чего в просьбе не было, или просьб было две: места поправке не найти.
    assert_eq!(ok("открой хром", "блокнот", Some("эксель")), None);
    assert_eq!(ok("открой хром и сделай потише", "погромче", None), None);
}
