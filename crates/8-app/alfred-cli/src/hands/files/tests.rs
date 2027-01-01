//! Тесты рук в файлы на временных папках.

use super::words::{full_path, refusal_text};
use super::*;
use alfred_domain::{FolderAsk, PdfOp, Period, Target};
use alfred_exec::{
    Before, CancelToken, FileHands, ForeignText, HandsError, PdfDone, PdfMade, Seen, UndoFn, Wrote,
};
use alfred_files::{BuildOptions, Refusal};
use alfred_intent::FileSaid;

mod each;

struct Rig {
    docs: PathBuf,
    downloads: PathBuf,
    hands: FsHands<QuietShell>,
    /// Последней: пока живы руки, Windows следит за папками внутри.
    dir: Swept,
}

/// Пробная папка; уходит вместе с этим значением.
struct Swept(PathBuf);

impl std::ops::Deref for Swept {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Swept {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig(tag: &str, files: &[&str]) -> Rig {
    let dir = std::env::temp_dir().join(format!("alfred-fh-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (docs, downloads) = (dir.join("Documents"), dir.join("Downloads"));
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();
    for f in files {
        std::fs::write(docs.join(f), "x").unwrap();
    }
    let hands = hands_in(&dir, &docs, &downloads);
    Rig {
        docs,
        downloads,
        hands,
        dir: Swept(dir),
    }
}

fn hands_in(dir: &Path, docs: &Path, downloads: &Path) -> FsHands<QuietShell> {
    let (docs, downloads) = (docs.to_path_buf(), downloads.to_path_buf());
    let roots = vec![docs.clone(), downloads.clone()];
    let index = IndexService::spawn(roots.clone(), None, BuildOptions::default()).unwrap();
    let hands = FsHands::new(
        Guard::from_env(&roots),
        QuietShell::new(dir.join("trash")),
        index,
        vec![
            (KnownFolder::Documents, docs),
            (KnownFolder::Downloads, downloads),
        ],
    );
    hands.settle();
    hands
}

/// Новый файл там, где мозг ничего не читал.
fn write_new(r: &Rig, name: &str, folder: &str, text: &str) -> Result<FileDone, HandsError> {
    let before = Before {
        busy: &|_| false,
        read: &|_| Seen::No,
    };
    (r.hands.write_text(name, folder, text, &before)).map(|(done, _)| done)
}

/// «Сделай то, что расписано на уход», а файл зовётся «когда ухожу» (25.12). Голое «не нашёл» мозгу
/// нечем исправить: он узнаёт, чего именно нет, файла или папки, и что есть. Имена с паролями молчат.
#[test]
fn a_miss_says_what_is_missing_and_what_is_there() {
    use alfred_domain::{ActionId, ActionKind, ActionRequest, Origin, TurnId};
    let files = ["показания.txt", "когда ухожу.txt", "пароли.txt"];
    let r = rig("near", &files);
    std::fs::create_dir(r.docs.join("Архив бумаг")).unwrap();
    let ex = alfred_exec::Executor::new(
        alfred_desktop::FakeDesktop::new(),
        alfred_exec::ManualClock::new(),
        alfred_exec::MemoryIntentLog::new(),
        alfred_exec::ExecConfig::default(),
    )
    .with_files(Arc::new(hands_in(&r.dir, &r.docs, &r.downloads)))
    .with_memory(Arc::new(alfred_exec::FakeMemory::new()));
    let told = |kind| {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::OWNER_VOICE,
        };
        let outcome = ex.execute(&req, &CancelToken::new());
        assert!(!outcome.is_success(), "{outcome:?} {:?}", ex.take_detail());
        match ex.take_detail() {
            Some(alfred_exec::Detail::Near(near)) => near,
            other => panic!("{other:?}"),
        }
    };
    let query = Target::new("на уход");
    let near = told(ActionKind::FindFile { query });
    let places: Vec<&str> = near.files.iter().map(|f| &*f.place).collect();
    assert!(places[0].ends_with("когда ухожу.txt"), "{places:?}");
    assert_eq!((near.no_folder, places.len()), (false, 1), "{places:?}");
    assert!(near.alike && !near.ask);
    // В памяти об этом пусто: в каком файле оно записано, видно тем же ответом.
    let query = Target::new("что делать на уход");
    let near = told(ActionKind::Recall { query });
    assert!(near.files[0].place.ends_with("когда ухожу.txt"), "{near:?}");
    // Похожих нет: просто свежее, и имён с паролями в нём тоже нет.
    let query = Target::new("йога");
    let near = told(ActionKind::DeleteFile { query });
    assert_eq!((near.alike, near.files.len()), (false, 2), "{near:?}");
    assert!(near.ask, "вместо названного другое не удаляют");
    let (query, dest) = (Target::new("показания"), Target::new("гарантии"));
    let near = told(ActionKind::CopyFile { query, dest });
    assert!(near.no_folder, "{near:?}");
    assert!(near.files[0].place.ends_with("Архив бумаг"), "{near:?}");
    // Мозг просил прочитать папку как файл: что в ней лежит, он узнаёт тем же ответом.
    std::fs::write(r.docs.join("Архив бумаг").join("полис.txt"), "до мая").unwrap();
    let file = Target::new("архив бумаг");
    let op = Box::new(alfred_domain::PdfOp::Read { file });
    let near = told(ActionKind::Pdf { op });
    let place = near.folder.as_deref().unwrap();
    assert!(place.ends_with("Архив бумаг"), "{near:?}");
    assert!(near.files[0].place.ends_with("полис.txt"), "{near:?}");
}

#[test]
fn find_names_the_best_files_and_empty_query_finds_nothing() {
    let r = rig("find", &["отчёт.txt", "рецепт.txt"]);
    let f = r.hands.find("найди файл отчёт").unwrap();
    assert_eq!(
        (f.total, f.names.as_slice()),
        (1, &["отчёт.txt".into()][..])
    );
    assert_eq!(r.hands.find("файл").unwrap().total, 0);
    assert_eq!(r.hands.find("файлик рецепт").unwrap().total, 1);
    assert_eq!(r.hands.find("отчёт из папочки").unwrap().total, 1);
    assert_eq!(r.hands.find("файл йога").unwrap().total, 0);
}

/// 25.12: файл «фото.txt» не находился, а «папка программа», которой нет, была первой попавшейся.
#[test]
fn a_word_for_a_kind_names_the_file_and_the_folder() {
    let r = rig("kind-word", &["фото.txt", "программа праздника.docx"]);
    std::fs::create_dir_all(r.docs.join("Архив")).unwrap();
    std::fs::create_dir_all(r.docs.join("Прочее")).unwrap();
    assert_eq!(&*r.hands.find("фото").unwrap().names, ["фото.txt".into()]);
    let paper = r.hands.open("программа праздника", false).unwrap();
    assert_eq!(&*paper.name, "программа праздника.docx");
    assert_eq!(&*r.hands.open("папку архив", true).unwrap().name, "Архив");
    let dest = |name: &str| r.hands.dest(name, false);
    assert_eq!(dest("архив").unwrap(), r.docs.join("Архив"));
    assert!(matches!(dest("программа"), Err(HandsError::NotFound)));
    // Сама известная папка только без других слов: «архив в загрузках» это не «Загрузки».
    assert_eq!(dest("в загрузки").unwrap(), r.downloads);
    assert!(matches!(
        dest("архив в загрузках"),
        Err(HandsError::NotFound)
    ));
    let opened = r.hands.open("программа", true);
    assert!(matches!(opened, Err(HandsError::NotFound)));
}

/// Открытая папка сразу говорит, что в ней: мозг ради этого смотрел на её окно (25.12).
#[test]
fn an_opened_folder_names_its_files_and_folders() {
    let r = rig("opened", &[]);
    std::fs::create_dir_all(r.docs.join("Пусто")).unwrap();
    std::fs::create_dir_all(r.docs.join("Аптека/Старое")).unwrap();
    std::fs::write(r.docs.join("Аптека/рецепт.txt"), "x").unwrap();
    // Снимок диска собран до этих папок, а полсекунды он считается свежим.
    let hands = hands_in(&r.dir, &r.docs, &r.downloads);
    let told = |name: &str| hands.open(name, true).unwrap().inside.unwrap();
    let inside = told("аптека");
    let places: Vec<_> = inside.seen.iter().map(|file| &*file.place).collect();
    assert_eq!(places, [r"Документы\Аптека\рецепт.txt"]);
    assert_eq!((inside.files, inside.folders), (1, 1));
    assert_eq!(inside.dirs[0].expose(), "Старое");
    let empty = told("пусто");
    assert_eq!((empty.files, empty.folders), (0, 0));
    assert!(hands.open("рецепт", false).unwrap().inside.is_none());
}

#[test]
fn a_full_path_is_taken_as_is_and_stays_under_guard() {
    let r = rig("full", &["план.txt"]);
    let file = r.docs.join("план.txt");
    r.hands
        .delete(&format!("«{}»", file.display()), false)
        .map(drop)
        .unwrap();
    assert!(!file.exists());
    let outside = r.dir.join("чужое.txt");
    std::fs::write(&outside, "x").unwrap();
    assert!(matches!(
        r.hands.delete(&outside.to_string_lossy(), false).map(drop),
        Err(HandsError::Refused(_))
    ));
    assert!(outside.exists());
    assert_eq!(full_path(r"\/сервер\папка\план.txt"), None);
    assert_eq!(full_path("//сервер/папка/план.txt"), None);
}

#[test]
fn find_right_after_start_waits_for_index_instead_of_failing() {
    // Индекс строится в фоне, ждать его не просим: поиск сам подождёт первый снимок.
    let dir = std::env::temp_dir().join(format!("alfred-fh-early-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let docs = dir.join("Documents");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("отчёт.txt"), "x").unwrap();
    let roots = vec![docs.clone()];
    let index = IndexService::spawn(roots.clone(), None, BuildOptions::default()).unwrap();
    let hands = FsHands::new(
        Guard::from_env(&roots),
        QuietShell::new(dir.join("trash")),
        index,
        vec![(KnownFolder::Documents, docs)],
    );
    let f = hands.find("найди файл отчёт").unwrap();
    assert_eq!((f.total, f.indexing), (1, false));
    drop(hands);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Файл хозяин сделал только что, и недавний снимок знает лишь похожий: удаляется названный.
#[test]
fn a_file_made_a_moment_ago_is_not_taken_for_a_similar_one() {
    let r = rig("similar", &["отчёт 2024.txt"]);
    // Запись в ту же миллисекунду, что и просмотр, не видна по времени папки.
    std::thread::sleep(std::time::Duration::from_millis(50));
    std::fs::write(r.docs.join("отчёт 2025.txt"), "новый").unwrap();
    // Полсекунды снимок считается сегодняшним и без этого.
    std::thread::sleep(std::time::Duration::from_millis(700));
    let done = r.hands.delete("отчёт 2025", false).unwrap();
    assert_eq!(&*done.name, "отчёт 2025.txt");
    assert!(r.docs.join("отчёт 2024.txt").exists());
}

/// 25.12: копия просила выбрать из четырёх тёзок, хотя папка с нужным стояла открытой впереди.
#[test]
fn of_namesakes_the_one_in_the_open_folder_is_meant() {
    let mut r = rig("front-twin", &[]);
    for folder in ["один", "два"] {
        std::fs::create_dir_all(r.docs.join(folder)).unwrap();
        std::fs::write(r.docs.join(folder).join("отчёт.txt"), folder).unwrap();
    }
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let copy = |r: &Rig| {
        let done = r.hands.copy("отчёт.txt", "загрузки");
        done.map(drop).map_err(|e| e.to_string())
    };
    assert!(copy(&r).is_err());
    r.hands.front_folder = || {
        let dir = format!("alfred-fh-front-twin-{}", std::process::id());
        Some(std::env::temp_dir().join(dir).join("Documents/два"))
    };
    copy(&r).unwrap();
    let copied = std::fs::read_to_string(r.downloads.join("отчёт.txt")).unwrap();
    assert_eq!(copied, "два");
    // Скопированное найдётся следующей же строкой: снимок о нём уже знает.
    assert!(
        r.hands
            .index
            .recent(&alfred_files::FileQuery::named("отчёт"))
    );
    assert_eq!(r.hands.find("отчёт.txt").unwrap().total, 3);
}

/// «Глянь в файле консультации, во сколько физика»: файл назвал сам хозяин, и искать его не мозгу.
#[test]
fn the_file_he_asks_about_is_known_from_his_words() {
    let names = [
        "консультации.txt",
        "договор.txt",
        "Договор аренды.txt",
        "договор аренды.jpg",
    ];
    let mut r = rig("meant", &names);
    let guests = r.docs.join("Гости");
    std::fs::create_dir(&guests).unwrap();
    for name in ["Список гостей.txt", "Список покупок.txt", "договор.txt"]
    {
        std::fs::write(guests.join(name), "x").unwrap();
    }
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let meant = |r: &Rig, after: &[&str], asked: &[&str]| {
        let said = FileSaid {
            after: after.to_vec(),
            asked: asked.to_vec(),
        };
        let files = r.hands.meant(&said, &[]).into_iter();
        files
            .map(|file| String::from(file.place))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let lease = ["договор аренды какая там сумма"];
    let lessons = ["консультации во сколько физика"];
    let who = ["сколько человек в списке гостей"];
    assert_eq!(meant(&r, &lessons, &[]), r"Документы\консультации.txt");
    assert_eq!(meant(&r, &lease, &[]), r"Документы\Договор аренды.txt");
    assert_eq!(meant(&r, &["договор какая там сумма"], &[]), "");
    assert_eq!(meant(&r, &[], &who), "", "папка не перед ним");
    r.hands.front_folder = || {
        let dir = format!("alfred-fh-meant-{}", std::process::id());
        Some(std::env::temp_dir().join(dir).join("Documents/Гости"))
    };
    let near = meant(&r, &["договор какая там сумма"], &[]);
    assert_eq!(near, r"Документы\Гости\договор.txt");
    assert_eq!(meant(&r, &[], &who), r"Документы\Гости\Список гостей.txt");
    assert_eq!(meant(&r, &[], &["сколько всего в списке"]), "");
    // Названного файла нет: похожий из открытой папки вместо него не берётся.
    assert_eq!(meant(&r, &["смета по списку гостей"], &who), "");
    // Имя прямо из открытой папки знает и пока диск не досмотрен.
    std::fs::write(guests.join("рассадка.txt"), "x").unwrap();
    let seats = r"Документы\Гости\рассадка.txt";
    assert_eq!(meant(&r, &["рассадка кто у окна"], &[]), seats);
    // Одно слово имени внутри вопроса это ещё не просьба о файле.
    assert_eq!(meant(&r, &[], &["какая рассадка лучше на свадьбе"]), "");
    assert_eq!(meant(&r, &[], &["прочитай рассадку"]), seats);
}

/// «Собери из записок в папке поездка», «сравни сметы»: нужны сразу несколько файлов, и все они названы.
#[test]
fn several_files_he_means_are_known_at_once() {
    let mut r = rig("meant-all", &["список дел.txt"]);
    let lay = |dir: &str, names: &[&str]| {
        let dir = r.docs.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), "x").unwrap();
        }
    };
    lay("Поездка", &["Юсуф.txt", "Мадина.docx", "мост.jpg"]);
    lay(
        "Ремонт",
        &["смета кухня.xlsx", "смета ванная.txt", "замеры.txt"],
    );
    lay("Ремонт/Отчёты", &["ноябрь.txt", "декабрь.docx"]);
    lay("Стройка", &["Записка мастера.txt", "план.txt"]);
    lay(
        "Архив",
        &[
            "1.txt", "2.txt", "3.txt", "4.txt", "5.txt", "6.txt", "7.txt",
        ],
    );
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    r.hands.front_folder = || {
        let dir = format!("alfred-fh-meant-all-{}", std::process::id());
        Some(std::env::temp_dir().join(dir).join("Documents/Ремонт"))
    };
    let notes = [r"Поездка\Мадина.docx", r"Поездка\Юсуф.txt"];
    let plans = [r"Ремонт\смета ванная.txt", r"Ремонт\смета кухня.xlsx"];
    let reports = [r"Ремонт\Отчёты\декабрь.docx", r"Ремонт\Отчёты\ноябрь.txt"];
    for (wish, files) in [
        (
            "собери из записок в папке поездка кто сколько платил",
            &notes[..],
        ),
        ("сделай таблицу по файлам из папки поездка", &notes[..]),
        ("сравни сметы где дороже", &plans[..]),
        ("какая из смет дороже", &plans[..]),
        ("посмотри в смете на кухню сколько за плитку", &plans[1..]),
        ("собери из всех отчётов что докупить", &reports[..]),
        (
            "посмотри в папке отчёты файл декабрь и скажи на сколько больше чем в ноябре",
            &reports[..],
        ),
        // Записка там одна, и целиком её имя он не говорит.
        (
            "сделай в папке стройка новый документ а что в нём должно быть написано в записке там же",
            &[r"Стройка\Записка мастера.txt"],
        ),
        // Текст не нужен, папки не видно или файлов слишком много: читать решит мозг.
        ("перенеси сметы в папку поездка", &[]),
        ("собери из записок в папке дача кто сколько платил", &[]),
        ("собери из записок в папке архив кто сколько платил", &[]),
        ("посмотри в списке покупок что купить", &[]),
        ("сколько стоит ванная", &[]),
    ] {
        let from = alfred_intent::sources(wish);
        let found = r.hands.meant(&alfred_intent::file_said(wish), &from);
        let found: Vec<&str> = found.iter().map(|file| &*file.place).collect();
        let files: Vec<String> = files.iter().map(|f| format!(r"Документы\{f}")).collect();
        assert_eq!(found, files, "{wish}");
    }
    // Названные папки видны вместе с тем, что в них лежит.
    lay("Архив/Поездка", &["старое.txt"]);
    lay("Дни в Суздале", &["билеты.txt"]);
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    for (wish, places) in [
        ("глянь в поездке кто платил", &["Поездка"][..]),
        ("возьми в отчётах декабрь", &[r"Ремонт\Отчёты"]),
        ("переложи из ремонта в папку архив", &["Ремонт", "Архив"]),
        ("посчитай билеты из папки суздаль", &["Дни в Суздале"]),
        ("когда у нас поездка", &[]),
        ("что лежит в документах", &[]),
    ] {
        let found = r.hands.named_folders(&alfred_intent::folders_said(wish));
        let found: Vec<&str> = found.iter().map(|one| &*one.folder.place).collect();
        let places: Vec<String> = places.iter().map(|p| format!(r"Документы\{p}")).collect();
        assert_eq!(found, places, "{wish}");
    }
    let said = alfred_intent::folders_said("кто платил в поездке");
    let trip = r.hands.named_folders(&said);
    let inside = trip[0].inside.as_ref().unwrap();
    assert_eq!((inside.files, inside.folders), (3, 0));
    assert!(trip[0].to_string().contains(r"Документы\Поездка\Юсуф.txt"));
    // И поиск из них не выходит, хотя слова «папка» не было.
    std::fs::write(r.docs.join("Ремонт/план.txt"), "x".repeat(3000)).unwrap();
    std::fs::write(r.docs.join("Поездка/мост.jpg"), "x".repeat(2000)).unwrap();
    std::fs::write(r.docs.join("афиша на ремонт.txt"), "x").unwrap();
    std::fs::write(r.docs.join("план на ремонт.txt"), "x").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    for (query, place) in [
        ("в поездке самый большой файл", r"Поездка\мост.jpg"),
        ("самый большой файл в папке ремонт", r"Ремонт\план.txt"),
        ("Юсуф из поездки", r"Поездка\Юсуф.txt"),
        // В самой папке такого нет или там лежит похожий: «на ремонт» было частью имени.
        ("афиша на ремонт", "афиша на ремонт.txt"),
        ("план на ремонт", "план на ремонт.txt"),
        ("план из ремонта", r"Ремонт\план.txt"),
    ] {
        let found = r.hands.find(query).unwrap();
        let first = found.files.first().map(|f| &*f.place);
        assert_eq!(first, Some(&*format!(r"Документы\{place}")), "{query}");
    }
}

#[test]
fn find_while_index_not_ready_is_not_a_failure() {
    let dir = std::env::temp_dir().join(format!("alfred-fh-unready-{}", std::process::id()));
    let docs = dir.join("Documents");
    let mut hands = FsHands::new(
        Guard::from_env(std::slice::from_ref(&docs)),
        QuietShell::new(dir.join("trash")),
        IndexService::never_ready(),
        vec![(KnownFolder::Documents, docs)],
    );
    hands.index_wait = TEST_UNREADY_WAIT;
    let f = hands.find("найди файл отчёт").unwrap();
    assert_eq!((f.total, f.indexing), (0, true));
    // Для действий над файлами «не готово» это тоже не «нет файла».
    assert_eq!(
        hands.open("отчёт", false).map(drop).unwrap_err(),
        HandsError::Failed(alfred_exec::STILL_LOOKING)
    );
}

/// Пока Альфред работал, хозяин сам скачал один файл и дописал другой.
#[test]
fn the_last_file_is_the_last_one_now() {
    let r = rig("now", &["отчёт.txt", "смета.txt"]);
    let at = |name: &str, ago: u64| {
        let f = std::fs::OpenOptions::new().write(true).open(name).unwrap();
        let ago = std::time::Duration::from_secs(ago);
        f.set_modified(std::time::SystemTime::now() - ago).unwrap();
    };
    let path = |n: &str| r.docs.join(n).to_string_lossy().into_owned();
    let last = || r.hands.open("последний документ", false).unwrap().name;
    at(&path("отчёт.txt"), 600);
    at(&path("смета.txt"), 300);
    assert_eq!(last().as_ref(), "смета.txt");
    r.hands.settle();
    std::thread::sleep(std::time::Duration::from_millis(600));
    // Правка «на месте»: время папки прежнее.
    at(&path("отчёт.txt"), 100);
    assert_eq!(last().as_ref(), "отчёт.txt");
    r.hands.settle();
    std::thread::sleep(std::time::Duration::from_millis(600));
    std::fs::write(path("договор.txt"), "x").unwrap();
    assert_eq!(last().as_ref(), "договор.txt");
    r.hands.settle();
    std::thread::sleep(std::time::Duration::from_millis(600));
    // Ещё качается: и сам кусок, и пустое место под готовый файл.
    std::fs::write(path("фильм.txt.part"), "xx").unwrap();
    std::fs::write(path("фильм.txt"), "").unwrap();
    assert_eq!(last().as_ref(), "договор.txt");
}

#[test]
fn a_time_word_in_the_name_needs_the_whole_name() {
    let r = rig(
        "exact",
        &["План на завтра.txt", "Планы завтрашние.txt", "завтрак.txt"],
    );
    let gone = |q: &str| r.hands.delete(q, true).map(|d| d.name);
    assert_eq!(gone("завтра"), Err(HandsError::NotFound));
    assert_eq!(gone("папку завтра"), Err(HandsError::NotFound));
    assert_eq!(gone("план"), Err(HandsError::NotFound));
    assert_eq!(
        gone("план на завтра").unwrap().as_ref(),
        "План на завтра.txt"
    );
    assert_eq!(
        gone("завтрак в документах").unwrap().as_ref(),
        "завтрак.txt"
    );
    assert!(r.docs.join("Планы завтрашние.txt").is_file());
}

/// «Удали фото» имени не называет: первая попавшаяся картинка в Корзину не уходит, мозг видит, между чем
/// выбирать. Единственная, последняя и названная целиком уходят как раньше.
#[test]
fn a_file_without_a_name_is_not_changed_at_random() {
    let r = rig("kind", &["кот.jpg", "море.png", "план.docx"]);
    let photo = r.downloads.join("фото на документы.jpg");
    std::fs::write(&photo, "x").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    for (gone, left) in [("фото", 3), ("фото в документах", 2)] {
        let r = r.hands.delete(gone, false).map(drop);
        assert_eq!(r, Err(HandsError::Ambiguous(left)), "{gone}");
    }
    assert!(r.hands.move_to("картинку", "downloads", false).is_err());
    assert_eq!(r.hands.several("фото в документах", false).files.len(), 2);
    let gone = |q: &str| r.hands.delete(q, false).unwrap().name;
    assert_eq!(&*gone("фото на документы"), "фото на документы.jpg");
    assert_eq!(&*gone("ворд"), "план.docx");
    assert!(r.docs.join("кот.jpg").is_file() && r.docs.join("море.png").is_file());
    gone("последнее фото");
}

/// Точка в новом имени ещё не вид файла: «Rechnung 24.12.2026» теряло «.pdf», и файл не открывался.
#[test]
fn a_renamed_file_keeps_its_kind() {
    let r = rig("kept", &["скан.pdf", "отчёт.docx", "config.ini", "a.txt"]);
    for (from, to, new) in [
        ("скан", "Rechnung 24.12.2026", "Rechnung 24.12.2026.pdf"),
        ("отчёт", "отчёт v2.1 Dr.Meyer", "отчёт v2.1 Dr.Meyer.docx"),
        ("config.ini", "config.old", "config.old"),
        ("a.txt", "a.md", "a.md"),
    ] {
        let name = r.hands.rename(from, to).unwrap().name;
        assert_eq!(&*name, new, "{from}");
        r.hands.settle();
    }
}

/// Одноимённые мозг различает по месту и этими же словами называет нужный.
#[test]
fn files_with_one_name_are_told_apart_by_their_place() {
    let r = rig("place", &["бюджет.txt"]);
    let sub = r.downloads.join("Проба");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("бюджет.txt"), "xx").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let open = r.hands.open("бюджет", false).map(drop);
    assert_eq!(open.unwrap_err(), HandsError::Ambiguous(2));
    let found = r.hands.several("бюджет", false);
    let mut places: Vec<&str> = found.files.iter().map(|f| &*f.place).collect();
    places.sort_unstable();
    let inner = r"Загрузки\Проба\бюджет.txt";
    assert_eq!(places, [r"Документы\бюджет.txt", inner]);
    let dated = |f: &alfred_exec::FileSeen| f.bytes.is_some() && f.changed.len() == 16;
    assert!(found.total == 2 && found.files.iter().all(dated));
    assert_eq!(r.hands.find(inner).unwrap().files[0].bytes, Some(2));
    assert_eq!(&*r.hands.delete(inner, true).unwrap().name, "бюджет.txt");
    assert!(!sub.join("бюджет.txt").exists() && r.docs.join("бюджет.txt").exists());
    assert_eq!(r.hands.placed(r"Загрузки\..\Documents\бюджет.txt"), None);
    // Новое ложится во вложенную папку, названную местом.
    write_new(&r, "итог", r"Загрузки\Проба", "всего 5").unwrap();
    assert!(sub.join("итог.txt").is_file());
    // Ради своего же нового файла диск заново не обходится.
    assert!(r.hands.made_now("Проба/итог.txt") && r.hands.made_now("Итог"));
    assert!(!r.hands.made_now("бюджет"));
    r.hands.settle();
}

/// Папка названа своим именем: чужой файл с похожим именем не берётся.
#[test]
fn a_folder_called_by_its_name_narrows_the_search() {
    let r = rig("within", &["ремонт.txt", "ремонт кухни.txt"]);
    let sub = r.docs.join("Моя проба");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("Ремонт.txt"), "xx").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let one = |q: &str| r.hands.find(q).unwrap().files;
    for said in [
        "ремонт в папке моя проба",
        "из папки «Моя проба» ремонт",
        "последний файл в папке моя проба",
    ] {
        let files = one(said);
        assert_eq!(files.len(), 1, "{said}");
        assert_eq!(
            &*files[0].place, r"Документы\Моя проба\Ремонт.txt",
            "{said}"
        );
    }
    assert_eq!(one("ремонт в папке документы").len(), 3);
    let gone = |q: &str| r.hands.delete(q, true).map(|d| d.name);
    assert_eq!(gone("ремонт в папке проба"), Err(HandsError::NotFound));
    assert_eq!(&*gone("ремонт в папке моя проба").unwrap(), "Ремонт.txt");
    assert!(!sub.join("Ремонт.txt").exists() && r.docs.join("ремонт.txt").exists());
}

#[test]
fn several_similar_files_are_ambiguous_and_nothing_changes() {
    let r = rig("amb", &["счёт за свет.txt", "счёт за газ.txt"]);
    assert_eq!(
        r.hands.delete("счёт", false).map(drop).unwrap_err(),
        HandsError::Ambiguous(2)
    );
    assert!(r.docs.join("счёт за свет.txt").is_file());
    assert_eq!(
        r.hands.open("йога", false).map(drop).unwrap_err(),
        HandsError::NotFound
    );
}

#[test]
fn copy_move_rename_delete_give_working_undo_closures() {
    let r = rig(
        "ops",
        &["альфа.txt", "омега.txt", "сигма.txt", "дельта.txt"],
    );
    let done = r.hands.copy("альфа", "загрузки").unwrap();
    assert_eq!(&*done.name, "альфа.txt");
    assert!(r.downloads.join("альфа.txt").is_file() && r.docs.join("альфа.txt").is_file());
    r.hands.settle();
    // Откат копии убирает копию, исходник цел.
    done.undo.unwrap()().unwrap();
    assert!(!r.downloads.join("альфа.txt").exists() && r.docs.join("альфа.txt").is_file());
    r.hands.settle();

    // Папка со ссылкой копируется не целиком: об этом сказано.
    #[cfg(unix)]
    {
        let dir = r.docs.join("Связи");
        std::fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink(r.docs.join("альфа.txt"), dir.join("ссылка")).unwrap();
        let _ = r.hands.index.rebuild();
        r.hands.settle();
        let part = r.hands.copy("Связи", "загрузки").unwrap();
        assert_eq!(&*part.name, "Связи, но без ссылок внутри: 1");
        r.hands.settle();
    }

    let done = r.hands.move_to("омега", "загрузки", false).unwrap();
    r.hands.settle();
    assert!(r.downloads.join("омега.txt").is_file() && !r.docs.join("омега.txt").exists());
    done.undo.unwrap()().unwrap();
    assert!(r.docs.join("омега.txt").is_file());
    r.hands.settle();

    // Расширение при переименовании не теряется.
    let done = r.hands.rename("сигма", "итог").unwrap();
    assert_eq!(&*done.name, "итог.txt");
    assert!(r.docs.join("итог.txt").is_file());
    r.hands.settle();
    done.undo.unwrap()().unwrap();
    assert!(r.docs.join("сигма.txt").is_file());
    r.hands.settle();

    // Явное расширение берётся как сказано.
    let done = r.hands.rename("дельта", "итог.md").unwrap();
    assert_eq!(&*done.name, "итог.md");
    r.hands.settle();

    let done = r.hands.delete("альфа", false).unwrap();
    assert!(!r.docs.join("альфа.txt").exists());
    if !cfg!(windows) {
        r.hands.settle();
        done.undo.unwrap()().unwrap();
        assert!(r.docs.join("альфа.txt").is_file());
    }
}

#[test]
fn sorting_takes_the_named_folder_or_the_open_one() {
    let sort = |r: &Rig, folder, kinds| r.hands.sort(folder, kinds, &CancelToken::new());
    let mut r = rig("sort", &["кот.png", "план.txt"]);
    std::fs::write(r.downloads.join("дом.png"), "x").unwrap();
    // Ничего не названо и не открыто: не гадаем.
    assert_eq!(sort(&r, "", "").map(drop).unwrap_err(), NO_FOLDER);
    let done = sort(&r, "загрузки", "картинки").unwrap();
    assert_eq!(&*done.folder, "Загрузки");
    assert_eq!((done.count.moved, done.count.folders), (1, 1));
    assert!(r.downloads.join("Картинки/дом.png").is_file());
    assert!(r.docs.join("кот.png").is_file());
    done.undo.unwrap()().unwrap();
    assert!(r.downloads.join("дом.png").is_file() && !r.downloads.join("Картинки").exists());
    // Открытая папка вне папок хозяина: отказ защиты.
    r.hands.open_folder = || Ok(std::env::temp_dir());
    assert!(matches!(
        sort(&r, "", "").map(drop),
        Err(HandsError::Refused(_))
    ));
    r.hands.settle();
}

/// «Документы» внутри «Загрузок» создаёт сама раскладка: открытая берётся вместо настоящих
/// «Документов», а без неё спор решает хозяин.
#[test]
fn a_folder_named_like_a_known_one_is_not_guessed() {
    let sort = |r: &Rig| {
        r.hands
            .sort("Документы", "", &CancelToken::new())
            .map(|d| d.count)
    };
    let mut r = rig("same", &["кот.png"]);
    let own = r.downloads.join("Документы");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("дом.png"), "x").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    assert_eq!(sort(&r).unwrap_err(), HandsError::Ambiguous(2));
    let moved = r.hands.move_to("кот", "Документы", false).map(drop);
    assert_eq!(moved.unwrap_err(), HandsError::Ambiguous(2));
    // Указатель на функцию не помнит путь стенда: он тот же, что строит `rig`.
    r.hands.open_folder = || {
        let dir = format!("alfred-fh-same-{}", std::process::id());
        Ok(std::env::temp_dir().join(dir).join("Downloads/Документы"))
    };
    assert_eq!(sort(&r).unwrap().moved, 1);
    assert!(own.join("Картинки/дом.png").is_file() && r.docs.join("кот.png").is_file());
    r.hands.settle();
}

#[test]
fn a_folder_is_asked_about_by_name_or_as_the_open_one() {
    let ask = |r: &Rig, folder, ask| r.hands.ask_folder(folder, ask, &CancelToken::new());
    let mut r = rig("ask", &["план.txt"]);
    for i in 0..6 {
        std::fs::write(r.downloads.join(format!("{i}.png")), "xx").unwrap();
    }
    let today = FolderAsk::Fresh(Period::LastDays(1));
    let told = ask(&r, "downloads", today).unwrap();
    assert_eq!((&*told.folder, told.files), ("Загрузки", 6));
    assert!(told.names.expose().ends_with(" и другие."));
    assert_eq!(told.names.expose().matches(".png").count(), FRESH_NAMES);
    std::fs::create_dir(r.downloads.join("Проба")).unwrap();
    let all = ask(&r, "downloads", FolderAsk::Fresh(Period::Ever)).unwrap();
    assert_eq!((all.files, all.folders), (6, 1));
    // Мозгу названы и папки: иначе ради их имён он открывал окно и смотрел на экран.
    let dirs: Vec<&str> = all.dirs.iter().map(ForeignText::expose).collect();
    assert_eq!(dirs, ["Проба"]);
    // Лежат одни папки: их имена слышит и хозяин.
    std::fs::create_dir(r.downloads.join("Проба").join("Опыты")).unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let one = ask(&r, "Проба", FolderAsk::Fresh(Period::Ever)).unwrap();
    assert_eq!(
        (one.files, one.folders, one.names.expose()),
        (0, 1, "Опыты.")
    );
    assert!(all.names.expose().starts_with("Последние: "));
    assert_eq!(ask(&r, "", FolderAsk::Size).unwrap_err(), NO_FOLDER);
    assert_eq!(ask(&r, "загрузки", FolderAsk::Size).unwrap().bytes, 12);
    let docs = ask(&r, "Документы", FolderAsk::Size).unwrap();
    assert_eq!((docs.bytes, docs.largest), (1, 1));
    assert!(!docs.names.is_empty() && !format!("{docs:?}").contains(docs.names.expose()));
    // Названный путь вне папок хозяина мозг мог выдумать: отказ. Открытую хозяин видит сам,
    // но имя её вслух не идёт.
    let outside = r.dir.to_string_lossy().into_owned();
    let named = r
        .hands
        .ask_folder(&outside, FolderAsk::Size, &CancelToken::new());
    assert!(matches!(named, Err(HandsError::Refused(_))));
    r.hands.open_folder = || Ok(std::env::temp_dir().join("alfred-fh-open"));
    std::fs::create_dir_all(std::env::temp_dir().join("alfred-fh-open")).unwrap();
    let open = ask(&r, "here", FolderAsk::Size).unwrap();
    assert_eq!((&*open.folder, open.files), ("", 0));
    let _ = std::fs::remove_dir(std::env::temp_dir().join("alfred-fh-open"));
}

/// «Сохрани в тот проект, что по химии»: ответ мозгу не длиннее двух тысяч знаков, и за файлами
/// обычных «Загрузок» имена папок в него не помещались.
#[test]
fn folders_are_named_even_among_many_files() {
    let r = rig("lies", &[]);
    for i in 0..30 {
        let name = format!("Rechnung und Lieferschein Nummer {i:03}.pdf");
        std::fs::write(r.downloads.join(name), "x").unwrap();
    }
    for i in 0..12 {
        std::fs::create_dir(r.downloads.join(format!("Проект {i}"))).unwrap();
    }
    let ever = FolderAsk::Fresh(Period::Ever);
    let told = r.hands.ask_folder("downloads", ever, &CancelToken::new());
    let alfred_exec::Answer::Local(seen) = alfred_exec::Detail::Folder(told.unwrap()).answer()
    else {
        panic!("мозгу ничего не сказано");
    };
    let seen: String = seen.chars().take(2000).collect();
    for i in 0..12 {
        assert!(seen.contains(&format!("Проект {i}")), "{i}: {seen}");
    }
    assert!(seen.contains(r"Загрузки\Rechnung"), "{seen}");
}

#[test]
fn create_folder_undoes_only_while_empty_and_restore_never_overwrites() {
    let mut r = rig("mkdir", &["отчёт.txt"]);
    // Проводник впереди: новое ложится туда, куда хозяин смотрит, и ответ это говорит.
    r.hands.front_folder = || {
        let dir = format!("alfred-fh-mkdir-{}", std::process::id());
        Some(std::env::temp_dir().join(dir).join("Downloads"))
    };
    let seen = r.hands.create_folder("фото", "").unwrap();
    assert_eq!(&*seen.name, "фото в открытой папке");
    assert!(r.downloads.join("фото").is_dir());
    seen.undo.unwrap()().unwrap();
    assert!(!r.downloads.join("фото").exists());
    r.hands.front_folder = || None;
    // Без названной папки новая папка не создаётся «куда-нибудь»: в стенде нет рабочего стола.
    assert_eq!(
        r.hands.create_folder("Проекты", "").map(drop).unwrap_err(),
        HandsError::NotFound
    );
    let done = r.hands.create_folder("Проекты", "документах").unwrap();
    assert_eq!(&*done.name, "Проекты");
    assert!(r.docs.join("Проекты").is_dir());
    r.hands.settle();
    // Такая папка уже есть: второй рядом не появляется, и отменять нечего.
    let ready = r.hands.create_folder("Проекты", "документах").unwrap();
    assert_eq!((&*ready.name, ready.undo.is_none()), ("Проекты", true));
    assert!(!r.docs.join("Проекты (2)").exists());
    // Без имени просят каждый раз новую.
    r.hands.create_folder("Новая папка", "документах").unwrap();
    let second = r.hands.create_folder("Новая папка", "документах");
    let second = second.unwrap();
    assert_eq!(&*second.name, "Новая папка (2)");
    r.hands.settle();
    // Пока пусто - откат убирает папку; с файлом внутри - отказывает и ничего не трогает.
    second.undo.unwrap()().unwrap();
    assert!(!r.docs.join("Новая папка (2)").exists());
    std::fs::write(r.docs.join("Проекты").join("мой.txt"), "x").unwrap();
    assert!(done.undo.unwrap()().is_err());
    assert!(r.docs.join("Проекты").join("мой.txt").is_file());
    r.hands.settle();

    // «Папку налоги, а в ней за этот год»: вложенная создаётся внутри, и возврат её убирает.
    let inner = r.hands.create_folder("2026", "документах/Налоги").unwrap();
    assert!(r.docs.join("Налоги").join("2026").is_dir());
    inner.undo.unwrap()().unwrap();
    assert!(!r.docs.join("Налоги").exists());
    r.hands.settle();

    // Новый текстовый файл: готовый не затирается, запускаемого так не создать.
    let list = |text| write_new(&r, "Покупки 23.12", "документах", text);
    let done = list("молоко\nхлеб").unwrap();
    // Каталог о нём ещё не знает, а доказательство «файл есть» спросят сразу.
    let fresh = r.hands.find("Покупки 23.12").unwrap();
    assert_eq!(&*fresh.names[0], "Покупки 23.12.txt");
    assert_eq!(&*done.name, "Покупки 23.12.txt");
    let written = r.docs.join("Покупки 23.12.txt");
    assert_eq!(std::fs::read_to_string(&written).unwrap(), "молоко\nхлеб\n");
    // Другая просьба: прежний файл уже не её.
    r.hands.new_request();
    assert_eq!(&*list("другое").unwrap().name, "Покупки 23.12 (2).txt");
    assert!(write_new(&r, "запуск.bat", "документах", "x").is_err());
    let inside = |to| write_new(&r, "Список", to, "паспорт");
    let trip = inside("документы/Отпуск").unwrap();
    assert!(r.docs.join("Отпуск").join("Список.txt").is_file());
    trip.undo.unwrap()().unwrap();
    assert!(!r.docs.join("Отпуск").exists());
    assert!(inside("документы/..").is_err());
    assert!(inside("документы/a/b").is_err());
    done.undo.unwrap()().unwrap();
    assert!(!written.exists());
    // Без метки Excel читает русский CSV старой кодировкой и показывает кашу.
    write_new(&r, "цены.csv", "документах", "хлеб;2").unwrap();
    let csv = std::fs::read(r.docs.join("цены.csv")).unwrap();
    assert_eq!(csv, "\u{feff}хлеб;2\n".as_bytes());
    r.hands.settle();

    // Вернуть из корзины по имени; занятое место не перезаписывается.
    r.hands.delete("отчёт", false).unwrap();
    r.hands.settle();
    std::fs::write(r.docs.join("отчёт.txt"), "новый").unwrap();
    assert!(r.hands.restore("отчёт").is_err());
    assert_eq!(
        std::fs::read_to_string(r.docs.join("отчёт.txt")).unwrap(),
        "новый"
    );
    std::fs::remove_file(r.docs.join("отчёт.txt")).unwrap();
    let back = r.hands.restore("отчёт").unwrap();
    assert_eq!(&*back.name, "отчёт.txt");
    assert_eq!(
        std::fs::read_to_string(r.docs.join("отчёт.txt")).unwrap(),
        "x"
    );
    assert_eq!(
        r.hands.restore("нет такого").map(drop).unwrap_err(),
        HandsError::NotFound
    );
}

/// Строка в готовый файл и копия под новым именем: по одному делу на просьбу.
#[test]
fn a_ready_file_takes_a_line_and_a_copy_takes_a_name() {
    let r = rig("line", &[]);
    // Строка в конец готового файла: прежнее на месте, `undo` возвращает ровно то, что было.
    let notes = r.docs.join("заметки.txt");
    std::fs::write(&notes, "молоко\r\n").unwrap();
    std::fs::write(r.docs.join("заметки.png"), "x").unwrap();
    let add = |name: &str| r.hands.append_text(name, "сыр", false, &|_| None);
    let done = add("заметки").unwrap();
    assert_eq!(&*done.name, "заметки.txt");
    assert_eq!(
        std::fs::read(&notes).unwrap(),
        "молоко\r\nсыр\r\n".as_bytes()
    );
    done.undo.unwrap()().unwrap();
    assert_eq!(std::fs::read(&notes).unwrap(), "молоко\r\n".as_bytes());
    // То же первой строкой.
    let top = r.hands.append_text("заметки", "сыр\nчай", true, &|_| None);
    let now = std::fs::read(&notes).unwrap();
    assert_eq!(now, "сыр\r\nчай\r\nмолоко\r\n".as_bytes());
    top.unwrap().undo.unwrap()().unwrap();
    assert_eq!(std::fs::read(&notes).unwrap(), "молоко\r\n".as_bytes());
    // Правку хозяина после дописывания отмена не стирает.
    let done = add("заметки.txt").unwrap();
    std::fs::write(&notes, "всё своё").unwrap();
    assert!(done.undo.unwrap()().is_err());
    assert_eq!(std::fs::read(&notes).unwrap(), "всё своё".as_bytes());
    let shut = r.hands.append_text("заметки", "x", false, &|name| {
        (name == "заметки.txt").then_some(HandsError::NotFound)
    });
    assert!(shut.is_err() && std::fs::read(&notes).unwrap() == "всё своё".as_bytes());
    assert!(matches!(add("замет"), Err(HandsError::NotFound)));
    assert!(add("заметки.png").is_err());
    r.hands.settle();

    // «Сделай копию и назови …» одним делом: рядом или в папке; вид файла остаётся его.
    let copy = |to: &str| r.hands.copy("заметки.txt", to).map(|done| done.name);
    assert_eq!(&*copy("заметки 2.txt").unwrap(), "заметки 2.txt");
    assert_eq!(&*copy("загрузки/черновик.docx").unwrap(), "черновик.txt");
    assert_eq!(&*copy("загрузки").unwrap(), "заметки.txt");
    let twin = std::fs::read(r.docs.join("заметки 2.txt")).unwrap();
    assert_eq!(twin, "всё своё".as_bytes());
    // Папки нет: молча под её именем копия не ложится.
    assert!(copy("Черновики").is_err() && copy("Нет такой/заметки.txt").is_err());
}

/// `Проба\\план.txt`: из тёзок нужен тот, что лежит прямо в названной папке.
#[test]
fn a_named_folder_settles_which_namesake_is_meant() {
    let r = rig("folder", &[]);
    for dir in ["Проба", "Проба/Старое", "Архив", "Школа/Общее", "Дом/Общее"]
    {
        std::fs::create_dir_all(r.docs.join(dir)).unwrap();
        std::fs::write(r.docs.join(dir).join("план.txt"), dir).unwrap();
    }
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let found = |query: &str| r.hands.source(query, false);
    let plan = |dir: &str| r.docs.join(dir).join("план.txt");
    assert_eq!(found(r"Проба\план.txt").unwrap(), plan("Проба"));
    assert_eq!(found("проба/план").unwrap(), plan("Проба"));
    assert_eq!(found(r"Школа\Общее\план.txt").unwrap(), plan("Школа/Общее"));
    assert!(matches!(
        found(r"Общее\план.txt"),
        Err(HandsError::Ambiguous(2))
    ));
    assert!(matches!(found("план.txt"), Err(HandsError::Ambiguous(5))));
    let moved = r
        .hands
        .move_to(r"Проба\план.txt", "загрузки", false)
        .unwrap();
    assert!(!plan("Проба").exists());
    moved.undo.unwrap()().unwrap();
}

/// Мозг ошибся в сроке и пишет файл ещё раз (25.12): в той же просьбе это тот же файл, и возврат убирает
/// его целиком. Тронутый хозяином, чужой и прошлый не переписывается.
#[test]
fn a_file_written_twice_in_one_request_is_corrected_in_place() {
    let r = rig("again", &["план.txt"]);
    let write = |name: &str, text: &str, busy: bool| {
        let before = Before {
            busy: &|_| busy,
            read: &|_| Seen::No,
        };
        let done = (r.hands).write_text(name, "документах/Дело", text, &before);
        done.unwrap().0
    };
    let at = |name: &str| r.docs.join("Дело").join(name);
    let read = |name: &str| std::fs::read_to_string(at(name)).unwrap();
    let first = write("план", "срок 5 января", false);
    let second = write("план.txt", "срок 6", false);
    assert_eq!(
        (&*second.name, &*read("план.txt")),
        ("план.txt", "срок 6\n")
    );
    assert!(!at("план (2).txt").exists());
    // Просьба возвращается с конца: файла и новой папки нет, соседний файл на месте.
    second.undo.unwrap()().unwrap();
    first.undo.unwrap()().unwrap();
    assert!(!r.docs.join("Дело").exists() && r.docs.join("план.txt").exists());

    // Чужое занятое имя: новый ложится рядом, и исправляется именно он.
    let beside = |text| write_new(&r, "план", "документах", text);
    assert_eq!(&*beside("раз").unwrap().name, "план (2).txt");
    assert_eq!(&*beside("два").unwrap().name, "план (2).txt");
    assert_eq!(std::fs::read(r.docs.join("план.txt")).unwrap(), b"x");

    let touched = write("смета", "раз", false);
    std::fs::write(at("смета.txt"), "правка хозяина").unwrap();
    assert_eq!(&*write("смета", "два", false).name, "смета (2).txt");
    assert_eq!(read("смета.txt"), "правка хозяина");
    assert!(touched.undo.unwrap()().is_err() && at("смета.txt").exists());
    // В окне несохранённая правка, просят второй такой же, началась другая просьба.
    write("счёт", "раз", false);
    assert_eq!(&*write("счёт", "два", true).name, "счёт (2).txt");
    write("копия", "раз", false);
    assert_eq!(&*write("копия", "раз", false).name, "копия (2).txt");
    r.hands.new_request();
    assert_eq!(&*write("копия", "три", false).name, "копия (3).txt");
}

/// «Убери из списка дел всё, что уже сделано» (25.12): прочитанный целиком файл исправляется на месте.
/// Прежний лежит в Корзине, «верни» кладёт прежние байты, а непрочитанный или чужой не трогается.
#[test]
fn a_file_read_in_this_request_is_fixed_in_place() {
    let r = rig("fix", &[]);
    std::fs::create_dir(r.docs.join("Полка")).unwrap();
    let list = r.docs.join("Полка").join("дела.txt");
    let old = "\u{feff}хлеб\r\nсыр\r\nчай\r\n".as_bytes();
    std::fs::write(&list, old).unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let was = Seen::Whole("хлеб\nсыр\nчай\n".to_owned());
    let write = |name: &str, folder: &str, text: &str, seen: &Seen| {
        let before = Before {
            busy: &|_| false,
            read: &|_| seen.clone(),
        };
        r.hands.write_text(name, folder, text, &before)
    };
    let beside = |seen: &Seen| {
        let (done, how) = write("дела", "Полка", "сыр", seen).unwrap();
        assert!(matches!(how, Wrote::Beside(_)) && &*done.name == "дела (2).txt");
        assert_eq!(std::fs::read(&list).unwrap(), old);
        done.undo.unwrap()().unwrap();
        r.hands.forget_request();
    };
    // Не читали.
    beside(&was);
    let read = || {
        let file = Target::new(r"Полка\дела.txt");
        let text = pdf(&r, &PdfOp::Read { file }, None);
        assert!(matches!(text, Ok(PdfDone::Text(_))));
    };
    for seen in [Seen::No, Seen::Part, Seen::Whole("другое\n".to_owned())] {
        read();
        beside(&seen);
    }

    read();
    let (first, how) = write("дела.txt", "Полка", "хлеб\nчай", &was).unwrap();
    assert_eq!(how, Wrote::Fixed { was: 3, now: 2 });
    let now = std::fs::read(&list).unwrap();
    assert_eq!(now, "\u{feff}хлеб\r\nчай\r\n".as_bytes());
    // Место прочитанного мозг может не повторять, а поправить ещё раз может и без нового чтения.
    let (second, how) = write("дела", "", "чай", &was).unwrap();
    assert_eq!(
        (&*second.name, how),
        ("дела.txt", Wrote::Fixed { was: 3, now: 1 })
    );
    let here = std::fs::read_dir(r.docs.join("Полка")).unwrap().count();
    assert_eq!(here, 1);
    assert!(write("дела", "Полка", " \n", &was).is_err());
    let kept = r.hands.restore("дела (прежний)").unwrap();
    let copy = r.docs.join("Полка").join(&*kept.name);
    assert_eq!(std::fs::read(copy).unwrap(), old);
    second.undo.unwrap()().unwrap();
    first.undo.unwrap()().unwrap();
    assert_eq!(std::fs::read(&list).unwrap(), old);

    // Из семи строк осталась одна: похоже на потерю.
    let long = "1\n2\n3\n4\n5\n6\n7\n";
    std::fs::write(&list, long).unwrap();
    r.hands.forget_request();
    read();
    let seen = Seen::Whole(long.to_owned());
    assert!(write("дела", "Полка", "1", &seen).is_err());
    assert_eq!(std::fs::read(&list).unwrap(), long.as_bytes());
}

/// Прочитать и записать одним ответом: текста мозг ещё не видел, и готовый файл остаётся как был. Увидел
/// его следующим кругом, тогда исправляет.
#[test]
fn a_file_is_not_fixed_before_the_brain_has_seen_it() {
    use alfred_domain::{ActionId, ActionKind, ActionRequest, NewFile, Origin, TurnId};
    let r = rig("unseen", &[]);
    let list = r.docs.join("дела.txt");
    std::fs::write(&list, "хлеб\nсыр\n").unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let ex = alfred_exec::Executor::new(
        alfred_desktop::FakeDesktop::new(),
        alfred_exec::ManualClock::new(),
        alfred_exec::MemoryIntentLog::new(),
        alfred_exec::ExecConfig::default(),
    )
    .with_files(std::sync::Arc::new(r.hands));
    let run = |kind| {
        let request = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        assert!(ex.execute(&request, &CancelToken::new()).is_success());
        ex.take_detail()
    };
    let write = || {
        let file = Box::new(NewFile {
            name: Target::new("дела"),
            folder: Target::new("документы"),
            text: Target::new("сыр"),
        });
        run(ActionKind::WriteFile { file })
    };
    let op = Box::new(PdfOp::Read {
        file: Target::new("дела.txt"),
    });
    let Some(alfred_exec::Detail::Pdf(paper)) = run(ActionKind::Pdf { op }) else {
        unreachable!("текст прочитан");
    };
    let told = |detail: Option<alfred_exec::Detail>| match detail {
        Some(alfred_exec::Detail::Wrote { how, .. }) => how,
        other => unreachable!("{other:?}"),
    };
    assert!(matches!(told(write()), Wrote::Beside(_)));
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "хлеб\nсыр\n");
    ex.show_papers(&[*paper], "убери хлеб", true);
    assert!(ex.saw_file("Дела") && !ex.saw_file("планы"));
    assert_eq!(told(write()), Wrote::Fixed { was: 2, now: 1 });
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "сыр\n");
}

/// «Создай папку отпуск и перенеси туда отчёт»: новая папка лежит вне известных, а в
/// «Документах» есть старая с тем же именем. Молча в старую нельзя.
#[test]
fn what_was_just_created_is_meant_and_not_an_old_namesake() {
    let mut r = rig("made", &["отчёт.txt"]);
    r.hands.front_folder = || {
        let dir = format!("alfred-fh-made-{}", std::process::id());
        Some(std::env::temp_dir().join(dir).join("Снаружи"))
    };
    let outside = r.dir.join("Снаружи");
    for dir in [&outside, &r.docs.join("Отпуск")] {
        std::fs::create_dir(dir).unwrap();
    }
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let new = r.hands.create_folder("отпуск", "").unwrap();
    r.hands.move_to("отчёт", "отпуск", true).unwrap();
    assert!(outside.join("отпуск").join("отчёт.txt").is_file());
    // Источник по-прежнему только из известных папок.
    std::fs::write(outside.join("чужое.txt"), "x").unwrap();
    let foreign = outside.join("чужое.txt").to_string_lossy().into_owned();
    assert!(r.hands.move_to(&foreign, "отпуск", true).is_err());
    // Одноимённая есть и там, и тут: удалять по догадке нельзя.
    assert_eq!(
        r.hands.delete("отпуск", true).map(drop).unwrap_err(),
        HandsError::Ambiguous(2)
    );
    // Созданной больше нет, и имя снова значит старую.
    std::fs::remove_file(outside.join("отпуск").join("отчёт.txt")).unwrap();
    new.undo.unwrap()().unwrap();
    assert_eq!(r.hands.dest("отпуск", true).unwrap(), r.docs.join("Отпуск"));
    // Вложенная: ответ тоже говорит, где она.
    let inner = r.hands.create_folder("май", "/2026").unwrap();
    assert_eq!(&*inner.name, "май в открытой папке");
    // Про внешнюю папку речь тоже может идти дальше, хотя в «Документах» есть своя.
    std::fs::create_dir(r.docs.join("2026")).unwrap();
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    assert_eq!(r.hands.dest("2026", true).unwrap(), outside.join("2026"));
}

#[test]
fn unsafe_names_unknown_folders_and_open_are_handled() {
    let r = rig("misc", &["отчёт.txt"]);
    assert_eq!(
        r.hands.rename("отчёт", "../x").map(drop).unwrap_err(),
        HandsError::Failed("такое имя недопустимо")
    );
    assert_eq!(
        r.hands.copy("отчёт", "рабочий стол").map(drop).unwrap_err(),
        HandsError::NotFound
    );
    // Открытие ничего не меняет и отката не имеет; папка открывается по названию.
    assert!(r.hands.open("отчёт", false).unwrap().undo.is_none());
    let folder = r.hands.open("загрузки", true).unwrap();
    assert_eq!(&*folder.name, "Загрузки");
    assert!(folder.undo.is_none());
    // Саму известную папку менять нельзя.
    assert_eq!(
        r.hands.delete("в загрузках", false).map(drop).unwrap_err(),
        HandsError::NotFound
    );
}

#[test]
fn refusals_have_short_russian_texts() {
    for ref_ in [
        Refusal::SystemPath,
        Refusal::DriveRoot,
        Refusal::OutsideRoots,
        Refusal::NotAbsolute,
        Refusal::RootItself,
        Refusal::Executable,
    ] {
        assert!(!refusal_text(ref_).is_empty());
    }
    assert_eq!(map_err(&FilesError::NotFound), HandsError::NotFound);
    assert_eq!(map_err(&FilesError::Unsupported), HandsError::Unavailable);
    assert_eq!(
        map_err(&FilesError::Refused(Refusal::SystemPath)),
        HandsError::Refused("это системный путь")
    );
}

fn pdf(r: &Rig, op: &PdfOp, front: Option<&str>) -> Result<PdfDone, HandsError> {
    r.hands.pdf(op, front, &CancelToken::new())
}

fn made(done: Result<PdfDone, HandsError>) -> (PdfMade, UndoFn) {
    match done.map_err(|e| e.to_string()).unwrap() {
        PdfDone::Made(made, undo) => (made, undo.unwrap()),
        _ => panic!("новый файл не собран"),
    }
}

/// Настоящий PDF на три страницы.
const THREE: &[u8] = include_bytes!("../../../../../5-hands/alfred-pdf/src/tests/three.pdf");
/// Самый маленький настоящий PNG: одна точка.
const DOT: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0,
    0, 0, 58, 126, 155, 85, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 248, 15, 0, 1, 1, 1, 0, 177,
    56, 246, 20, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[test]
fn a_new_pdf_is_made_beside_and_sources_stay() {
    let r = rig("pdf", &["договор.pdf", "договор старый.pdf", "скан 1.png"]);
    let (paper, scan) = (r.docs.join("договор.pdf"), r.docs.join("скан 1.png"));
    std::fs::write(&paper, THREE).unwrap();
    std::fs::write(&scan, DOT).unwrap();
    let pages = |file: &str, pages: &str, drop| PdfOp::Pages {
        file: Target::new(file),
        pages: Target::new(pages),
        drop,
        name: Target::new(""),
    };

    let (cut, _) = made(pdf(&r, &pages("договор.pdf", "2-3", false), None));
    assert_eq!((&*cut.name, cut.pages), ("договор (страницы 2-3).pdf", 2));
    // Показанный файл берётся по полному пути, даже если похожих несколько.
    let front = paper.to_string_lossy();
    let (left, _) = made(pdf(&r, &pages("here", "last", true), Some(&front)));
    assert_eq!(
        (&*left.name, left.pages),
        ("договор (без последней страницы).pdf", 2)
    );
    let none = pdf(&r, &pages("договор.pdf", "7", false), None);
    assert!(matches!(none, Err(HandsError::Failed(_))));

    let join = PdfOp::Join {
        files: ["скан 1.png", "договор.pdf"].map(Target::new).into(),
        name: Target::new("Договор."),
    };
    let (both, undo) = made(pdf(&r, &join, None));
    assert_eq!((both.pages, both.files), (4, 2));
    assert!(r.docs.join(&*both.name).exists());
    undo().unwrap();
    assert!(!r.docs.join(&*both.name).exists());
    assert_eq!(std::fs::read(&paper).unwrap(), THREE);
    assert_eq!(std::fs::read(&scan).unwrap(), DOT);
}

/// Документ находится по имени, хотя рядом лежит картинка с таким же, а два одноимённых документа
/// Альфред сам не выбирает.
#[test]
fn a_document_is_found_and_read_by_its_name() {
    const BOOK: &[u8] =
        include_bytes!("../../../../../5-hands/alfred-papers/src/tests/repair.xlsx");
    const LETTER: &[u8] =
        include_bytes!("../../../../../5-hands/alfred-papers/src/tests/contract.docx");
    let r = rig(
        "papers",
        &["смета.jpg", "смета.xlsx", "договор.docx", "договор.pdf"],
    );
    std::fs::write(r.docs.join("смета.xlsx"), BOOK).unwrap();
    std::fs::write(r.docs.join("договор.docx"), LETTER).unwrap();
    std::fs::write(r.docs.join("договор.pdf"), THREE).unwrap();
    let read = |file: &str| {
        let op = PdfOp::Read {
            file: Target::new(file),
        };
        pdf(&r, &op, None)
    };
    let Ok(PdfDone::Text(book)) = read("смета") else {
        panic!("таблица не прочитана");
    };
    assert_eq!(book.name.expose(), "смета.xlsx");
    assert_eq!(book.names[0].expose(), "Ремонт");
    assert!(book.parts[0].expose().contains("Краска | 77.35"));
    let Ok(PdfDone::Text(letter)) = read("договор.docx") else {
        panic!("документ не прочитан");
    };
    assert!(letter.parts[0].expose().contains("Срок оплаты: 5 января"));
    assert!(matches!(read("договор"), Err(HandsError::Ambiguous(_))));
    assert!(matches!(read("смета.jpg"), Err(HandsError::Failed(_))));
    assert!(matches!(read("here"), Err(HandsError::Failed(_))));
}

/// «Какой файл я скачал последним и о чём он»: слова, которые отдал разбор, служба понимает, а
/// найденное место сразу читается.
#[test]
fn the_last_downloaded_file_is_found_and_read() {
    let r = rig("last", &["отчёт.txt"]);
    std::fs::write(r.downloads.join("билет.txt"), "Берлин, 5 января").unwrap();
    std::fs::create_dir(r.downloads.join("Архив")).unwrap();
    let query = alfred_intent::last_file_asked("какой файл я скачал последним и о чём он");
    let last = r.hands.find(&query.unwrap()).unwrap();
    assert_eq!((last.total, &*last.names[0]), (1, "билет.txt"));
    let file = Target::new(&last.files[0].place);
    let Ok(PdfDone::Text(text)) = pdf(&r, &PdfOp::Read { file }, None) else {
        panic!("не прочитан");
    };
    assert_eq!(text.parts[0].expose(), "Берлин, 5 января");
}

#[test]
fn photos_of_a_folder_become_one_pdf_in_order() {
    let mut r = rig("photos", &[]);
    let dir = r.docs.join("Чеки");
    std::fs::create_dir(&dir).unwrap();
    for n in ["чек 10.png", "чек 2.PNG"] {
        std::fs::write(dir.join(n), DOT).unwrap();
    }
    std::fs::write(dir.join("заметки.txt"), "x").unwrap();
    assert_eq!(
        pdf::inside(&dir),
        [dir.join("чек 2.PNG"), dir.join("чек 10.png")]
    );
    let _ = r.hands.index.rebuild();
    r.hands.settle();
    let join = |file: &str| PdfOp::Join {
        files: [Target::new(file)].into(),
        name: Target::new("чеки"),
    };
    let (named, _) = made(pdf(&r, &join("Чеки"), None));
    assert_eq!((&*named.name, named.pages), ("чеки.pdf", 2));
    // Собранный лежит там же и зовётся так же, но «Чеки» всё ещё папка.
    r.hands.settle();
    let (again, _) = made(pdf(&r, &join("чеки"), None));
    assert_eq!((&*again.name, again.pages), ("чеки (2).pdf", 2));
    assert!(matches!(
        pdf(&r, &join("selected"), None),
        Err(HandsError::Failed(_))
    ));
    // Среди выделенного не фото: молча без него не собираем.
    r.hands.selected = || vec![PathBuf::from("/нет/чек.png"), PathBuf::from("/нет/x.txt")];
    assert!(matches!(
        pdf(&r, &join("selected"), None),
        Err(HandsError::Failed(_))
    ));
}

#[test]
fn a_page_cut_from_a_chat_file_still_comes_from_the_chat() {
    use super::origin::{Origin, mark_of};
    let r = rig("origin", &["акт.pdf", "договор.pdf"]);
    let sent = r.docs.join("договор.pdf");
    std::fs::write(&sent, THREE).unwrap();
    std::fs::write(r.docs.join("акт.pdf"), THREE).unwrap();
    let mark = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=blob:https://web.whatsapp.com/1\r\n";
    std::fs::write(mark_of(&sent), mark).unwrap();
    let join = PdfOp::Join {
        files: ["акт.pdf", "договор.pdf"].map(Target::new).into(),
        name: Target::new("вместе"),
    };
    let (both, undo) = made(pdf(&r, &join, None));
    let read = PdfOp::Read {
        file: Target::new("вместе.pdf"),
    };
    let Ok(PdfDone::Text(text)) = pdf(&r, &read, None) else {
        panic!("не прочитан");
    };
    assert_eq!(text.from, ["blob:https://web.whatsapp.com/1".into()]);
    // Метка не мешает вернуть как было.
    undo().unwrap();
    assert!(!r.docs.join(&*both.name).exists());
    // Телеграм адреса не пишет, но складывает в свою папку. Свой файл остаётся своим.
    let telegram = r.downloads.join("Telegram Desktop").join("скан.pdf");
    let sent = Origin::of([telegram.as_path()]);
    assert!(sent.chat && sent.mark().unwrap().contains("AlfredChat=1"));
    assert_eq!(Origin::of([r.docs.join("акт.pdf").as_path()]).mark(), None);
}

/// Открыли «таблица.csv», и о ней спросили: читается она, а не другая таблица.
#[test]
fn a_file_named_by_a_common_word_is_not_taken_for_another() {
    let names = ["документ.txt", "таблица.csv", "последний.txt"];
    let r = rig(
        "common",
        &["билет.txt", "бюджет.csv", names[0], names[1], names[2]],
    );
    for name in names {
        let file = Target::new(name);
        let Ok(PdfDone::Text(text)) = pdf(&r, &PdfOp::Read { file }, None) else {
            panic!("не прочитан: {name}");
        };
        assert_eq!(text.name.expose(), name);
    }
}

/// Перенесённый файл хранит старое время, а назван местом внутри новой папки: «сделано» это
/// доказывает, и лишний круг мозга не нужен (проба четвёртой сборки, 25.12).
#[test]
fn a_moved_file_is_found_by_its_new_folder_and_counts_as_fresh() {
    let r = rig("moved", &["реки Европы.txt"]);
    let old = std::fs::File::options()
        .write(true)
        .open(r.docs.join("реки Европы.txt"))
        .unwrap();
    let hour = std::time::Duration::from_secs(3600);
    old.set_modified(std::time::SystemTime::now() - hour)
        .unwrap();
    drop(old);
    // Открыть это ещё не записать.
    r.hands.open("реки Европы.txt", false).unwrap();
    assert!(!r.hands.just_put(&r.docs.join("реки Европы.txt")));
    r.hands.create_folder("география", "downloads").unwrap();
    r.hands
        .move_to("реки Европы.txt", "downloads/география", false)
        .unwrap();
    let found = r.hands.find("география/реки Европы.txt").unwrap().files;
    assert_eq!(&*found[0].place, r"Загрузки\география\реки Европы.txt");
    assert!(found.len() == 1 && found[0].fresh);
}

/// «Удали папку проект»: рядом «проект.docx», и слово «папку» решает, что из них уйдёт в Корзину.
#[test]
fn a_named_folder_is_never_a_file() {
    let r = rig("folder-word", &["проект.docx", "отчёт.docx"]);
    for dir in ["Проект", "Отчёт старый"] {
        std::fs::create_dir(r.docs.join(dir)).unwrap();
    }
    let hands = hands_in(&r.dir, &r.docs, &r.downloads);
    assert_eq!(
        hands.delete("проект", false).unwrap_err(),
        HandsError::Ambiguous(2)
    );
    hands.delete("папку проект", false).unwrap();
    assert!(!r.docs.join("Проект").exists() && r.docs.join("проект.docx").exists());
    // Папки с таким именем больше нет, а файл это не она.
    assert!(hands.delete("папку проект", false).is_err());
    assert!(r.docs.join("проект.docx").exists());
}

/// Снимок ещё не видел «афиша танцев.txt»: в Корзину уходит она, а не «афиша.txt» из папки «Танцы».
#[test]
fn a_new_file_by_its_own_name_wins_over_a_folder_and_a_name() {
    let r = rig("place-new", &[]);
    std::fs::create_dir_all(r.docs.join("Танцы")).unwrap();
    std::fs::write(r.docs.join("Танцы/афиша.txt"), "x").unwrap();
    let mut hands = hands_in(&r.dir, &r.docs, &r.downloads);
    let _ = hands.find("афиша");
    hands.index_wait = std::time::Duration::ZERO;
    std::fs::write(r.docs.join("афиша танцев.txt"), "x").unwrap();
    hands.delete("афиша танцев", false).unwrap();
    assert!(r.docs.join("Танцы/афиша.txt").exists());
    assert!(!r.docs.join("афиша танцев.txt").exists());
}

/// «Картинки в папку фото»: папки ещё нет, и она появляется вместе с файлом, а «верни» убирает и её.
#[test]
fn a_file_goes_into_a_folder_that_is_not_there_yet() {
    let r = rig("into-new", &["горы.png", "море.png"]);
    std::fs::create_dir(r.docs.join("Фотографии")).unwrap();
    let hands = hands_in(&r.dir, &r.docs, &r.downloads);
    let done = hands.move_to("горы.png", "Загрузки/Горы", true).unwrap();
    assert!(r.downloads.join("Горы/горы.png").is_file());
    done.undo.unwrap()().unwrap();
    assert!(r.docs.join("горы.png").is_file() && !r.downloads.join("Горы").exists());
    // Места не назвал: где заводить папку, решает не рука.
    let nowhere = hands.move_to("море.png", "Морские", false).map(drop);
    assert_eq!(nowhere.unwrap_err(), HandsError::NotFound);
    // Это имя файла: папки «горы 2.png» не будет.
    assert!(
        hands
            .move_to("горы.png", "Загрузки/горы 2.png", true)
            .is_err()
    );
    assert!(r.docs.join("горы.png").is_file() && !r.downloads.join("горы 2.png").exists());
    // Файл не нашёлся: пустая папка не остаётся.
    assert!(hands.move_to("озеро.png", "Загрузки/Озёра", false).is_err());
    assert!(!r.downloads.join("Озёра").exists());
    // Рядом лежит почти такая же: второй с опиской не будет.
    assert!(
        hands
            .move_to("море.png", "Документы/Фотографи", true)
            .is_err()
    );
    assert!(!r.docs.join("Фотографи").exists());
}

/// 25.12: «картинки в папку фото» легли в «Изображения», а сказано было только «Перенёс горы.png».
#[test]
fn he_hears_where_his_photos_really_went() {
    let r = rig("pictures", &["горы.png", "море.png"]);
    let pictures = r.dir.join("Pictures");
    std::fs::create_dir_all(&pictures).unwrap();
    let roots = vec![r.docs.clone(), pictures.clone()];
    let index = IndexService::spawn(roots.clone(), None, BuildOptions::default()).unwrap();
    let hands = FsHands::new(
        Guard::from_env(&roots),
        QuietShell::new(r.dir.join("trash")),
        index,
        vec![
            (KnownFolder::Documents, r.docs.clone()),
            (KnownFolder::Pictures, pictures.clone()),
        ],
    );
    hands.settle();
    let moved = |name: &str, to: &str| hands.move_to(name, to, true).unwrap().name;
    // Мозгу о кличке скажут до переноса, а само место он зовёт по каталогу.
    let nick = |dest: &str| hands.nicknamed(dest);
    assert_eq!(nick("фото"), Some("Изображения"));
    let named = [" pictures", "Изображения", "Загрузки/фото", "документы"];
    assert_eq!(named.map(nick), [None; 4]);
    assert_eq!(&*moved("горы.png", "фото"), "горы.png в «Изображения»");
    assert_eq!(&*moved("море.png", "Изображения"), "море.png");
    assert!(pictures.join("горы.png").is_file() && pictures.join("море.png").is_file());
}
