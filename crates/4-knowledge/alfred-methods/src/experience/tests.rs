#![allow(clippy::assert_is_empty)]

use super::*;

fn tried(does: &str, data: Option<&str>, why: Option<&str>) -> Tried {
    Tried {
        does: does.to_owned(),
        data: data.map(str::to_owned),
        ok: why.is_none(),
        seen: true,
        why: why.map(str::to_owned),
    }
}

fn deed(ask: &str, steps: &[Tried], finished: bool, ms: u32) -> Experience {
    Experience::new(&Case {
        app: "app",
        version: "1",
        request: ask,
        tried: steps,
        finished,
        how: WORK,
        checked: None,
        ms,
        at: 7,
    })
    .unwrap()
}

#[test]
fn nothing_of_the_owners_data_is_written() {
    let one = |ask: &str, data: Option<&str>| {
        let e = deed(ask, &[tried("set Поле =", data, None)], true, 10);
        serde_json::to_string(&e).unwrap()
    };
    for (ask, data, secrets) in [
        (
            "Поставь Гену Петрова и «Глеб» в 15 строке",
            None,
            &["ген", "петров", "глеб", "15"][..],
        ),
        (
            "найди договор аренды",
            Some("договоры аренды"),
            &["договор", "аренд"],
        ),
        ("открой a.b@mail.ru и site.ru/x", None, &["mail", "site"]),
        ("поставь размер 42", Some("42"), &["42"]),
        ("замени гену на глеба", None, &["ген", "глеб"]),
        ("напиши дорогая мама я приеду", None, &["мама", "приеду"]),
        (
            "вставь код ab12cd и \"не закрыто слово",
            None,
            &["ab12", "закрыто"],
        ),
        ("заполни поле", Some("секрет с экрана"), &["секрет"]),
        ("открой папку гены петрова", None, &["ген", "петров"]),
    ] {
        let written = one(ask, data).to_lowercase();
        for s in secrets {
            assert!(!written.contains(s), "{ask}: {written}");
        }
    }
    let e = deed(
        "Поставь размер 42",
        &[tried("set Размер =", Some("42"), None)],
        true,
        1,
    );
    assert_eq!(
        (&*e.ask, &*e.steps[0].does),
        ("поставь размер {число}", "set Размер = {число}")
    );
}

#[test]
fn a_miss_on_the_way_teaches_the_right_path_and_warns() {
    let mut diary = Diary::in_memory();
    let steps = [
        tried("menu Правка > Регистр", None, Some("not found")),
        tried("menu Вид > Регистр", None, None),
    ];
    diary
        .note(deed("сделай текст заглавными", &steps, true, 900))
        .unwrap();
    let told = diary.hints("app", "1", "сделай весь текст заглавными", 5);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].starts_with("в прошлый раз") && told[0].ends_with(": menu Вид > Регистр"));
    assert!(told[1].contains("Правка > Регистр (not found), потом вышло: menu Вид"));
    // Другая программа, другая версия и другая просьба.
    assert!(
        diary
            .hints("other", "1", "сделай текст заглавными", 5)
            .is_empty()
    );
    assert_eq!(
        diary.hints("app", "2", "сделай текст заглавными", 5).len(),
        1
    );
    assert_eq!(diary.hints("app", "1", "закрой окно справки", 5).len(), 1);
    // Шаг снова вышел: больше не предупреждаем.
    let again = [tried("menu Правка > Регистр", None, None)];
    diary.note(deed("нажми кнопку", &again, true, 900)).unwrap();
    assert!(diary.hints("app", "1", "закрой окно справки", 5).is_empty());
}

#[test]
fn homework_is_what_failed_or_was_slow_and_leaves_when_learned() {
    let mut diary = Diary::in_memory();
    let ok = [tried("press Ок", None, None)];
    let bad = [tried("press Ок", None, Some("timeout"))];
    diary.note(deed("сделай фон", &ok, true, 100)).unwrap();
    diary
        .note(deed("сделай таблицу", &ok, true, 9_000))
        .unwrap();
    diary.note(deed("открой вкладку", &bad, true, 100)).unwrap();
    diary.note(deed("закрой окно", &ok, false, 100)).unwrap();
    diary.note(deed("закрой окно", &ok, false, 100)).unwrap();
    let asks =
        |d: &mut Diary| -> Vec<String> { d.homework(9).into_iter().map(|d| d.last.ask).collect() };
    assert_eq!(
        asks(&mut diary),
        ["закрой окно", "открой вкладку", "сделай таблицу"]
    );
    // Из просьбы, где слова неизвестны, задания не выйдет.
    diary.note(deed("закрой петрова", &bad, true, 1)).unwrap();
    let work = diary.practice("app", 9);
    assert_eq!(work.len(), 3, "{work:?}");
    assert!(diary.practice("other", 9).is_empty());
    diary.forget(Some(("app", "закрой петрова"))).unwrap();
    diary.note(deed("открой вкладку", &ok, true, 100)).unwrap();
    assert_eq!(asks(&mut diary), ["закрой окно", "сделай таблицу"]);
}

#[test]
fn a_forgotten_deed_leaves_the_file_too() {
    let dir = std::env::temp_dir().join(format!("alfred-forget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ok = [tried("press Ок", None, None)];
    let mut diary = Diary::open(&dir).unwrap();
    for ask in ["открой папку 5", "сделай фон"] {
        diary.note(deed(ask, &ok, true, 1)).unwrap();
    }
    let left = || Diary::open(&dir).unwrap().deeds().len();
    assert_eq!(diary.forget(Some(("other", "сделай фон"))).unwrap(), 0);
    assert_eq!(diary.forget(Some(("app", "Открой папку 7"))).unwrap(), 1);
    assert_eq!(left(), 1);
    assert_eq!(diary.forget(None).unwrap(), 1);
    assert_eq!(left(), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_processes_share_one_file_and_a_torn_line_is_skipped() {
    let dir = std::env::temp_dir().join(format!("alfred-experience-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut a, mut b) = (Diary::open(&dir).unwrap(), Diary::open(&dir).unwrap());
    let ok = [tried("press Ок", None, None)];
    a.note(deed("первое дело", &ok, true, 1)).unwrap();
    b.note(deed("поставь дело", &ok, true, 1)).unwrap();
    assert_eq!(a.deeds().len(), 2);
    let file = dir.join("experience.jsonl");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes.truncate(bytes.len() - 9);
    std::fs::write(&file, bytes).unwrap();
    a.note(deed("последнее дело", &ok, true, 1)).unwrap();
    let asks: Vec<String> = Diary::open(&dir)
        .unwrap()
        .deeds()
        .into_iter()
        .map(|d| d.last.ask)
        .collect();
    assert_eq!(asks, ["первое дело", "последнее дело"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
