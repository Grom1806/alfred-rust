#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use std::time::Instant;

use super::*;

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-skills-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn learned_phrase_is_found_again_with_typos() {
    let mut b = SkillBook::in_memory();
    assert_eq!(
        b.learn("сделай тёмную тему", "notepad", &["set dark on"], 1)
            .unwrap(),
        Learned::New
    );
    let hit = b.lookup("сделай темную тему", "notepad").unwrap();
    assert_eq!(hit.lines, ["set dark on"]);
    // Другая программа - другой контекст.
    assert!(b.lookup("сделай тёмную тему", "chrome").is_none());
    // Совсем другая фраза.
    assert!(b.lookup("закрой всё", "notepad").is_none());
}

#[test]
fn numbers_are_parameters() {
    let mut b = SkillBook::in_memory();
    b.learn("поставь громкость 30", "", &["set volume 30"], 1)
        .unwrap();
    let hit = b.lookup("поставь громкость 75", "").unwrap();
    assert_eq!(hit.lines, ["set volume 75"]);
    assert_eq!(hit.phrase, "поставь громкость {0}");
}

#[test]
fn quoted_text_is_a_parameter_and_cannot_inject_lines() {
    let mut b = SkillBook::in_memory();
    b.learn("напиши «привет»", "notepad", &["type привет"], 1)
        .unwrap();
    let hit = b.lookup("напиши «пока»", "notepad").unwrap();
    assert_eq!(hit.lines, ["type пока"]);
    // Кавычки не пропускают второй строки: управляющих символов в значении нет.
    assert!(
        b.lookup("напиши «a\nopen chrome»", "notepad")
            .is_none_or(|h| h.lines.len() == 1 && !h.lines[0].contains('\n'))
    );
}

#[test]
fn short_phrase_does_not_match_the_start_of_a_longer_one() {
    let mut b = SkillBook::in_memory();
    b.learn("закрой окно браузера", "chrome", &["close chrome"], 1)
        .unwrap();
    assert!(b.lookup("закрой окно", "chrome").is_none());
}

#[test]
fn same_phrase_dedupes_and_counts_uses() {
    let mut b = SkillBook::in_memory();
    b.learn("открой блокнот", "", &["open notepad"], 1).unwrap();
    assert_eq!(
        b.learn("Открой блокнот!", "", &["open notepad"], 2)
            .unwrap(),
        Learned::Seen
    );
    assert_eq!(b.len(), 1);
    assert_eq!(
        b.learn(
            "открой блокнот",
            "",
            &["open notepad", "maximize notepad"],
            3
        )
        .unwrap(),
        Learned::Replaced
    );
    assert_eq!(b.len(), 1);
}

#[test]
fn unfit_plans_are_rejected() {
    let mut b = SkillBook::in_memory();
    assert!(b.learn("раз", "", &[], 1).is_err());
    assert!(b.learn("раз", "", &["type {0}"], 1).is_err());
    assert!(b.learn("раз", "", &["a\nb"], 1).is_err());
    let long = "x".repeat(MAX_LINE_CHARS + 1);
    assert!(b.learn("раз", "", &[&long], 1).is_err());
    assert!(b.learn("...", "", &["open notepad"], 1).is_err());
    assert!(b.is_empty());
}

#[test]
fn failure_removes_a_fresh_skill_but_a_proven_one_survives() {
    let mut b = SkillBook::in_memory();
    b.learn("открой блокнот", "", &["open notepad"], 1).unwrap();
    let hit = b.lookup("открой блокнот", "").unwrap();
    assert!(b.record_failure(&hit).unwrap());
    assert!(b.lookup("открой блокнот", "").is_none());

    b.learn("открой хром", "", &["open chrome"], 1).unwrap();
    let hit = b.lookup("открой хром", "").unwrap();
    for t in 2..8 {
        b.record_success(&hit, t).unwrap();
    }
    assert!(!b.record_failure(&hit).unwrap());
    assert!(b.lookup("открой хром", "").is_some());
}

#[test]
fn a_similar_phrase_is_another_deed() {
    let mut b = SkillBook::in_memory();
    b.learn(
        "включи нумерацию строк и показ пробелов",
        "",
        &["press Вид"],
        1,
    )
    .unwrap();
    assert!(
        b.lookup("выключи нумерацию строк и показ пробелов", "")
            .is_none()
    );
}

#[test]
fn a_plan_that_ignores_a_value_is_not_learned_from_one_try() {
    let mut b = SkillBook::in_memory();
    // С другим числом нажалась бы та же кнопка.
    assert!(
        b.learn("включи канал 3", "", &["press Канал три"], 1)
            .is_err()
    );
    // Которое из двух тридцати чьё, по одному разу не понять.
    assert!(
        b.learn("звук 30 через 30 секунд", "", &["set volume 30"], 1)
            .is_err()
    );
    // На заданиях это доказано вторым набором данных.
    b.teach("включи канал 3", "", &["press Канал три"], None, 1)
        .unwrap();
}

#[test]
fn forget_and_phrases_for() {
    let mut b = SkillBook::in_memory();
    b.learn("открой блокнот", "notepad", &["open notepad"], 1)
        .unwrap();
    b.learn("сохрани файл", "notepad", &["press Сохранить"], 5)
        .unwrap();
    b.learn("открой хром", "chrome", &["open chrome"], 1)
        .unwrap();
    assert_eq!(b.phrases_for("notepad", 10).len(), 2);
    assert_eq!(b.phrases_for("notepad", 1).len(), 1);
    assert!(b.forget_phrase("сохрани файл", "notepad").unwrap());
    assert!(!b.forget_phrase("сохрани файл", "notepad").unwrap());
    assert_eq!(b.phrases_for("notepad", 10), ["открой блокнот"]);
    let hit = b.lookup("открой хром", "chrome").unwrap();
    assert!(b.forget(&hit).unwrap());
    assert!(b.phrases_for("chrome", 10).is_empty());
}

#[test]
fn persists_across_reopen_and_survives_a_torn_tail() {
    let dir = tmp("persist");
    {
        let mut b = SkillBook::open(&dir).unwrap();
        b.learn("открой блокнот", "", &["open notepad"], 1).unwrap();
        b.learn("поставь громкость 30", "", &["set volume 30"], 2)
            .unwrap();
    }
    // Оборванная запись в хвосте файла.
    let path = dir.join("skills.jsonl");
    let mut raw = std::fs::read(&path).unwrap();
    raw.extend_from_slice("{\"key\":\"оборв".as_bytes());
    std::fs::write(&path, raw).unwrap();
    let mut b = SkillBook::open(&dir).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(
        b.lookup("поставь громкость 10", "").unwrap().lines,
        ["set volume 10"]
    );
    // Новая запись после оборванной строки не склеивается с ней.
    b.learn("открой хром", "", &["open chrome"], 3).unwrap();
    let b2 = SkillBook::open(&dir).unwrap();
    assert_eq!(b2.len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failure_and_forget_are_persisted() {
    let dir = tmp("demote");
    let mut b = SkillBook::open(&dir).unwrap();
    b.learn("открой блокнот", "", &["open notepad"], 1).unwrap();
    let hit = b.lookup("открой блокнот", "").unwrap();
    b.record_failure(&hit).unwrap();
    assert!(SkillBook::open(&dir).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cap_evicts_the_least_useful() {
    let mut b = SkillBook::in_memory();
    for i in 0..MAX_SKILLS {
        b.learn(&phrase_no(i), "", &["open notepad"], i as u64)
            .unwrap();
    }
    assert_eq!(b.len(), MAX_SKILLS);
    b.learn("совсем новая фраза", "", &["open chrome"], 99_999)
        .unwrap();
    assert_eq!(b.len(), MAX_SKILLS);
    assert!(b.lookup("совсем новая фраза", "").is_some());
}

fn phrase_no(i: usize) -> String {
    format!(
        "сделай {} {} {}",
        WORDS[i % WORDS.len()],
        WORDS[i / WORDS.len() % WORDS.len()],
        WORDS[i / (WORDS.len() * WORDS.len()) % WORDS.len()]
    )
}

fn full_book(n: usize) -> SkillBook {
    let mut b = SkillBook::in_memory();
    for i in 0..n {
        b.learn(&phrase_no(i), "notepad", &["open notepad"], i as u64)
            .unwrap();
    }
    b
}

const WORDS: [&str; 20] = [
    "быстрое",
    "тихое",
    "большое",
    "малое",
    "новое",
    "старое",
    "частое",
    "редкое",
    "ровное",
    "резкое",
    "мягкое",
    "ясное",
    "общее",
    "личное",
    "срочное",
    "важное",
    "лёгкое",
    "полное",
    "пустое",
    "дальнее",
];

#[test]
fn lookup_over_1000_skills_is_fast_enough_in_debug() {
    let mut b = full_book(1000);
    assert_eq!(b.len(), 1000);
    let t = Instant::now();
    let n = 20;
    for _ in 0..n {
        let _ = b.lookup("сделай быстрое тихое малое", "notepad");
    }
    let ms = t.elapsed().as_secs_f64() * 1e3 / f64::from(n);
    assert!(ms < 40.0, "{ms} мс");
}

#[test]
#[ignore = "замер в release: cargo test -p alfred-plan-cache --release -- --ignored --nocapture"]
fn lookup_over_1000_skills_under_1ms() {
    let mut b = full_book(1000);
    let t = Instant::now();
    let n = 2000;
    for _ in 0..n {
        let _ = b.lookup("сделай быстрое тихое малое", "notepad");
    }
    let ms = t.elapsed().as_secs_f64() * 1e3 / f64::from(n);
    #[allow(clippy::print_stdout)]
    {
        println!("lookup по {} навыкам: {ms:.3} мс", b.len());
    }
    assert!(ms < 1.0, "{ms} мс");
}

#[test]
fn a_taught_way_carries_its_check_to_other_values_and_becomes_a_hint() {
    let mut b = SkillBook::in_memory();
    b.learn("поставь ширину 10", "paint", &["press A", "type 10"], 1)
        .unwrap();
    assert!(b.taught_for("paint", "", 5).is_empty());
    let check = Some("field Ширина = 10");
    b.teach("поставь ширину 10", "paint", &["set Ширина = 10"], check, 2)
        .unwrap();
    let hit = b.lookup("поставь ширину 25", "paint").unwrap();
    assert_eq!(hit.lines, ["set Ширина = 25"]);
    assert_eq!(hit.check.as_deref(), Some("field Ширина = 25"));
    // Удача мозга с одного раза доказанный способ не заменяет.
    b.learn("поставь ширину 40", "paint", &["type 40"], 3)
        .unwrap();
    assert_eq!(
        b.taught_for("paint", "", 5),
        ["поставь ширину {0}: set Ширина = {0}"]
    );
}

#[test]
fn what_another_book_of_the_same_folder_wrote_is_seen_and_kept() {
    let dir = tmp("two-books");
    let mut alfred = SkillBook::open(&dir).unwrap();
    let mut lesson = SkillBook::open(&dir).unwrap();
    lesson
        .teach("ширина 10", "editor", &["set Ширина = 10"], None, 1)
        .unwrap();
    assert!(alfred.lookup("ширина 12", "editor").is_some());
    alfred
        .learn("высота 5", "editor", &["set Высота = 5"], 2)
        .unwrap();
    assert!(lesson.lookup("высота 6", "editor").is_some());
    assert_eq!(SkillBook::open(&dir).unwrap().len(), 2);
}

#[test]
fn two_books_writing_at_once_lose_nothing() {
    let dir = tmp("at-once");
    std::thread::scope(|s| {
        for who in ["первая", "вторая"] {
            let dir = &dir;
            s.spawn(move || {
                let mut book = SkillBook::open(dir).unwrap();
                for n in 0..40 {
                    // Имя программы своё у каждой записи: фразы похожи нарочно.
                    let app = format!("{who}{n}");
                    book.learn("жирный", &app, &["press Жирный"], 1).unwrap();
                }
            });
        }
    });
    assert_eq!(SkillBook::open(&dir).unwrap().len(), 80);
}

#[test]
fn what_an_older_weaker_check_proved_is_dropped() {
    let dir = tmp("old-proof");
    let mut b = SkillBook::open(&dir).unwrap();
    b.learn("жирный", "editor", &["press Жирный"], 1).unwrap();
    b.teach("ширина 10", "editor", &["set Ширина = 10"], None, 1)
        .unwrap();
    let file = dir.join("skills.jsonl");
    let old = std::fs::read_to_string(&file).unwrap();
    assert!(old.contains(",\"proof\":2"));
    std::fs::write(&file, old.replace(",\"proof\":2", "")).unwrap();
    let mut b = SkillBook::open(&dir).unwrap();
    assert!(b.lookup("ширина 12", "editor").is_none());
    assert!(b.lookup("жирный", "editor").is_some());
}

/// Поправка хозяина переживает перезапуск, и урок не возвращает ровно то, что он забраковал.
#[test]
fn a_doubted_way_stays_down_and_a_lesson_cannot_bring_it_back() {
    let dir = tmp("doubt");
    let (ask, wrong) = ("поставь размер 12", ["set Размер = 12"]);
    let mut b = SkillBook::open(&dir).unwrap();
    b.learn(ask, "notepad", &wrong, 1).unwrap();
    b.doubt(ask, "notepad", &wrong, 2).unwrap();
    let mut b = SkillBook::open(&dir).unwrap();
    assert!(b.lookup(ask, "notepad").is_none() && b.is_empty());
    assert!(b.taught_for("notepad", ask, 5).is_empty());
    assert!(b.teach(ask, "notepad", &wrong, None, 3).is_err());
    // Дважды прочитанный итог с разными данными доказывает и без урока, одни и те же данные нет.
    let mut day = SkillBook::in_memory();
    day.doubt(ask, "notepad", &["set Ширина = 12"], 2).unwrap();
    let mut done = |n: u32, read| {
        let (ask, line) = (format!("поставь размер {n}"), format!("set Размер = {n}"));
        day.learn_read(&ask, "notepad", &[&line], read, 3).is_ok()
    };
    assert!(!done(12, true) && !done(12, true) && !done(13, false) && done(14, true));
    // Ровно забракованное возвращает только слово хозяина, сколько раз оно ни выйди.
    let mut day = SkillBook::in_memory();
    day.doubt(ask, "notepad", &wrong, 2).unwrap();
    let again = |b: &mut SkillBook, n: u32| {
        let (ask, line) = (format!("поставь размер {n}"), format!("set Размер = {n}"));
        b.learn_read(&ask, "notepad", &[&line], true, 3).is_ok()
    };
    assert!((13..16).all(|n| !again(&mut day, n)));
    assert!(day.vouch("поставь размер 15", "notepad") && again(&mut day, 16));
    // Одобренное больше не забраковано: после другой ошибки урок его вернёт.
    day.doubt(ask, "notepad", &["set Ширина = 12"], 4).unwrap();
    day.teach(ask, "notepad", &wrong, None, 5).unwrap();
    let right = ["press Лист", "set Размер = 12"];
    b.teach(ask, "notepad", &right, None, 4).unwrap();
    let mut b = SkillBook::open(&dir).unwrap();
    assert_eq!(b.lookup(ask, "notepad").unwrap().lines, right);
    let _ = std::fs::remove_dir_all(&dir);
}

/// «Код» и «год» звучат одинаково: способ со словом хозяина в строках другому слову не подходит.
#[test]
fn a_word_that_only_sounds_the_same_is_another_deed() {
    let mut b = SkillBook::in_memory();
    b.learn("нажми код", "editor", &["press Код"], 1).unwrap();
    b.learn("открой блокнот", "", &["open notepad"], 1).unwrap();
    assert_eq!(template("нажми код").key, template("нажми год").key);
    assert!(b.lookup("нажми год", "editor").is_none());
    assert!(b.lookup("нажми код", "editor").is_some());
    // То же слово, записанное иначе.
    for (learnt, line, said) in [
        ("нажми ещё", "press Ещё", "нажми еще"),
        ("нажми автосумма", "press Автосумма", "нажми авто сумма"),
        ("нажми word", "press Word", "нажми ворд"),
    ] {
        b.learn(learnt, "editor", &[line], 1).unwrap();
        assert!(b.lookup(said, "editor").is_some(), "{said}");
    }
    // Ослышка в слове, которого в строках нет, по-прежнему прощается.
    assert!(b.lookup("открой блакнот", "").is_some());
}

/// 23.12: вместо правки текста запомнился один Escape. Такая запись уходит сама при чтении книги, а
/// способ, открывающий свою программу, остаётся и после перезапуска годится при любом окне.
#[test]
fn a_book_drops_blind_keys_and_keeps_ways_that_work_anywhere() {
    let dir = tmp("anywhere");
    let mut b = SkillBook::open(&dir).unwrap();
    b.learn("исправь список", "openwith", &["key escape"], 1)
        .unwrap();
    b.learn("сделай жирным", "writer", &["key ctrl+b"], 1)
        .unwrap();
    b.learn_anywhere("открой заметки", "notepad", &["open notepad"], false, 1)
        .unwrap();
    b.learn("сохрани как есть", "notepad", &["press Сохранить"], 1)
        .unwrap();
    drop(b);
    // Прежние сборки не отмечали, видел ли кто-нибудь итог.
    let file = dir.join("skills.jsonl");
    let book = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, book.replacen(",\"proof\":1", "", 1)).unwrap();
    let mut b = SkillBook::open(&dir).unwrap();
    assert!(b.lookup("исправь список", "openwith").is_none());
    assert!(b.lookup("сделай жирным", "writer").is_some());
    assert!(b.lookup("открой заметки", "chrome").is_some());
    assert!(b.lookup("сохрани как есть", "chrome").is_none());
    assert!(b.lookup("сохрани как есть", "notepad").is_some());
    // Выученное в самой программе ближе общего.
    b.learn("открой заметки", "chrome", &["press Заметки"], 2)
        .unwrap();
    let hit = b.lookup("открой заметки", "chrome").unwrap();
    assert_eq!(hit.lines, ["press Заметки"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Мозгу показываются разные способы: один и тот же под тремя фразами занял бы всё место.
#[test]
fn alike_ways_are_different_and_fit_the_window() {
    let mut b = SkillBook::in_memory();
    for phrase in ["открой заметки", "покажи мои заметки", "заметки открой"]
    {
        b.learn_anywhere(phrase, "notepad", &["open notepad"], false, 1)
            .unwrap();
    }
    b.learn("открой заметки к нашиду", "player", &["press Заметки"], 1)
        .unwrap();
    let ways = b.alike("заметки-то мне открой", "chrome", 5);
    assert_eq!(ways.len(), 1, "{ways:?}");
    assert!(ways[0].ends_with(": open notepad"), "{ways:?}");
    assert_eq!(b.alike("заметки-то мне открой", "player", 5).len(), 2);
}

/// «Не так» снимает способ только у своей просьбы, а под похожей он записан ещё раз: мозгу его больше
/// не советуют.
#[test]
fn a_way_the_owner_refused_is_not_shown_under_another_wish() {
    let mut b = SkillBook::in_memory();
    for phrase in ["сделай шапку заметнее", "выдели шапку таблицы"]
    {
        b.learn(phrase, "excel", &["press Объединить"], 1).unwrap();
    }
    assert_eq!(b.alike("шапку бы заметнее", "excel", 5).len(), 1);
    b.doubt("сделай шапку заметнее", "excel", &["press Объединить"], 2)
        .unwrap();
    assert!(b.alike("шапку бы заметнее", "excel", 5).is_empty());
    // Сама вторая просьба исполняется как раньше: о ней хозяин ничего не говорил.
    assert!(b.lookup("выдели шапку таблицы", "excel").is_some());
}

/// Способ, который сам открывает свою программу, поправка снимает при любом окне, и из другого окна
/// забракованное не возвращается.
#[test]
fn a_doubted_way_that_works_anywhere_is_down_in_every_window() {
    let ask = |n: u32| format!("открой блокнот размером {n}");
    let tried = |b: &mut SkillBook, field: &str, n: u32| {
        let line = format!("set {field} = {n}");
        b.learn_anywhere(&ask(n), "notepad", &["open notepad", &line], true, 1)
            .is_ok()
    };
    let wrong = ["open notepad", "set Ширина = 12"];
    let mut known = SkillBook::in_memory();
    assert!(tried(&mut known, "Ширина", 12) && known.lookup(&ask(5), "chrome").is_some());
    // Во втором случае способ ещё не запомнился, а хозяин его уже поправил.
    for mut b in [known, SkillBook::in_memory()] {
        b.doubt(&ask(12), "explorer", &wrong, 2).unwrap();
        for window in ["explorer", "notepad", "chrome"] {
            assert!(b.lookup(&ask(5), window).is_none(), "{window}");
        }
        assert!((13..16).all(|n| !tried(&mut b, "Ширина", n)));
        // Новый способ доказан двумя разными размерами, один из них подтвердил хозяин.
        assert!(!tried(&mut b, "Размер", 20) && b.vouch(&ask(20), "explorer"));
        assert!(tried(&mut b, "Размер", 21));
        for window in ["explorer", "notepad", "chrome"] {
            let hit = b.lookup(&ask(5), window).unwrap();
            assert_eq!(hit.lines, ["open notepad", "set Размер = 5"], "{window}");
        }
    }
}
