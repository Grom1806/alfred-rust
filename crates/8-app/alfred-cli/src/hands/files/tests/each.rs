//! Большие дела руками Альфреда: таблица из документов, отмена после перезапуска, чужие папки.

use super::*;
use alfred_domain::{EachRule, EachWork};

fn rule(folder: &str, which: &str, work: EachWork) -> EachRule {
    EachRule {
        folder: Target::new(folder),
        which: Target::new(which),
        work,
    }
}

fn table(name: &str, columns: &[(&str, &str)]) -> EachWork {
    let columns = columns
        .iter()
        .map(|(a, b)| (Target::new(a), Target::new(b)));
    EachWork::Table {
        name: Target::new(name),
        columns: columns.collect(),
    }
}

#[test]
fn forty_bills_become_one_table_and_the_count_is_honest() {
    let r = rig("each-table", &[]);
    for n in 1..=40 {
        let sum = if n == 7 {
            String::new()
        } else {
            format!("Итого: {n},50 €")
        };
        let text = format!("Счёт {n}\nКому: =HYPERLINK(\"http://x\")\n{sum}\n");
        std::fs::write(r.docs.join(format!("счёт {n}.txt")), text).unwrap();
    }
    std::fs::write(r.docs.join("пароли.txt"), "Итого: qwerty").unwrap();
    std::fs::write(r.docs.join("битый.docx"), "x").unwrap();
    let bills = table("Счета", &[("Кому", "Кому"), ("Сумма", "Итого")]);
    let go = CancelToken::new();
    let done = r.hands.each(&rule("документы", "", bills), &go).unwrap();
    let t = &done.told;
    assert_eq!((t.total, t.done, t.failed), (41, 40, 1));
    assert_eq!((t.blank, t.skipped, t.unsure), (1, 1, 0));
    assert_eq!(r.hands.each_missing().as_deref(), Some("1 not done"));
    let made = std::fs::read(r.docs.join("Счета.xlsx")).unwrap();
    let job = alfred_pdf::Job::Read(r.docs.join("Счета.xlsx"));
    let alfred_pdf::Answer::Text(back) = alfred_pdf::worker::here(&job) else {
        panic!("книга не читается");
    };
    let text = back.parts.concat();
    assert!(text.contains("2. битый.docx"), "{text}");
    assert!(
        text.contains("3. счёт 1.txt | =HYPERLINK(\"http://x\") | 1.5"),
        "{text}"
    );
    assert!(text.contains("счёт 40.txt | =HYPERLINK(\"http://x\") | 40.5"));
    assert!(!text.contains("qwerty"));
    // Второй раз прежняя таблица цела.
    let again = table("Счета.xlsx", &[("Сумма", "Итого")]);
    let second = r
        .hands
        .each(&rule("документы", "*.txt", again), &go)
        .unwrap();
    assert_eq!(second.told.table.as_deref(), Some("Счета (2).xlsx"));
    assert_eq!(std::fs::read(r.docs.join("Счета.xlsx")).unwrap(), made);
    second.undo.unwrap()().unwrap();
    assert!(!r.docs.join("Счета (2).xlsx").exists());
    let none = table("Нет", &[("Срок", "Срок оплаты")]);
    let r = r.hands.each(&rule("документы", "", none), &go).map(drop);
    assert!(matches!(r, Err(HandsError::Failed(_))));
}

#[test]
fn names_come_back_after_alfred_was_closed() {
    let names = ["IMG_2.jpg", "IMG_10.jpg"];
    let r = rig("each-restart", &names);
    let log = r.dir.join("each");
    let hands = |r: &Rig| {
        let index = IndexService::spawn(vec![r.docs.clone()], None, BuildOptions::default());
        FsHands::new(
            Guard::from_env(std::slice::from_ref(&r.docs)),
            QuietShell::new(r.dir.join("trash")),
            index.unwrap(),
            vec![(KnownFolder::Documents, r.docs.clone())],
        )
        .with_each_log(log.clone())
    };
    let work = EachWork::Rename(Target::new("Море {n:3}"));
    let go = CancelToken::new();
    let done = hands(&r)
        .each(&rule("документы", "картинки", work), &go)
        .unwrap();
    let example = ("IMG_2.jpg".into(), "Море 001.jpg".into());
    assert_eq!((done.told.done, done.told.example), (2, Some(example)));
    // Альфреда закрыли, отмена из памяти пропала.
    drop(done.undo);
    let next = hands(&r);
    let (files, undo) = next.left_undone().unwrap();
    assert_eq!(files, 2);
    undo().unwrap();
    assert!(names.iter().all(|n| r.docs.join(n).exists()));
    assert!(next.left_undone().is_none());
    // Без имён с датами съёмки менять нечего, и «готово» этим не доказать.
    let work = EachWork::Move(Target::new("{taken:YYYY-MM}"));
    let done = next.each(&rule("документы", "", work), &go).unwrap();
    assert_eq!((done.told.done, done.told.undated), (0, 2));
    // «Стоп» до начала ничего не трогает.
    go.cancel();
    let work = EachWork::Rename(Target::new("x{n}"));
    let done = next.each(&rule("документы", "", work), &go).unwrap();
    assert!(done.told.stopped && done.undo.is_none());
}

#[test]
fn a_pattern_may_lead_to_another_known_folder_but_not_outside() {
    let r = rig("each-base", &["a.pdf"]);
    let go = CancelToken::new();
    let to = |p: &str| EachWork::Move(Target::new(p));
    let done = r
        .hands
        .each(&rule("документы", "*.pdf", to("загрузки/Счета")), &go)
        .unwrap();
    assert_eq!(done.told.done, 1);
    assert!(r.downloads.join("Счета/a.pdf").exists());
    done.undo.unwrap()().unwrap();
    assert!(r.docs.join("a.pdf").exists() && !r.downloads.join("Счета").exists());
    for bad in ["../x", "C:/x", "/etc/x/../y"] {
        let r = r.hands.each(&rule("документы", "", to(bad)), &go).map(drop);
        assert!(r.is_err(), "{bad}");
    }
}

/// Папку хозяин сделал минуту назад, и снимок диска её ещё не знает. Место мозг пишет по-разному.
#[test]
fn a_folder_made_a_moment_ago_is_found_however_its_place_is_said() {
    let dir = std::env::temp_dir().join(format!("alfred-fh-made-now-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (desk, docs) = (dir.join("Desktop"), dir.join("Documents"));
    let photos = desk.join("Проба фото");
    for made in [&photos, &docs] {
        std::fs::create_dir_all(made).unwrap();
    }
    let mut hands = FsHands::new(
        Guard::from_env(&[desk.clone(), docs.clone()]),
        QuietShell::new(dir.join("trash")),
        IndexService::never_ready(),
        vec![
            (KnownFolder::Desktop, desk),
            (KnownFolder::Documents, docs.clone()),
        ],
    );
    hands.index_wait = TEST_UNREADY_WAIT;
    for said in [
        "Проба фото",
        "проба фото на рабочем столе",
        "папка Проба фото на рабочем столе",
        "Проба фото с рабочего стола",
        "рабочий стол/Проба фото",
        "desktop/Проба фото",
        "Desktop\\Проба фото",
    ] {
        assert_eq!(hands.which_folder(said).as_ref(), Ok(&photos), "{said}");
    }
    assert!(hands.which_folder("Проба фото в документах").is_err());
    // И файл, скачанный только что.
    std::fs::write(docs.join("смета кухня.txt"), "x").unwrap();
    assert!(hands.resolve("смета кухня", None).is_ok());
    std::fs::write(docs.join("отчёт с таблицей.txt"), "x").unwrap();
    for said in ["отчёт с таблицей", "отчёт в документах с таблицей"]
    {
        assert!(hands.resolve_exact(said, None).is_ok(), "{said}");
    }
    assert!(
        hands
            .resolve("смета кухня", Some(alfred_files::Kind::Folder))
            .is_err()
    );
    // Такая же в документах: угадывать нельзя.
    std::fs::create_dir_all(docs.join("Проба фото")).unwrap();
    assert_eq!(
        hands.which_folder("Проба фото"),
        Err(HandsError::Ambiguous(2))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_counted_list_goes_to_the_bin_once_and_only_after_yes() {
    let r = rig("each-bin", &["setup.exe", "zoom.msi", "план.txt"]);
    let go = CancelToken::new();
    let bin = |set| rule("документы", "installers", EachWork::Recycle(set));
    let told = r.hands.each(&bin(None), &go).unwrap().told;
    let set = told.waits.unwrap();
    assert_eq!((set.files, told.done), (2, 0));
    assert_eq!(told.names.expose(), "Вот они: setup.exe, zoom.msi.");
    assert_eq!(r.hands.each_missing().as_deref(), Some("2 not done"));
    assert!(r.docs.join("setup.exe").exists());
    let other = alfred_domain::BinSet { files: 3, ..set };
    assert!(r.hands.each(&bin(Some(other)), &go).is_err());
    let done = r.hands.each(&bin(Some(set)), &go).unwrap();
    assert_eq!((done.told.done, done.told.waits), (2, None));
    assert_eq!(r.hands.each_missing().as_deref(), Some(""));
    assert!(!r.docs.join("setup.exe").exists() && r.docs.join("план.txt").exists());
    assert!(
        r.hands.each(&bin(Some(set)), &go).is_err(),
        "одно «да» на раз"
    );
    done.undo.unwrap()().unwrap();
    assert!(r.docs.join("setup.exe").exists() && r.docs.join("zoom.msi").exists());
}
