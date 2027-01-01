//! «Нажми …», «напечатай …», «открой меню …»: разбор живой фразы.

#![allow(clippy::unnecessary_wraps)]

use alfred_domain::{ActionKind, AppId, Target};
use alfred_intent::Parser;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn kind(text: &str) -> Option<ActionKind> {
    Parser::default().parse(text).map(|p| p.kind)
}

fn press(app: Option<AppId>, name: &str) -> Option<ActionKind> {
    Some(ActionKind::Press {
        app,
        target: Target::new(name),
    })
}

fn typed(text: &str) -> Option<ActionKind> {
    Some(ActionKind::TypeText {
        text: Target::new(text),
    })
}

#[test]
fn press_verbs_and_noise_words() {
    for t in [
        "нажми Сохранить",
        "Нажми на Сохранить",
        "нажми на кнопку Сохранить",
        "Альфред, нажми на кнопку «Сохранить»",
        "кликни Сохранить",
        "жми Сохранить",
        "нажать Сохранить",
        "нажми-ка Сохранить",
        "press Сохранить",
        "click Сохранить",
        "нажми Сохранить пожалуйста",
    ] {
        assert_eq!(kind(t), press(None, "Сохранить"), "{t}");
    }
}

#[test]
fn press_in_a_named_program_with_case_forms() {
    for t in [
        "нажми Сохранить в блокноте",
        "нажми на Сохранить в программе блокнот",
        "нажми на кнопку Сохранить в Блокноте",
    ] {
        assert_eq!(kind(t), press(Some(app("notepad")), "Сохранить"), "{t}");
    }
    // Слово «в» без программы остаётся частью имени.
    assert_eq!(
        kind("нажми Вставить в таблицу"),
        press(None, "Вставить в таблицу")
    );
}

#[test]
fn press_hears_mistakes_but_not_too_loose_ones() {
    assert_eq!(kind("нажме Сохранить"), press(None, "Сохранить"));
    assert!(kind("нажми").is_none());
    assert!(kind("нажми на кнопку").is_none());
}

#[test]
fn press_keeps_the_tail() {
    let mut p = Parser::default();
    let r = p.parse("нажми Сохранить и закрой блокнот");
    assert_eq!(r.as_ref().map(|r| r.kind.clone()), press(None, "Сохранить"));
    assert_eq!(r.and_then(|r| r.tail), Some("закрой блокнот"));
    // «и закрыть» внутри имени кнопки не ломает имя, если дальше нет глагола действия.
    assert_eq!(
        kind("нажми Сохранить и выйти"),
        press(None, "Сохранить и выйти")
    );
}

#[test]
fn type_text_and_its_verbs() {
    for t in [
        "напечатай привет мир",
        "Альфред, напечатай привет мир",
        "введи привет мир",
        "напиши привет мир",
        "напечатай текст привет мир",
        "напиши привет мир пожалуйста",
    ] {
        assert_eq!(kind(t), typed("привет мир"), "{t}");
    }
}

#[test]
fn write_to_a_person_goes_to_the_brain() {
    for t in [
        "напиши маме привет",
        "напиши привет маме",
        "напиши ему что я опоздаю",
        "напиши в телеграм привет",
        "напиши Васе привет",
        "напиши письмо начальнику",
        "напиши сообщение",
    ] {
        assert_eq!(kind(t), None, "{t}");
    }
    // «Напечатай» и «введи» это набор в окне.
    assert_eq!(kind("напечатай маме привет"), typed("маме привет"));
}

/// Просьба «напечатай тут привет на трёх языках и сделай окно на весь экран» набралась дословно.
#[test]
fn a_named_place_or_a_second_request_is_not_typed() {
    for t in [
        "напечатай тут привет на трёх языках и сделай окно на весь экран",
        "введи в телеграм привет",
        "напечатай жду ответа и отправь",
        "напечатай привет, а после отправь",
        "напиши привет, открой хром",
        "напиши «кот» прописными",
    ] {
        assert_eq!(kind(t), None, "{t}");
    }
    // Диктовка в кавычках набирается целиком, а код с названным местом мозгу не уходит.
    let mut p = Parser::default();
    let r = p.parse("напечатай «сохрани и закрой» и нажми энтер");
    assert_eq!(r.as_ref().and_then(|r| r.tail), Some("нажми энтер"));
    assert_eq!(r.map(|r| r.kind), typed("сохрани и закрой"));
    assert!(kind("введи в поле код 4512").is_some());
}

/// Живой прогон 23.12: просьба сочинить записку напечаталась дословно.
#[test]
fn a_described_text_is_composed_not_typed() {
    for t in [
        "напечатай вежливую записку соседу, что завтра будет шумный ремонт",
        "напиши пару строк о том, как доехать до дачи",
        "напечатай короткое объявление о продаже велосипеда",
    ] {
        assert_eq!(kind(t), None, "{t}");
    }
    // Готовое значение мозгу не нужно и не уходит.
    assert_eq!(kind("введи код 4512"), typed("код 4512"));
    assert!(kind("напечатай «знаю, что приду»").is_some());
}

#[test]
fn type_after_open_in_a_chain() {
    let mut p = Parser::default();
    let r = p.parse("открой блокнот и потом напиши привет");
    assert_eq!(r.as_ref().and_then(|r| r.tail), Some("напиши привет"));
    let tail = r.and_then(|r| r.tail).unwrap_or("");
    assert_eq!(p.parse(tail).map(|p| p.kind), typed("привет"));
}

#[test]
fn menu_path() {
    let menu = |app, path: &str| {
        Some(ActionKind::MenuSelect {
            app,
            path: Target::new(path),
        })
    };
    assert_eq!(
        kind("открой меню Файл, Сохранить как"),
        menu(None, "Файл, Сохранить как")
    );
    assert_eq!(
        kind("открой меню файл потом сохранить как"),
        menu(None, "файл, сохранить как")
    );
    assert_eq!(
        kind("открой меню Файл, Сохранить как в блокноте"),
        menu(Some(app("notepad")), "Файл, Сохранить как")
    );
    // Обычное открытие и неизвестное «меню» не задеты.
    assert_eq!(
        kind("открой блокнот"),
        Some(ActionKind::OpenApp {
            app: app("notepad")
        })
    );
    assert_eq!(kind("открой меню"), None);
}

#[test]
fn hands_never_allow_early_start() {
    for t in ["нажми Сохранить", "напечатай привет", "открой меню Файл"]
    {
        let k = kind(t).unwrap_or_else(|| unreachable!("{t}"));
        assert!(!k.allows_early_start(), "{t}");
    }
}

#[test]
fn money_and_risky_buttons_are_classified_from_speech() {
    use alfred_domain::Reversibility::{Irreversible, Reversible, SpendsMoney};
    for (t, want) in [
        ("нажми Оплатить", SpendsMoney),
        ("нажми на кнопку купить", SpendsMoney),
        ("нажми Удалить", Irreversible),
        ("нажми Отправить", Irreversible),
        ("нажми Сохранить", Reversible),
    ] {
        let k = kind(t).unwrap_or_else(|| unreachable!("{t}"));
        assert_eq!(k.reversibility(), want, "{t}");
    }
}

#[test]
fn look_alike_verbs_are_not_hands() {
    // «выйди» звучит как «введи», но это не ввод текста.
    for t in ["выйди из программы", "выйти", "нажали на газ вчера"]
    {
        assert!(!matches!(kind(t), Some(ActionKind::TypeText { .. })), "{t}");
    }
}

#[test]
fn printing_on_paper_is_not_typing() {
    for phrase in [
        "напечатай это",
        "напечатай этот документ",
        "напечатай таблицу",
    ] {
        assert_ne!(
            kind(phrase),
            typed(phrase.trim_start_matches("напечатай ")),
            "{phrase}"
        );
    }
}
