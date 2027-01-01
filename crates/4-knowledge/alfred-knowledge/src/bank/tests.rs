#![allow(clippy::expect_used)]

use std::fs;
use std::io::Write as _;

use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("alfred-bank-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join(FILE)
    }

    /// Второй Альфред: своя память, тот же файл.
    fn other(&self) -> Bank {
        let mut inner = Inner {
            log: Some(Log::new(self.file())),
            ..Inner::default()
        };
        inner.refresh().expect("файл банка");
        inner.tidy().expect("файл банка");
        Bank {
            path: Some(self.file()),
            inner: Mutex::new(inner),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(bank: &Bank, app: &str, key: &str, words: &str, body: u32) {
    let card = Card {
        app,
        version: "1",
        words,
    };
    bank.put(Shelf::Skills, key, card, &body).expect("запись");
}

#[test]
fn finds_by_form_typo_and_other_language_inside_one_program() {
    let bank = Bank::default();
    put(
        &bank,
        "slides",
        "slides/fill",
        "заливка цвет красный fill colour",
        1,
    );
    put(&bank, "slides", "slides/text", "текст жирн bold", 2);
    put(&bank, "sheet", "sheet/text", "текст жирн bold", 3);
    let top = |text: &str, app| {
        let found = bank.find(text, app, None, 5);
        found.first().map(|f| f.key.to_string())
    };
    assert_eq!(
        top("сделай заливку красной", None).as_deref(),
        Some("slides/fill")
    );
    assert_eq!(top("жирный", Some("sheet")).as_deref(), Some("sheet/text"));
    assert_eq!(top("зпливка", None).as_deref(), Some("slides/fill"));
    assert_eq!(top("Bold", Some("slides")).as_deref(), Some("slides/text"));
    assert_eq!(top("погода завтра", None), None);
    bank.remove(Shelf::Skills, "slides/fill").expect("запись");
    assert_eq!(top("заливка", None), None);
}

#[test]
fn two_alfreds_share_one_file_and_a_torn_line_harms_nothing() {
    let dir = Dir::new("share");
    let (a, b) = (dir.other(), dir.other());
    put(&a, "x", "x/1", "один", 1);
    put(&b, "x", "x/2", "два", 2);
    assert_eq!(a.get::<u32>(Shelf::Skills, "x/2"), Some(2));
    // Питание пропало посреди строки.
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(dir.file())
        .expect("файл");
    f.write_all(b"{\"s\":\"skills\",\"k\":\"x/3").expect("файл");
    drop(f);
    put(&b, "x", "x/4", "четыре", 4);
    for bank in [&a, &dir.other()] {
        assert_eq!(bank.all::<u32>(Shelf::Skills), [1, 2, 4]);
    }
}

#[test]
fn a_rewritten_file_is_noticed_and_keeps_shelves_of_newer_builds() {
    let dir = Dir::new("tidy");
    let a = dir.other();
    put(&a, "x", "x/old", "старое", 0);
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(dir.file())
        .expect("файл");
    f.write_all(b"{\"s\":\"future\",\"k\":\"k\",\"b\":1}\n")
        .expect("файл");
    drop(f);
    for n in 0..600 {
        put(&a, "x", "x/n", "счёт", n);
    }
    let b = dir.other();
    // Уборка идёт и по ходу работы: из шестисот перезаписей в файле остаётся меньше половины.
    let kept = fs::read_to_string(dir.file())
        .expect("файл")
        .lines()
        .count();
    assert!(kept < 300, "{kept}");
    assert_eq!(a.all::<u32>(Shelf::Skills), [599, 0]);
    put(&b, "x", "x/n", "счёт", 7);
    assert_eq!(a.get::<u32>(Shelf::Skills, "x/n"), Some(7));
    let text = fs::read_to_string(dir.file()).expect("файл");
    assert!(text.contains("future"));
}

#[test]
fn a_newer_format_is_left_alone() {
    let dir = Dir::new("newer");
    fs::create_dir_all(&dir.0).expect("папка");
    let newer = "{\"bank\":2,\"generation\":1}\n";
    fs::write(dir.file(), newer).expect("файл");
    assert!(Bank::at(&dir.0).is_err());
    assert_eq!(fs::read_to_string(dir.file()).expect("файл"), newer);
}

#[test]
fn old_files_move_in_once() {
    let dir = Dir::new("import");
    fs::create_dir_all(&dir.0).expect("папка");
    let old = dir.0.join("old.jsonl");
    // Файл оборван посреди русской буквы, а «6» банк уже знает новее.
    fs::write(&old, b"5\n6\n\xd0\n").expect("файл");
    let bank = Bank::at(&dir.0).expect("банк");
    put(&bank, "x", "x/6", "", 66);
    let bring = || {
        bank.import(Shelf::Skills, &old, |n: u32| {
            Entry::new(Shelf::Skills, &format!("x/{n}"), Card::default(), &n)
        })
        .expect("перенос");
    };
    bring();
    assert_eq!(bank.all::<u32>(Shelf::Skills), [5, 66]);
    // Забытое позже не возвращается из старого файла.
    bank.remove(Shelf::Skills, "x/5").expect("запись");
    bring();
    assert_eq!(bank.all::<u32>(Shelf::Skills), [66]);
}

#[test]
fn a_damaged_first_line_does_not_lose_the_bank() {
    let dir = Dir::new("damaged");
    let bank = Bank::at(&dir.0).expect("банк");
    put(&bank, "x", "x/1", "один", 1);
    drop(bank);
    let mut bytes = fs::read(dir.file()).expect("файл");
    bytes[2] = 0;
    fs::write(dir.file(), &bytes).expect("файл");
    let bank = Bank::at(&dir.0).expect("банк");
    assert_eq!(bank.all::<u32>(Shelf::Skills), [1]);
    assert_eq!(
        fs::read(dir.file().with_extension("bad")).expect("файл"),
        bytes
    );
}

#[test]
fn a_word_of_another_program_does_not_hide_ours() {
    let bank = Bank::default();
    put(&bank, "sheet", "sheet/text", "жирн", 1);
    put(&bank, "word", "word/text", "жирный", 2);
    assert_eq!(bank.find("жирный", Some("sheet"), None, 5).len(), 1);
}
