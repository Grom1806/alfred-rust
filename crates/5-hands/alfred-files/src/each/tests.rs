//! Большие дела на временной папке.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::plan::{Plan, Step};
use super::*;
use crate::{FileOps, FilesError, Guard, Scope, SysShell};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Lab {
    root: PathBuf,
    ops: FileOps<SysShell>,
    log: EachLog,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Lab {
    /// Папка с файлами; внутри каждого его прежнее имя.
    fn new(files: &[&str]) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("alfred-each-{}-{n}", std::process::id()));
        let dir = root.join("мои/дело");
        fs::create_dir_all(&dir).unwrap();
        for f in files {
            fs::write(dir.join(f), f).unwrap();
        }
        Self {
            ops: FileOps::new(
                Guard::new(&[root.join("мои")], &[]),
                SysShell::new(root.join("корзина")),
            ),
            log: EachLog::new(root.join("записи")),
            root,
        }
    }

    fn dir(&self) -> PathBuf {
        self.root.join("мои/дело")
    }

    fn items(&self) -> Vec<Item> {
        let which = Which::parse("").unwrap();
        self.ops
            .pick_each(&self.dir(), &which, Scope::InRoots)
            .unwrap()
            .items
    }

    fn run(&self, job: EachJob, pattern: &str) -> Result<EachDone, FilesError> {
        self.run_until(job, pattern, &|| false)
    }

    fn run_until(
        &self,
        job: EachJob,
        pattern: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<EachDone, FilesError> {
        let pattern = Pattern::parse(pattern)?;
        let place = (&*self.dir(), Scope::InRoots);
        let (done, _) =
            self.ops
                .run_each(&self.items(), (job, &pattern), place, &self.log, stop)?;
        Ok(done)
    }

    /// Что лежит в папке: «место=прежнее имя».
    fn now(&self) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
            for e in fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                let at = path.strip_prefix(base).unwrap().to_string_lossy();
                let at = at.replace('\\', "/");
                if path.is_dir() {
                    out.push(format!("{at}/"));
                    walk(&path, base, out);
                } else {
                    out.push(format!("{at}={}", fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.dir(), &self.dir(), &mut out);
        out.sort();
        out
    }
}

#[test]
fn two_hundred_files_get_numbers_in_the_order_a_person_counts() {
    let names: Vec<String> = (1..=200).map(|n| format!("скан {n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let lab = Lab::new(&names);
    let before = lab.now();
    let done = lab.run(EachJob::Rename, "Отпуск {n:3}").unwrap();
    assert_eq!((done.done, done.failed, done.places.len()), (200, 0, 200));
    let example = done.example.unwrap();
    assert_eq!(example, ("скан 1.pdf".into(), "Отпуск 001.pdf".into()));
    let now = lab.now();
    assert_eq!(now[1], "Отпуск 002.pdf=скан 2.pdf");
    assert_eq!(now[9], "Отпуск 010.pdf=скан 10.pdf");
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(lab.now(), before);
}

#[test]
fn names_may_swap_and_shift_and_all_come_back() {
    // Каждому нужно имя соседа, а «б» и «а» меняются местами.
    let lab = Lab::new(&["1.txt", "2.txt", "3.txt", "а.md", "б.md"]);
    let before = lab.now();
    let items = lab.items();
    let to = |name: &str| lab.dir().join(name);
    let moves = [
        (to("1.txt"), to("2.txt")),
        (to("2.txt"), to("3.txt")),
        (to("3.txt"), to("4.txt")),
        (to("а.md"), to("б.md")),
        (to("б.md"), to("а.md")),
    ];
    let steps = plan::ordered(&moves);
    assert_eq!(steps.iter().filter(|s| s.hop).count(), 1);
    // То же через образец: круг из замены букв.
    let pattern = Pattern::parse("{name:а>б}").unwrap();
    let plan = Plan::new(&items[3..], EachJob::Rename, &pattern, &lab.dir()).unwrap();
    assert_eq!((plan.steps.len(), plan.ready, plan.twins), (1, 1, 1));
    let done = lab.run(EachJob::Rename, "{n}").unwrap();
    assert_eq!((done.ready, done.done), (3, 2));
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(lab.now(), before);
}

#[test]
fn a_circle_of_names_is_done_whole_and_returns_after_a_restart() {
    let lab = Lab::new(&["1.txt", "2.txt", "3.txt"]);
    let before = lab.now();
    let items = lab.items();
    let circle = plan::ordered(&[
        (items[0].path.clone(), items[2].path.clone()),
        (items[1].path.clone(), items[0].path.clone()),
        (items[2].path.clone(), items[1].path.clone()),
    ]);
    assert_eq!(circle.len(), 4);
    // «Стоп» посреди круга ждёт его конца: под временным именем никто не остаётся.
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    let whole = Plan {
        steps: circle,
        ..Plan::default()
    };
    let place = (&*lab.dir(), Scope::InRoots);
    let (done, kept) = lab
        .ops
        .run_plan(&whole, EachJob::Rename, place, &lab.log, &stop)
        .unwrap();
    assert_eq!((done.done, asked.get()), (3, 1));
    assert_eq!(lab.now(), ["1.txt=2.txt", "2.txt=3.txt", "3.txt=1.txt"]);
    // Альфред перезапущен: прежние имена берутся с диска.
    let (path, undo) = lab.log.last().unwrap();
    assert_eq!(Some(&path), kept.as_ref());
    lab.ops.undo(&undo).unwrap();
    assert_eq!(lab.now(), before);
    EachLog::forget(&path);
    assert!(lab.log.last().is_none(), "второй раз не возвращается");
}

/// Файл круга держит другая программа, и место первого не освободилось. Под временным именем он не
/// остаётся: хозяин такой файл не нашёл бы, а итог звучал бы «ничего не изменил».
#[test]
fn a_broken_circle_leaves_no_file_under_a_temporary_name() {
    for (taken, want) in [(false, "1.txt=1.txt"), (true, "1 (2).txt=1.txt")] {
        let lab = Lab::new(&["1.txt"]);
        let to = |name: &str| lab.dir().join(name);
        fs::create_dir_all(to("занято")).unwrap();
        fs::write(to("занято/x.txt"), "x").unwrap();
        let step = |from: &str, end: &str, hop| Step {
            from: to(from),
            to: to(end),
            hop,
        };
        let mut steps = vec![step("1.txt", "~alfred-0.tmp", true)];
        if taken {
            fs::write(to("2.txt"), "2.txt").unwrap();
            steps.push(step("2.txt", "1.txt", false));
        }
        steps.push(step("~alfred-0.tmp", "занято", false));
        let plan = Plan {
            steps,
            ..Plan::default()
        };
        let place = (&*lab.dir(), Scope::InRoots);
        let (done, _) = lab
            .ops
            .run_plan(&plan, EachJob::Rename, place, &lab.log, &|| false)
            .unwrap();
        assert_eq!((done.done, done.failed), (usize::from(taken), 1));
        assert!(lab.now().contains(&want.to_owned()), "{:?}", lab.now());
        if taken {
            lab.ops.undo(&done.undo).unwrap();
            let now = lab.now();
            assert!(now.contains(&"1.txt=1.txt".to_owned()), "{now:?}");
            assert!(now.contains(&"2.txt=2.txt".to_owned()), "{now:?}");
        }
    }
}

#[test]
fn photos_go_by_months_and_those_without_a_date_stay() {
    let lab = Lab::new(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let before = lab.now();
    fs::create_dir_all(lab.dir().join("2026-07")).unwrap();
    fs::write(lab.dir().join("2026-07/a.jpg"), "чужой").unwrap();
    let mut items = lab.items();
    for (item, month) in items.iter_mut().zip([7, 7, 8]) {
        item.taken = Some(Moment {
            year: 2026,
            month,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        });
    }
    let pattern = Pattern::parse("{taken:YYYY-MM}").unwrap();
    let place = (&*lab.dir(), Scope::InRoots);
    let job = (EachJob::Move, &pattern);
    let (done, _) = lab
        .ops
        .run_each(&items, job, place, &lab.log, &|| false)
        .unwrap();
    assert_eq!((done.done, done.undated, done.twins), (3, 1, 1));
    let now = lab.now();
    assert!(
        now.contains(&"2026-07/a (2).jpg=a.jpg".to_owned()),
        "{now:?}"
    );
    assert!(now.contains(&"2026-07/a.jpg=чужой".to_owned()));
    assert!(now.contains(&"2026-08/c.jpg=c.jpg".to_owned()));
    assert!(now.contains(&"d.jpg=d.jpg".to_owned()));
    lab.ops.undo(&done.undo).unwrap();
    let back = lab.now();
    assert!(before.iter().all(|f| back.contains(f)));
    assert!(
        !back.contains(&"2026-08/".to_owned()),
        "пустая папка убрана"
    );
}

#[test]
fn a_bad_pattern_is_refused_before_the_first_move() {
    let lab = Lab::new(&["a.txt", "b.txt"]);
    let before = lab.now();
    for bad in [
        "одно имя",
        "{name:a>}",
        "COM1.{n}",
        "{name}/{n}",
        "{name}?",
        "{text}",
        "{name",
        "{taken:день}",
        "",
    ] {
        assert!(lab.run(EachJob::Rename, bad).is_err(), "{bad}");
    }
    let long = "ы".repeat(300);
    for bad in ["..", "a/../b", "C:\\x", "{n}", long.as_str()] {
        assert!(lab.run(EachJob::Move, bad).is_err(), "{bad}");
    }
    assert_eq!(lab.now(), before);
    assert!(lab.log.last().is_none());
}

#[test]
fn stop_and_a_changed_file_leave_an_honest_count() {
    let lab = Lab::new(&["1.txt", "2.txt", "3.txt"]);
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 2
    };
    let done = lab.run_until(EachJob::Rename, "x{n}", &stop).unwrap();
    assert_eq!((done.done, done.left), (2, 1));
    // Хозяин поправил один из них: он остаётся, второй возвращается.
    fs::write(lab.dir().join("x1.txt"), "правка хозяина").unwrap();
    assert!(lab.ops.undo(&done.undo).is_err());
    let now = lab.now();
    assert_eq!(now, ["2.txt=2.txt", "3.txt=3.txt", "x1.txt=правка хозяина"]);
}

#[test]
fn copies_leave_the_originals_and_projects_are_not_touched() {
    let lab = Lab::new(&["1.txt", "2.txt"]);
    let done = lab.run(EachJob::Copy, "копии").unwrap();
    assert_eq!(done.done, 2);
    assert_eq!(lab.now().len(), 5);
    assert!(
        lab.log.last().is_none(),
        "прежние на месте, возвращать нечего"
    );
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(lab.now(), ["1.txt=1.txt", "2.txt=2.txt"]);
    fs::write(lab.dir().join("package.json"), "{}").unwrap();
    let which = Which::parse("").unwrap();
    let picked = lab.ops.pick_each(&lab.dir(), &which, Scope::InRoots);
    assert!(matches!(picked, Err(FilesError::Project)));
}

/// «Раздвои смету, пусть будет запасная»: мозг пишет `copy {name} запасная` и имеет в виду имя копии, а
/// ложилась она в новую папку «смета запасная» под прежним именем (48 просьб живой речью, 25.12).
#[test]
fn a_name_in_the_pattern_names_the_file_and_not_a_folder_for_each() {
    let lab = Lab::new(&["смета.xlsx"]);
    let before = lab.now();
    let done = lab.run(EachJob::Copy, "{name} запасная").unwrap();
    let example = done.example.unwrap();
    assert_eq!(example, ("смета.xlsx".into(), "смета запасная.xlsx".into()));
    assert_eq!(
        lab.now(),
        ["смета запасная.xlsx=смета.xlsx", "смета.xlsx=смета.xlsx"]
    );
    lab.ops.undo(&done.undo).unwrap();
    // Имя то же самое: копия рядом, прежний файл на месте.
    let done = lab.run(EachJob::Copy, "{name}").unwrap();
    assert_eq!((done.done, done.ready), (1, 0));
    assert_eq!(
        lab.now(),
        ["смета (2).xlsx=смета.xlsx", "смета.xlsx=смета.xlsx"]
    );
    lab.ops.undo(&done.undo).unwrap();
    // Папка и имя вместе.
    let done = lab.run(EachJob::Move, "Архив/{name} старая").unwrap();
    assert_eq!(lab.now(), ["Архив/", "Архив/смета старая.xlsx=смета.xlsx"]);
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(lab.now(), before);
    // Перенос в другую папку под своим именем: «Документы/{name}» приходит сюда без первой части.
    let (items, name) = (lab.items(), Pattern::parse("{name}").unwrap());
    let place = (&*lab.root.join("мои"), Scope::InRoots);
    let go = |job| {
        lab.ops
            .run_each(&items, (job, &name), place, &lab.log, &|| false)
    };
    let (done, _) = go(EachJob::Move).unwrap();
    assert!(lab.root.join("мои/смета.xlsx").is_file());
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(lab.now(), before);
    // На месте перенос прежний: своя папка каждому, номера в ней не нужны.
    assert!(lab.run(EachJob::Move, "{n}").is_err());
    assert!(lab.run(EachJob::Copy, "{n}/{name}").is_err());
    lab.run(EachJob::Move, "{name}").unwrap();
    assert_eq!(lab.now(), ["смета/", "смета/смета.xlsx=смета.xlsx"]);
}

/// В Корзину уходит ровно посчитанное: изменившееся и появившееся после счёта остаются, отмена
/// возвращает всё.
#[test]
fn only_what_was_counted_goes_to_the_bin_and_comes_back() {
    let lab = Lab::new(&["a.exe", "b.msi", "c.exe", "план.txt"]);
    let which = || Which::parse("установщики").unwrap();
    let counted = lab.ops.count_for_bin(&lab.dir(), which()).unwrap();
    assert_eq!(counted.names(), ["a.exe", "b.msi", "c.exe"]);
    assert_eq!(counted.bytes, 15);
    assert!(lab.dir().join("a.exe").exists(), "счёт ничего не трогает");
    fs::write(lab.dir().join("b.msi"), "уже другой").unwrap();
    fs::write(lab.dir().join("новый.exe"), "x").unwrap();
    let done = lab.ops.bin_counted(&counted, &|| false);
    assert_eq!((done.gone.len(), done.changed, done.failed), (2, 1, 0));
    let left = |name: &str| lab.dir().join(name).exists();
    assert!(!left("a.exe") && !left("c.exe"));
    assert!(left("b.msi") && left("новый.exe") && left("план.txt"));
    lab.ops.undo(&done.undo).unwrap();
    assert_eq!(
        fs::read_to_string(lab.dir().join("a.exe")).unwrap(),
        "a.exe"
    );
    // «Стоп» оставляет остальное, а вне папок хозяина не берётся ничего.
    let counted = lab.ops.count_for_bin(&lab.dir(), which()).unwrap();
    let done = lab.ops.bin_counted(&counted, &|| true);
    assert_eq!((done.gone.len(), done.left), (0, 4));
    assert!(lab.ops.count_for_bin(&lab.root, which()).is_err());
    // Свежее под «старше» не подходит.
    let old = Which::parse("older 30d, установщики").unwrap();
    let fresh = lab.ops.count_for_bin(&lab.dir(), old).unwrap().names();
    assert_eq!(fresh, Vec::<String>::new());
}
