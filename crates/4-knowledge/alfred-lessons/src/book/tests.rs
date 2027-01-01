//! Тесты книги умений.

#![allow(clippy::expect_used)]
use std::fs;

use super::*;
use crate::practice::Trial;

#[test]
fn book_survives_restart_and_forgets_what_stopped_working() {
    let dir = std::env::temp_dir().join(format!("alfred-mastery-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let path = dir.join("mastery.jsonl");
    let key = Key {
        app: "krita".into(),
        skill: "stroke".into(),
    };
    let ways = ["press a".to_owned(), "press b\npress c".to_owned()];
    let best = Learned::Best {
        way: 1,
        trial: Trial {
            score: 97.0,
            cost: 40,
        },
    };
    let mut book = Book::open(&path).expect("файл книги");
    book.learn(key.clone(), "5.2", &ways, best)
        .expect("файл книги");
    let mut book = Book::open(&path).expect("файл книги");
    assert_eq!(
        book.know_how("krita", "5.2", "", 100),
        "stroke: press b; press c\n"
    );
    assert_eq!(book.know_how("krita", "5.2", "", 10), "");
    assert!(book.mastered(&key, "5.2"));
    // Новая версия программы: учиться заново.
    assert!(!book.mastered(&key, "6.0"));
    book.used(&key, false).expect("файл книги");
    assert!(book.mastered(&key, "5.2"));
    book.used(&key, false).expect("файл книги");
    assert!(!Book::open(&path).expect("файл книги").mastered(&key, "5.2"));
    let _ = fs::remove_dir_all(&dir);
}

/// Просьба хозяина по-русски поднимает способ с английскими кнопками.
#[test]
fn the_wish_brings_its_skill_first() {
    let dir = std::env::temp_dir().join(format!("alfred-wish-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut book = Book::open(&dir.join("mastery.jsonl")).expect("банк");
    let trial = Trial {
        score: 97.0,
        cost: 1,
    };
    for (skill, way) in [
        ("fill", "press Shape Fill > Red"),
        ("text", "press Home > Bold"),
    ] {
        let key = Key {
            app: "slides".into(),
            skill: skill.into(),
        };
        let ways = [way.to_owned()];
        book.learn(key, "1", &ways, Learned::Best { way: 0, trial })
            .expect("банк");
    }
    let first = |wish: &str| {
        let all = book.know_how("slides", "1", wish, 400);
        all.lines().next().unwrap_or_default().to_owned()
    };
    assert_eq!(first(""), "fill: press Shape Fill > Red");
    assert_eq!(first("сделай надпись жирной"), "text: press Home > Bold");
    assert_eq!(first("залей красным"), "fill: press Shape Fill > Red");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn learned_is_not_lost_to_a_failed_write_or_a_stale_book() {
    let dir = std::env::temp_dir().join(format!("alfred-kept-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let open = || Book::open(&dir.join("mastery.jsonl")).expect("банк");
    let key = |skill: &str| Key {
        app: "slides".into(),
        skill: skill.into(),
    };
    let learn = |book: &mut Book, skill: &str, way: &str| {
        let trial = Trial {
            score: 97.0,
            cost: 1,
        };
        let best = Learned::Best { way: 0, trial };
        book.learn(key(skill), "1", &[way.to_owned()], best)
    };
    let (mut lesson, mut work) = (open(), open());
    // Замок не взять: урок не записался.
    let lock = dir.join("bank.lock");
    fs::create_dir_all(&lock).expect("папка");
    assert!(learn(&mut lesson, "fill", "press Red").is_err());
    fs::remove_dir(&lock).expect("папка");
    // Запись соседа заставляет урок перечитать банк; несохранённое при этом цело.
    learn(&mut work, "text", "press Bold").expect("банк");
    learn(&mut lesson, "shape", "press Shape").expect("банк");
    assert!(open().mastered(&key("fill"), "1"));
    // Книга работы помнит старый способ, а урок уже выучил новый: сбои старого не в счёт.
    learn(&mut lesson, "text", "press Strong").expect("банк");
    for _ in 0..2 {
        work.used(&key("text"), false).expect("банк");
    }
    assert!(
        open()
            .know_how("slides", "1", "", 400)
            .contains("press Strong")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn old_book_without_a_cause_is_read() {
    let old =
        r#"{"app":"krita","skill":"stroke","version":"5","level":"limit","score":1.0,"cost":2}"#;
    let line: Line = serde_json::from_str(old).expect("старая строка");
    assert_eq!(line.record.cause, None);
}

#[test]
fn a_skill_mastered_without_reading_the_result_is_learned_again() {
    let mut book = Book::default();
    for skill in ["cell", "shape"] {
        let old = format!(
            r#"{{"app":"sheets","skill":"{skill}","version":"5","level":"mastered","way":"press A","score":98.0,"cost":2}}"#
        );
        let line: Line = serde_json::from_str(&old).expect("старая строка");
        book.records.insert(line.key, line.record);
    }
    let key = |skill: &str| Key {
        app: "sheets".into(),
        skill: skill.into(),
    };
    assert!(!book.mastered(&key("cell"), "5") && book.open_question(&key("cell"), "5"));
    // У фигуры точного итога нет: прежняя запись в силе.
    assert!(book.mastered(&key("shape"), "5"));
    assert!(!book.know_how("sheets", "5", "", 400).contains("cell"));
}

#[test]
fn broken_step_in_real_work_sends_the_skill_back_to_lessons() {
    let mut book = Book::default();
    let key = Key {
        app: "krita".into(),
        skill: "stroke".into(),
    };
    let trial = Trial {
        score: 97.0,
        cost: 1,
    };
    let ways = ["press Инструменты\npress Кисть\ndrag 1,1 > 9,9".to_owned()];
    book.learn(key.clone(), "5", &ways, Learned::Best { way: 0, trial })
        .expect("в памяти");
    assert_eq!(
        book.know_how("krita", "5", "", 200),
        "stroke: press Инструменты; press Кисть; drag …\n"
    );
    let mut step = |step: &str, ok| {
        book.stepped("krita", step, ok).expect("в памяти");
        book.mastered(&key, "5")
    };
    assert!(step("press Кисть", false));
    assert!(step("press Кисть", true), "удача снимает счёт");
    assert!(step("press кисть", false));
    assert!(step("press Инструменты", true), "начало способа не удача");
    assert!(step("press Слои", false), "чужой шаг");
    assert!(!step("press Кисть", false));
}
