//! Сквозные тесты на временных каталогах. Настоящих пользовательских файлов не трогают.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::*;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("alfred-files-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn dir(&self, rel: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn file(&self, rel: &str, body: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const NOW_SECS: u64 = 1_750_000_000; // 2025-06-15 15:06:40 UTC

fn clock(offset: i64) -> Clock {
    Clock {
        now: UNIX_EPOCH + Duration::from_secs(NOW_SECS),
        utc_offset_secs: offset,
    }
}

fn ago(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(NOW_SECS - secs)
}

fn set_mtime(p: &Path, t: SystemTime) {
    let f = if p.is_dir() {
        open_dir_for_times(p)
    } else {
        fs::OpenOptions::new().write(true).open(p).unwrap()
    };
    f.set_modified(t).unwrap();
}

/// Папку для смены времени на Windows нельзя открыть обычным `File::open` («Отказано в доступе»):
/// нужен флаг обхода проверок каталога и право записи атрибутов.
#[cfg(windows)]
fn open_dir_for_times(p: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(p)
        .unwrap()
}

#[cfg(not(windows))]
fn open_dir_for_times(p: &Path) -> fs::File {
    fs::File::open(p).unwrap()
}

fn names(found: &Found) -> Vec<String> {
    found
        .hits
        .iter()
        .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn build(root: &Path) -> FileIndex {
    FileIndex::build(&[root.to_path_buf()], BuildOptions::default()).0
}

#[test]
fn fuzzy_name_find_and_skips() {
    let t = Tmp::new();
    t.file("Documents/Отчёт март.docx", "x");
    t.file("Documents/Договор.pdf", "x");
    t.file("Documents/Фото/кот.jpg", "x");
    t.file("Documents/node_modules/отчёт март.js", "x");
    t.file("Documents/.git/отчёт март", "x");
    t.file("Documents/.скрытый отчёт март.txt", "x");
    let idx = build(&t.0.join("Documents"));
    let mut p = QueryParser::new();
    let parsed = p.parse("отчёт за март");
    assert_eq!(parsed.query.name, "отчёт март");
    let found = idx.find(&parsed.query, clock(0));
    assert_eq!(names(&found), ["Отчёт март.docx"]);
    assert_eq!(found.ambiguity, Ambiguity::Clear);
    // Опечатка слуха («отчет мрт») тоже находит.
    let typo = idx.find(&FileQuery::named("отчот март"), clock(0));
    assert_eq!(names(&typo), ["Отчёт март.docx"]);
    // Чужое слово не находит ничего.
    assert!(
        idx.find(&FileQuery::named("бухгалтерия"), clock(0))
            .hits
            .is_empty()
    );
}

#[test]
fn depth_limit_is_eight() {
    let t = Tmp::new();
    let deep = "a/b/c/d/e/f/g/h/i";
    t.file(&format!("r/{deep}/глубокий.txt"), "x");
    t.file("r/a/b/c/d/e/f/g/h/восьмой.txt", "x");
    let idx = build(&t.0.join("r"));
    let q = |n| idx.find(&FileQuery::named(n), clock(0)).hits.len();
    assert_eq!(q("восьмой"), 1);
    assert_eq!(q("глубокий"), 0);
}

#[test]
fn latest_downloaded_pdf() {
    let t = Tmp::new();
    let dl = t.dir("Downloads");
    set_mtime(&t.file("Downloads/старый.pdf", "x"), ago(9 * 86_400));
    set_mtime(&t.file("Downloads/новый.pdf", "x"), ago(3_600));
    set_mtime(&t.file("Downloads/самый свежий.docx", "x"), ago(60));
    t.file("Other/свежее.pdf", "x");
    let idx = build(&t.0);
    let mut p = QueryParser::new();
    let parsed = p.parse("последний скачанный pdf");
    assert_eq!(parsed.folder, Some(KnownFolder::Downloads));
    assert_eq!(parsed.query.kind, Some(Kind::Pdf));
    assert_eq!(parsed.query.time, TimeFilter::Latest);
    let mut q = parsed.query;
    q.folder = Some(dl);
    let found = idx.find(&q, clock(0));
    assert_eq!(names(&found), ["новый.pdf"]);
    assert_eq!(found.ambiguity, Ambiguity::Clear);
}

/// Документом зовут и PDF, и таблицу, а папка новее своих файлов после любой правки внутри неё.
#[test]
fn the_last_file_is_no_folder_and_a_document_may_be_a_pdf() {
    let t = Tmp::new();
    let dl = t.dir("Downloads");
    set_mtime(&t.file("Downloads/письмо.docx", "x"), ago(9 * 86_400));
    set_mtime(&t.file("Downloads/билет.pdf", "x"), ago(3_600));
    set_mtime(&t.file("Downloads/фото.jpg", "x"), ago(60));
    t.dir("Downloads/Архив");
    let idx = build(&t.0);
    let mut p = QueryParser::new();
    let mut find = |text: &str| {
        let folder = Some(dl.clone());
        let q = FileQuery {
            folder,
            ..p.parse(text).query
        };
        names(&idx.find(&q, clock(0))).join(" ")
    };
    assert_eq!(find("последний скачанный файл"), "фото.jpg");
    assert_eq!(find("последнюю скачанную папку"), "Архив");
    assert_eq!(find("последний скачанный документ"), "билет.pdf");
    assert_eq!(find("последний скачанный ворд"), "письмо.docx");
    assert_eq!(find("документ билет"), "билет.pdf");
    // Указатель помнит время правки, а когда файл появился, спрашивают у диска.
    set_mtime(&dl.join("фото.jpg"), ago(9 * 86_400));
    let came = if cfg!(windows) {
        "фото.jpg"
    } else {
        "билет.pdf"
    };
    assert_eq!(find("последний скачанный файл"), came);
    assert_eq!(find("последний файл"), "фото.jpg");
}

#[test]
fn parser_phrases() {
    let mut p = QueryParser::new();
    let w = p.parse("вчерашний документ");
    assert_eq!(w.query.time, TimeFilter::Yesterday);
    assert_eq!(w.query.kind, Some(Kind::Doc));
    let w = p.parse("таблица за неделю");
    assert_eq!(w.query.time, TimeFilter::LastDays(7));
    assert_eq!(w.query.kind, Some(Kind::Sheet));
    let w = p.parse("самый большой видео в загрузках");
    assert_eq!(w.query.sort, Sort::Largest);
    assert_eq!(w.query.kind, Some(Kind::Video));
    assert_eq!(w.folder, Some(KnownFolder::Downloads));
    let w = p.parse("договор из документов");
    assert_eq!(w.folder, Some(KnownFolder::Documents));
    assert_eq!(w.query.name, "договор");
    assert_eq!(w.query.kind, None);
}

#[test]
fn time_filters_with_set_mtimes() {
    let t = Tmp::new();
    // Сейчас 15:06 UTC 15 июня; начало дня по UTC - 00:00.
    let today_start = NOW_SECS - NOW_SECS % 86_400;
    let since_midnight = NOW_SECS - today_start;
    set_mtime(&t.file("r/сегодня.txt", "x"), ago(60));
    set_mtime(&t.file("r/вчера.txt", "x"), ago(since_midnight + 3_600));
    set_mtime(&t.file("r/пять дней.txt", "x"), ago(5 * 86_400));
    set_mtime(&t.file("r/сорок дней.txt", "x"), ago(40 * 86_400));
    let idx = build(&t.0.join("r"));
    let find = |time, off| {
        let q = FileQuery {
            time,
            ..FileQuery::default()
        };
        let mut n = names(&idx.find(&q, clock(off)));
        n.sort();
        n
    };
    assert_eq!(find(TimeFilter::Today, 0), ["сегодня.txt"]);
    assert_eq!(find(TimeFilter::Yesterday, 0), ["вчера.txt"]);
    assert_eq!(
        find(TimeFilter::LastDays(7), 0),
        ["вчера.txt", "пять дней.txt", "сегодня.txt"]
    );
    assert_eq!(find(TimeFilter::Any, 0).len(), 4);
    // Пояс UTC+10: местная полночь на 10 часов раньше, «вчера.txt» (за 15:06+1ч до полуночи UTC)
    // всё ещё вчера, а сегодняшним становится то, что после 14:00 UTC предыдущих суток.
    let local_start = (NOW_SECS + 36_000) - (NOW_SECS + 36_000) % 86_400 - 36_000;
    set_mtime(
        &t.0.join("r/вчера.txt"),
        UNIX_EPOCH + Duration::from_secs(local_start + 60),
    );
    let idx2 = build(&t.0.join("r"));
    let q = FileQuery {
        time: TimeFilter::Today,
        ..FileQuery::default()
    };
    let mut n = names(&idx2.find(&q, clock(36_000)));
    n.sort();
    assert_eq!(n, ["вчера.txt", "сегодня.txt"]);
}

#[test]
fn size_sort_and_kind_filter() {
    let t = Tmp::new();
    t.file("r/малый.mp4", "1");
    t.file("r/большой.mp4", &"x".repeat(5000));
    t.file("r/средний.mp4", &"x".repeat(500));
    t.file("r/текст.txt", &"x".repeat(9000));
    let idx = build(&t.0.join("r"));
    let q = FileQuery {
        kind: Some(Kind::Video),
        sort: Sort::Largest,
        ..FileQuery::default()
    };
    assert_eq!(
        names(&idx.find(&q, clock(0))),
        ["большой.mp4", "средний.mp4", "малый.mp4"]
    );
    let q = FileQuery {
        kind: Some(Kind::Video),
        sort: Sort::Smallest,
        limit: 1,
        ..FileQuery::default()
    };
    assert_eq!(names(&idx.find(&q, clock(0))), ["малый.mp4"]);
}

#[test]
fn ambiguity_is_reported() {
    let t = Tmp::new();
    t.file("r/Отчёт март 2024.docx", "x");
    t.file("r/Отчёт март 2025.docx", "x");
    t.file("r/Отчёт апрель.docx", "x");
    let idx = build(&t.0.join("r"));
    let found = idx.find(&FileQuery::named("отчёт март"), clock(0));
    assert_eq!(found.ambiguity, Ambiguity::Several(2));
    assert_eq!(found.hits.len(), 2);
    let found = idx.find(&FileQuery::named("отчёт апрель"), clock(0));
    assert_eq!(found.ambiguity, Ambiguity::Clear);
    // Названное целиком не спорит с тем, в чьём имени есть и другие слова; тёзки спорят.
    t.file("r/Викторина/тур 1.txt", "x");
    t.file("r/Викторина для родителей/тур 5.txt", "x");
    t.file("r/смета.docx", "x");
    t.file("r/смета.pdf", "x");
    t.file("r/смета на ремонт.docx", "x");
    let idx = build(&t.0.join("r"));
    let found = idx.find(&FileQuery::named("викторина"), clock(0));
    assert_eq!(found.ambiguity, Ambiguity::Clear);
    assert!(found.hits[0].path.ends_with("Викторина"));
    let found = idx.find(&FileQuery::named("смета"), clock(0));
    assert_eq!(found.ambiguity, Ambiguity::Several(2));
    // Так зовут и файл, и папку: угадывать, что из них уйдёт в Корзину, нельзя.
    t.file("r/викторина.txt", "x");
    let idx = build(&t.0.join("r"));
    let found = idx.find(&FileQuery::named("викторина"), clock(0));
    assert_eq!(found.ambiguity, Ambiguity::Several(2));
    // «План на месяц»: такого файла нет, а «план» это не всё, что он сказал.
    let found = idx.find(
        &FileQuery {
            time: TimeFilter::LastDays(30),
            ..FileQuery::named("смета")
        },
        clock(0),
    );
    assert_eq!(found.ambiguity, Ambiguity::Several(3));
}

/// 25.12, проба на ПК: «афиша танцев» лежала как «Танцы/афиша.txt» и не нашлась. Слова, которых нет ни в
/// имени, ни в папке, и папка без имени файла находкой не считаются, а найденное по имени важнее.
#[test]
fn a_file_is_called_by_its_folder_too() {
    let t = Tmp::new();
    for path in [
        "r/Танцы/афиша.txt",
        "r/Танцы/зал.txt",
        "r/Кино/афиша.txt",
        "r/Кино/2025/билет.pdf",
        "r/Школа/2025/отчёт.docx",
        "r/Школа/2024/отчёт.docx",
        "r/План дачи.txt",
        "r/Дача/план.txt",
    ] {
        t.file(path, "x");
    }
    let idx = build(&t.0.join("r"));
    let find = |ask: &str| {
        let found = idx.find(&FileQuery::named(ask), clock(0));
        let root = t.0.join("r");
        let mut hits: Vec<String> = (found.hits.iter())
            .map(|h| {
                h.path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        hits.sort();
        (hits, found.ambiguity)
    };
    for (ask, hits) in [
        ("афиша танцев", vec!["Танцы/афиша.txt"]),
        ("афиша танцев.txt", vec!["Танцы/афиша.txt"]),
        ("билет кино", vec!["Кино/2025/билет.pdf"]),
        ("отчёт школа 2025", vec!["Школа/2025/отчёт.docx"]),
        ("школа 2025", vec!["Школа/2025"]),
        ("план дачи", vec!["План дачи.txt"]),
        ("танцы кино", vec![]),
        ("афиша театра", vec![]),
        ("афиша танцев воскресенье", vec![]),
    ] {
        assert_eq!(find(ask).0, hits, "{ask}");
    }
    // Документ из этой папки он не назвал ничем: какой, неизвестно.
    let nameless = FileQuery {
        kind: Some(Kind::Doc),
        only_kind: true,
        ..FileQuery::named("школа 2025")
    };
    assert!(idx.find(&nameless, clock(0)).hits.is_empty());
    let (both, unsure) = find("отчёт школа");
    assert_eq!((both.len(), unsure), (2, Ambiguity::Several(2)));
}

#[test]
fn hit_debug_hides_the_name() {
    let t = Tmp::new();
    t.file("r/секретный план.docx", "x");
    let idx = build(&t.0.join("r"));
    let found = idx.find(&FileQuery::named("секретный план"), clock(0));
    let shown = format!("{:?} {idx:?}", found.hits[0]);
    assert!(!shown.contains("секрет"), "{shown}");
    assert!(shown.contains("Doc"));
    assert!(shown.contains("len"));
}

/// 23.12, живой стенд: `rename_file заметка.txt` не находил только что записанный файл. Расширение
/// из просьбы искали среди слов имени, а там его нет.
#[test]
fn a_name_with_its_extension_finds_the_file() {
    let t = Tmp::new();
    for name in ["заметка.txt", "заметка.docx", "план v2.0.pdf"] {
        t.file(&format!("р/{name}"), "x");
    }
    let idx = build(&t.0.join("р"));
    let find = |ask: &str| names(&idx.find(&FileQuery::named(ask), clock(0)));
    assert_eq!(find("заметка.txt"), ["заметка.txt"]);
    assert_eq!(find("Заметка.DOCX"), ["заметка.docx"]);
    assert_eq!(find("план v2.0.pdf"), ["план v2.0.pdf"]);
    assert_eq!(find("заметка").len(), 2);
    // Точка внутри имени расширением не считается.
    assert_eq!(find("план v2.0"), ["план v2.0.pdf"]);
    // И та же просьба фразой: имя с расширением, рядом папка.
    let mut words = QueryParser::new();
    for wish in ["Заметка.txt в загрузках", "В загрузках «заметка.txt»."]
    {
        let asked = words.parse(wish);
        assert_eq!(asked.query.name, "заметка.txt");
        assert_eq!(asked.folder, Some(KnownFolder::Downloads));
    }
    assert_eq!(words.parse("план v2.0").query.name, "план v2 0");
}

/// 25.12, проба на ПК: «допиши мне в файлик фото» не находило «фото.txt». «Фото» разбор понимал только
/// как картинки, «программу» как установщик, «на неделю» как срок, и такие имена не находились вовсе.
#[test]
fn a_word_for_a_kind_or_a_term_may_be_the_name() {
    let t = Tmp::new();
    for name in [
        "фото.txt",
        "море.jpg",
        "программа праздника.docx",
        "архив 2025.txt",
        "план на неделю.docx",
        "презентация.pptx",
        "доклад.pptx",
    ] {
        t.file(&format!("р/{name}"), "x");
    }
    set_mtime(&t.0.join("р/план на неделю.docx"), ago(40 * 86_400));
    set_mtime(&t.0.join("р/презентация.pptx"), ago(7_200));
    set_mtime(&t.0.join("р/доклад.pptx"), ago(3_600));
    let idx = build(&t.0.join("р"));
    let mut words = QueryParser::new();
    let mut find = |ask: &str| names(&idx.find(&words.parse(ask).query, clock(0)));
    assert_eq!(find("файл фото"), ["фото.txt"]);
    assert_eq!(find("фото.txt"), ["фото.txt"]);
    assert_eq!(find("программа праздника"), ["программа праздника.docx"]);
    assert_eq!(find("архив 2025"), ["архив 2025.txt"]);
    assert_eq!(find("план на неделю"), ["план на неделю.docx"]);
    // Слово о виде остаётся словом о виде: файл с таким именем и того же вида ничем не лучше свежего.
    assert_eq!(find("картинка"), ["море.jpg"]);
    assert_eq!(find("презентация"), ["доклад.pptx", "презентация.pptx"]);
    assert!(find("видео").is_empty());
}

/// 25.12: «удали фото на документы» брало новейшую картинку из «Документов», «Маленький принц» самый
/// маленький файл с «принцем», «план на неделю» свежий «план», а «бюджет 2024» и «Бюджет 2025». Файл,
/// который зовут сказанными словами, важнее их смысла, а другое число это другой файл.
#[test]
fn a_file_called_by_the_said_words_beats_their_sense() {
    let t = Tmp::new();
    for name in [
        "Скачанное/Фото на документы.jpg",
        "Документы/кот.jpg",
        "Экзюпери, Маленький принц.pdf",
        "принц и нищий.txt",
        "план.docx",
        "План на неделю с 5 января.docx",
        "Отчёт за последний квартал.docx",
        "отчёт декабрь.docx",
        "Бюджет 2025.xlsx",
        "счёт 1000.pdf",
        "дела июля.txt",
    ] {
        t.file(&format!("р/{name}"), "x");
    }
    t.file("р/Экзюпери, Маленький принц.pdf", "длинная книга");
    let old = ago(40 * 86_400);
    for name in [
        "Скачанное/Фото на документы.jpg",
        "План на неделю с 5 января.docx",
        "Отчёт за последний квартал.docx",
    ] {
        set_mtime(&t.0.join("р").join(name), old);
    }
    let idx = build(&t.0.join("р"));
    let mut words = QueryParser::new();
    let mut find = |ask: &str| {
        let parsed = words.parse(ask);
        let place = parsed.folder.map(|_| t.0.join("р/Документы"));
        let q = FileQuery {
            folder: place,
            ..parsed.query
        };
        names(&idx.find(&q, clock(0)))
    };
    assert_eq!(find("фото на документы"), ["Фото на документы.jpg"]);
    assert_eq!(find("файл фото на документы"), ["Фото на документы.jpg"]);
    assert_eq!(find("фото в документах"), ["кот.jpg"]);
    let prince = "Экзюпери, Маленький принц.pdf";
    assert_eq!(find("маленький принц"), [prince]);
    assert_eq!(find("план на неделю"), ["План на неделю с 5 января.docx"]);
    // Слова врозь и в другом порядке именем не считаются: «последний отчёт» это самый свежий.
    assert_eq!(find("последний отчёт"), ["отчёт декабрь.docx"]);
    for (other, near) in [
        ("бюджет 2024", "бюджет 2025"),
        ("счёт 100", "счёт 1000"),
        ("дела июня", "дела июля"),
    ] {
        assert!(find(other).is_empty(), "{other}");
        assert_eq!(find(near).len(), 1, "{near}");
    }
}

/// Папке слово о виде это имя, а без имени никакая папка не подходит: «папка программа», которой нет,
/// раньше оказывалась первой попавшейся.
#[test]
fn a_folder_is_never_taken_without_its_name() {
    let t = Tmp::new();
    for name in ["архив/a.txt", "видео с моря/b.txt", "прочее/c.txt"] {
        t.file(&format!("р/{name}"), "x");
    }
    let idx = build(&t.0.join("р"));
    let mut words = QueryParser::new();
    let mut find = |ask: &str| {
        let q = FileQuery {
            kind: Some(Kind::Folder),
            only_kind: true,
            ..words.parse(ask).query
        };
        names(&idx.find(&q, clock(0)))
    };
    assert_eq!(find("папка архив"), ["архив"]);
    assert_eq!(find("видео с моря"), ["видео с моря"]);
    assert_eq!(find("прочее"), ["прочее"]);
    for no_such in ["программа", "папка фильмы", "папку"] {
        assert!(find(no_such).is_empty(), "{no_such}");
    }
    assert_eq!(find("последняя папка").len(), 1);
}

#[test]
fn cache_invalidation_by_dir_mtime() {
    let t = Tmp::new();
    let root = t.dir("r");
    t.file("r/sub/a.txt", "x");
    set_mtime(&root, ago(7_200));
    set_mtime(&t.0.join("r/sub"), ago(7_200));
    let (idx, s1) = FileIndex::build(&[root.clone()], BuildOptions::default());
    assert_eq!((s1.dirs_read, s1.dirs_reused), (2, 0));

    // Ничего не менялось: диск не читается.
    let (idx, s2) = idx.refreshed(&[root.clone()], BuildOptions::default());
    assert_eq!((s2.dirs_read, s2.dirs_reused), (0, 2));

    // Появился файл, mtime папки изменился: перечитана только она.
    t.file("r/sub/новый.txt", "x");
    set_mtime(&t.0.join("r/sub"), ago(60));
    let (idx, s3) = idx.refreshed(&[root.clone()], BuildOptions::default());
    assert_eq!((s3.dirs_read, s3.dirs_reused), (1, 1));
    assert_eq!(
        names(&idx.find(&FileQuery::named("новый"), clock(0))),
        ["новый.txt"]
    );

    // Файл исчез и папка тоже: из индекса уходят.
    fs::remove_dir_all(t.0.join("r/sub")).unwrap();
    set_mtime(&root, ago(30));
    let (idx, _) = idx.refreshed(&[root], BuildOptions::default());
    assert!(
        idx.find(&FileQuery::named("новый"), clock(0))
            .hits
            .is_empty()
    );
}

#[test]
fn cache_roundtrip_and_bad_cache() {
    let t = Tmp::new();
    t.file("r/Отчёт март.docx", "x");
    let idx = build(&t.0.join("r"));
    let cache = t.0.join("cache/alfred/files.json");
    idx.save(&cache).unwrap();
    let loaded = FileIndex::load(&cache).unwrap();
    assert_eq!(loaded.len(), idx.len());
    let found = loaded.find(&FileQuery::named("отчёт март"), clock(0));
    assert_eq!(names(&found), ["Отчёт март.docx"]);
    fs::write(&cache, "{\"version\":99,\"dirs\":[]}").unwrap();
    assert!(FileIndex::load(&cache).is_err());
    fs::write(&cache, "мусор").unwrap();
    assert!(FileIndex::load(&cache).is_err());
    assert!(FileIndex::load(&t.0.join("нет.json")).is_err());
}

#[test]
fn background_service_uses_cache_then_refreshes() {
    let t = Tmp::new();
    t.file("r/первый.txt", "x");
    let cache = t.0.join("c/files.json");
    let svc = IndexService::spawn(
        vec![t.0.join("r")],
        Some(cache.clone()),
        BuildOptions::default(),
    )
    .unwrap();
    svc.wait();
    assert!(svc.is_ready());
    assert_eq!(
        names(&svc.find(&FileQuery::named("первый"), clock(0))),
        ["первый.txt"]
    );
    assert!(cache.exists());
    assert_eq!(svc.stats().unwrap().entries, 1);
    // Второй запуск стартует с кэша.
    let again =
        IndexService::spawn(vec![t.0.join("r")], Some(cache), BuildOptions::default()).unwrap();
    again.wait();
    assert_eq!(again.stats().unwrap().dirs_reused, 1);
}

/// 23.12: на рабочем столе лежали десятки копий одного проекта, индекс дошёл до предела и дальше не
/// пошёл: «Загрузки», «Изображения», «Музыка» и «Видео» в нём были пусты.
#[test]
fn a_huge_folder_does_not_push_out_the_other_roots() {
    let t = Tmp::new();
    for n in 0..40 {
        t.file(&format!("стол/куча/глубже/файл{n}.txt"), "x");
    }
    t.file("стол/заметка.txt", "x");
    // В маленьком корне файл лежит глубже кучи: его всё равно видно.
    t.file("загрузки/работа/год/месяц/договор.pdf", "x");
    let roots = [t.0.join("стол"), t.0.join("загрузки")];
    let opts = BuildOptions {
        max_entries: 10,
        ..BuildOptions::default()
    };
    let (idx, stats) = FileIndex::build(&roots, opts);
    assert!(stats.truncated);
    for (ask, file) in [
        ("договор", "договор.pdf"),
        ("с договором", "договор.pdf"),
        ("заметка", "заметка.txt"),
    ] {
        assert_eq!(names(&idx.find(&FileQuery::named(ask), clock(0))), [file]);
    }
}

/// Исходники программы хозяин голосом не ищет: сам проект и его папки в индексе есть, глубже нет.
#[test]
fn sources_of_a_program_are_indexed_only_at_the_top() {
    let t = Tmp::new();
    t.file("р/проект/.git", "gitdir: где-то");
    t.file("р/проект/описание.md", "x");
    t.file("р/проект/отчёты/март.docx", "x");
    t.file("р/проект/отчёты/внутри/модуль.rs", "x");
    t.file("р/обычная/раз/два/три/письмо.docx", "x");
    let idx = build(&t.0.join("р"));
    let found = |ask: &str| idx.find(&FileQuery::named(ask), clock(0)).hits.len();
    assert_eq!(
        (found("описание"), found("март"), found("письмо")),
        (1, 1, 1)
    );
    assert_eq!(found("модуль"), 0);
    // `.git` в самих «Документах» не делает их исходниками.
    let idx = build(&t.0.join("р/проект"));
    let deep = idx.find(&FileQuery::named("модуль"), clock(0));
    assert_eq!(deep.hits.len(), 1);
}

/// Индекс полон, в «Загрузки» скачан файл: поиск в них не должен потерять всю папку.
#[test]
fn a_full_index_still_shows_the_folder_being_searched() {
    let t = Tmp::new();
    for n in 0..20 {
        t.file(&format!("стол/п{}/ф{n}.txt", n / 4), "x");
    }
    t.file("загрузки/старый.txt", "x");
    let roots = [t.0.join("стол"), t.0.join("загрузки")];
    let opts = BuildOptions {
        max_entries: 14,
        ..BuildOptions::default()
    };
    let (idx, stats) = FileIndex::build(&roots, opts);
    assert!(stats.truncated && idx.len() == opts.max_entries);
    t.file("загрузки/новый.pdf", "x");
    let all = crate::index::Reread::All;
    let (idx, _) = idx.walked(&roots, opts, Some(&roots[1]), all);
    for ask in ["старый", "новый"] {
        assert_eq!(idx.find(&FileQuery::named(ask), clock(0)).hits.len(), 1);
    }
}

/// Просмотр одной папки исходников не тащит в индекс то, что обход всего диска пропустил, и
/// соседей не теряет.
#[test]
fn a_walk_of_one_folder_keeps_the_same_depth() {
    let t = Tmp::new();
    t.file("р/проект/.git", "gitdir: где-то");
    t.file("р/проект/отчёты/март.docx", "x");
    t.file("р/проект/отчёты/внутри/модуль.rs", "x");
    t.file("р/письмо.docx", "x");
    let root = t.0.join("р");
    let idx = build(&root);
    let opts = BuildOptions::default();
    let all = crate::index::Reread::All;
    for within in ["р/проект/отчёты", "р/проект", "р"] {
        let folder = t.0.join(within);
        let (again, _) = idx.walked(std::slice::from_ref(&root), opts, Some(&folder), all);
        assert_eq!(again.len(), idx.len(), "{within}");
    }
}

/// Полторы тысячи кадров не вытесняют договор, а из самих кадров остаются новые.
#[test]
fn thousands_of_frames_do_not_hide_a_document() {
    let t = Tmp::new();
    for n in 0..1_500 {
        t.file(&format!("р/кадр{n}.png"), "x");
    }
    for old in ["р/договор.docx", "р/нашид.mp3", "р/старый кадр.png"] {
        set_mtime(&t.file(old, "x"), ago(900_000));
    }
    let idx = build(&t.0.join("р"));
    assert_eq!(idx.len(), 1_000);
    let found = |ask: &str| idx.find(&FileQuery::named(ask), clock(0)).hits.len();
    assert_eq!((found("договор"), found("старый кадр")), (1, 0));
    assert_eq!(found("нашид"), 1);
}

/// После своей правки Альфред читает только свежие папки, а не весь диск, и нетронутый кэш не
/// переписывает: на ПК хозяина это было 110 МБ на каждый перенесённый файл.
#[test]
fn an_edit_costs_only_the_folders_it_touched() {
    let t = Tmp::new();
    t.file("р/старая/раз.txt", "x");
    t.file("р/новая/два.txt", "x");
    for dir in ["р", "р/старая"] {
        set_mtime(&t.0.join(dir), ago(7_200));
    }
    let cache = t.0.join("кэш/files.json");
    let svc = IndexService::spawn(
        vec![t.0.join("р")],
        Some(cache.clone()),
        BuildOptions::default(),
    )
    .unwrap();
    svc.wait();
    svc.rebuild().unwrap();
    svc.wait();
    let stats = svc.stats().unwrap();
    assert_eq!((stats.dirs_read, stats.dirs_reused), (1, 2));

    set_mtime(&t.0.join("р/новая"), ago(7_200));
    svc.rebuild().unwrap();
    svc.wait();
    fs::remove_file(&cache).unwrap();
    svc.rebuild().unwrap();
    svc.wait();
    assert!(cache.is_file(), "пропавший кэш пишется снова");
    set_mtime(&cache, ago(500));
    let was = fs::metadata(&cache).unwrap().modified().unwrap();
    svc.rebuild().unwrap();
    svc.wait();
    assert_eq!(fs::metadata(&cache).unwrap().modified().unwrap(), was);
}

#[test]
fn rebuild_picks_up_renames_even_when_dir_mtime_is_unchanged() {
    let t = Tmp::new();
    t.file("r/старое.txt", "x");
    let svc = IndexService::spawn(vec![t.0.join("r")], None, BuildOptions::default()).unwrap();
    svc.wait();
    std::fs::rename(t.0.join("r/старое.txt"), t.0.join("r/новое.txt")).unwrap();
    svc.rebuild().unwrap();
    svc.rebuild().unwrap();
    svc.wait();
    assert_eq!(
        names(&svc.find(&FileQuery::named("новое"), clock(0))),
        ["новое.txt"]
    );
    assert!(
        svc.find(&FileQuery::named("старое"), clock(0))
            .hits
            .is_empty()
    );
}

// ---------- операции ----------

#[derive(Debug)]
struct TestShell {
    trash: PathBuf,
    calls: Mutex<Vec<String>>,
    items: Mutex<Vec<Recycled>>,
}

impl TestShell {
    fn new(trash: PathBuf) -> Self {
        Self {
            trash,
            calls: Mutex::new(Vec::new()),
            items: Mutex::new(Vec::new()),
        }
    }
}

impl Shell for TestShell {
    fn open(&self, p: &Path) -> Result<(), FilesError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open {}", p.display()));
        Ok(())
    }
    fn reveal(&self, p: &Path) -> Result<(), FilesError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("reveal {}", p.display()));
        Ok(())
    }
    /// Своя «корзина» в каталоге теста на всех системах: настоящую Корзину Windows тесты не
    /// засоряют, а проверка отката одинакова везде.
    fn recycle(&self, p: &Path) -> Result<Recycled, FilesError> {
        let meta = fs::symlink_metadata(p).map_err(|_| FilesError::NotFound)?;
        fs::create_dir_all(&self.trash).unwrap();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap();
        let slot = crate::pathutil::unique_in(&self.trash, name, meta.is_dir())?;
        crate::shell::move_path(p, &slot)?;
        let rec = Recycled {
            original: p.to_path_buf(),
            stored: Some(slot),
            deleted_at: Some(1_000),
        };
        self.items.lock().unwrap().push(rec.clone());
        Ok(rec)
    }
    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        Ok(self.items.lock().unwrap().clone())
    }
    fn restore(&self, r: &Recycled) -> Result<PathBuf, FilesError> {
        let stored = r.stored.as_deref().unwrap();
        let meta = fs::symlink_metadata(stored).unwrap();
        let dir = r.original.parent().unwrap();
        let name = r.original.file_name().and_then(|n| n.to_str()).unwrap();
        let target = crate::pathutil::unique_in(dir, name, meta.is_dir())?;
        crate::shell::move_path(stored, &target)?;
        Ok(target)
    }
}

fn ops(t: &Tmp) -> FileOps<TestShell> {
    let guard = Guard::new(
        &[t.0.join("home")],
        &[t.0.join("system"), t.0.join("alfred")],
    );
    FileOps::new(guard, TestShell::new(t.0.join("trash")))
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn copy_move_rename_mkdir_with_undo() {
    let t = Tmp::new();
    let o = ops(&t);
    let src = t.file("home/a.txt", "один");
    let dst = t.dir("home/куда");

    let copy = o.copy(&src, &dst, Scope::InRoots).unwrap();
    assert_eq!(read(&copy.path), "один");
    assert!(src.exists());
    let undone = o.undo(&copy.undo).unwrap();
    assert!(!copy.path.exists(), "копия ушла из папки");
    assert!(matches!(undone.undo, Undo::Trashed { .. }));

    let moved = o.move_to(&src, &dst, Scope::InRoots).unwrap();
    assert!(!src.exists() && moved.path.exists());
    o.undo(&moved.undo).unwrap();
    assert!(src.exists() && !moved.path.exists());

    let renamed = o.rename(&src, "б.txt", Scope::InRoots).unwrap();
    assert_eq!(renamed.path, t.0.join("home/б.txt"));
    assert!(!src.exists());
    o.undo(&renamed.undo).unwrap();
    assert!(src.exists());

    let dir = o
        .create_dir(&t.0.join("home"), "Новая", Scope::InRoots)
        .unwrap();
    assert!(dir.path.is_dir());
    o.undo(&dir.undo).unwrap();
    assert!(!dir.path.exists());
}

#[test]
fn undo_of_created_dir_refuses_when_not_empty() {
    let t = Tmp::new();
    let o = ops(&t);
    t.dir("home");
    let dir = o
        .create_dir(&t.0.join("home"), "П", Scope::InRoots)
        .unwrap();
    fs::write(dir.path.join("x"), "1").unwrap();
    assert!(matches!(
        o.undo(&dir.undo),
        Err(FilesError::UndoImpossible(_))
    ));
    assert!(dir.path.exists());
}

#[test]
fn a_copy_that_broke_off_leaves_nothing_behind() {
    let t = Tmp::new();
    let o = ops(&t);
    t.file("home/папка/а.txt", "один");
    t.dir(&format!("home/папка/б{}", "/в".repeat(80)));
    let dst = t.dir("home/копии");
    assert!(
        o.copy(&t.0.join("home/папка"), &dst, Scope::InRoots)
            .is_err()
    );
    assert!(fs::read_dir(&dst).unwrap().next().is_none());
    assert_eq!(read(&t.0.join("home/папка/а.txt")), "один");
}

#[test]
fn copy_folder_recursively() {
    let t = Tmp::new();
    let o = ops(&t);
    t.file("home/папка/в/глубине.txt", "g");
    t.file("home/папка/верх.txt", "v");
    let dst = t.dir("home/цель");
    let done = o
        .copy(&t.0.join("home/папка"), &dst, Scope::InRoots)
        .unwrap();
    assert_eq!(read(&done.path.join("в/глубине.txt")), "g");
    assert_eq!(read(&done.path.join("верх.txt")), "v");
    // Папку внутрь себя нельзя.
    let inside = t.dir("home/папка/в");
    let err = o
        .copy(&t.0.join("home/папка"), &inside, Scope::InRoots)
        .unwrap_err();
    assert!(matches!(err, FilesError::IntoItself));
}

#[test]
fn collisions_get_suffix_and_never_overwrite() {
    let t = Tmp::new();
    let o = ops(&t);
    let src = t.file("home/a.txt", "новый");
    let dst = t.dir("home/d");
    t.file("home/d/a.txt", "старый");
    let c1 = o.copy(&src, &dst, Scope::InRoots).unwrap();
    assert_eq!(c1.path, dst.join("a (2).txt"));
    let c2 = o.copy(&src, &dst, Scope::InRoots).unwrap();
    assert_eq!(c2.path, dst.join("a (3).txt"));
    assert_eq!(read(&dst.join("a.txt")), "старый");

    // Переименование в занятое имя.
    t.file("home/b.txt", "b");
    let r = o.rename(&src, "b.txt", Scope::InRoots).unwrap();
    assert_eq!(r.path, t.0.join("home/b (2).txt"));
    assert_eq!(read(&t.0.join("home/b.txt")), "b");

    // Папка: суффикс в конец.
    t.dir("home/Папка");
    let d = o
        .create_dir(&t.0.join("home"), "Папка", Scope::InRoots)
        .unwrap();
    assert_eq!(d.path, t.0.join("home/Папка (2)"));

    // Перемещение в занятое имя.
    let other = t.file("home/x/a.txt", "иной");
    let m = o.move_to(&other, &dst, Scope::InRoots).unwrap();
    assert_eq!(m.path, dst.join("a (4).txt"));
    assert_eq!(read(&dst.join("a.txt")), "старый");
}

#[test]
fn delete_goes_to_trash_and_undo_restores() {
    let t = Tmp::new();
    let o = ops(&t);
    let f = t.file("home/дело.txt", "важное");
    let d = o.delete(&f, Scope::InRoots).unwrap();
    assert!(!f.exists());
    let Undo::Trashed {
        stored: Some(stored),
        ..
    } = &d.undo
    else {
        panic!("нет места в корзине")
    };
    assert!(stored.starts_with(t.0.join("trash")));
    assert_eq!(read(stored), "важное");
    let back = o.undo(&d.undo).unwrap();
    assert_eq!(back.path, f);
    assert_eq!(read(&f), "важное");
    assert!(!stored.exists());

    // Место успели занять: ничего не затираем, отказываем, файл остаётся в корзине.
    let d = o.delete(&f, Scope::InRoots).unwrap();
    fs::write(&f, "занято").unwrap();
    assert!(matches!(
        o.undo(&d.undo),
        Err(FilesError::UndoImpossible(_))
    ));
    assert_eq!(read(&f), "занято");
    fs::remove_file(&f).unwrap();
    o.undo(&d.undo).unwrap();
    assert_eq!(read(&f), "важное");

    // Папка целиком.
    t.file("home/пап/внутри.txt", "1");
    let d = o.delete(&t.0.join("home/пап"), Scope::InRoots).unwrap();
    assert!(!t.0.join("home/пап").exists());
    o.undo(&d.undo).unwrap();
    assert_eq!(read(&t.0.join("home/пап/внутри.txt")), "1");
}

#[test]
fn system_paths_are_refused() {
    let t = Tmp::new();
    let o = ops(&t);
    let sys_file = t.file("system/core.dll", "x");
    let own = t.file("alfred/alfred.exe", "x");
    let mine = t.file("home/мой.txt", "x");
    let is = |r: Result<Done, FilesError>, want: Refusal| matches!(r, Err(FilesError::Refused(g)) if g == want);
    assert!(is(
        o.delete(&sys_file, Scope::Explicit),
        Refusal::SystemPath
    ));
    assert!(is(o.delete(&own, Scope::Explicit), Refusal::SystemPath));
    assert!(is(
        o.rename(&sys_file, "q.dll", Scope::Explicit),
        Refusal::SystemPath
    ));
    assert!(is(
        o.move_to(&sys_file, &t.0.join("home"), Scope::Explicit),
        Refusal::SystemPath
    ));
    assert!(is(
        o.copy(&mine, &t.0.join("system"), Scope::Explicit),
        Refusal::SystemPath
    ));
    assert!(is(
        o.create_dir(&t.0.join("system"), "n", Scope::Explicit),
        Refusal::SystemPath
    ));
    // Родитель защищённых путей тоже неприкосновенен.
    assert!(is(o.delete(&t.0, Scope::Explicit), Refusal::SystemPath));
    // Корень диска.
    assert!(is(
        o.delete(&crate::pathutil::test_abs("/"), Scope::Explicit),
        Refusal::DriveRoot
    ));
    // Известная папка целиком.
    assert!(is(
        o.delete(&t.dir("home"), Scope::InRoots),
        Refusal::RootItself
    ));
    assert!(sys_file.exists() && own.exists() && mine.exists());
}

#[test]
fn outside_roots_needs_explicit_full_path() {
    let t = Tmp::new();
    let o = ops(&t);
    let outside = t.file("elsewhere/чужой.txt", "x");
    let err = o.delete(&outside, Scope::InRoots).unwrap_err();
    assert!(matches!(err, FilesError::Refused(Refusal::OutsideRoots)));
    assert!(outside.exists());
    assert!(matches!(
        o.delete(Path::new("относительный/путь"), Scope::Explicit),
        Err(FilesError::Refused(Refusal::NotAbsolute))
    ));
    o.delete(&outside, Scope::Explicit).unwrap();
    assert!(!outside.exists());
}

#[test]
fn bad_names_rejected() {
    let t = Tmp::new();
    let o = ops(&t);
    let f = t.file("home/a.txt", "x");
    for bad in ["", "..", "a/b", "a\\b", "x:y", "con*"] {
        assert!(
            matches!(
                o.rename(&f, bad, Scope::InRoots),
                Err(FilesError::InvalidName)
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        o.create_dir(&t.0.join("home"), "../out", Scope::InRoots),
        Err(FilesError::InvalidName)
    ));
    assert!(f.exists());
}

#[test]
fn open_and_reveal_go_through_shell_and_exe_is_refused() {
    let t = Tmp::new();
    let o = ops(&t);
    let doc = t.file("home/читать.pdf", "x");
    let exe = t.file("home/setup.exe", "x");
    let d = o.open(&doc, Scope::InRoots).unwrap();
    assert_eq!(d.undo, Undo::Nothing);
    o.reveal(&doc, Scope::InRoots).unwrap();
    assert!(matches!(
        o.open(&exe, Scope::InRoots),
        Err(FilesError::Refused(Refusal::Executable))
    ));
    // После «да» хозяина программа запускается, скрипт и файл вне его папок нет.
    let bat = t.file("home/setup.bat", "x");
    assert!(o.launch(&exe).is_ok() && o.launch(&bat).is_err());
    let outside = t.file("other/setup.exe", "x");
    assert!(o.launch(&outside).is_err());
    for bad in [
        "a.js", "a.vbs", "a.hta", "a.scr", "a.url", "a.py", "a.ps1", "a.EXE", "a.bat", "a.lnk",
    ] {
        let f = t.file(&format!("home/{bad}"), "x");
        assert!(
            matches!(
                o.open(&f, Scope::InRoots),
                Err(FilesError::Refused(Refusal::Executable))
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        o.undo(&Undo::Nothing),
        Err(FilesError::UndoImpossible(_))
    ));
    let calls = o.shell_calls();
    assert_eq!(calls.len(), 3);
    assert!(calls[0].starts_with("open ") && calls[1].starts_with("reveal "));
    assert!(matches!(
        o.open(&t.0.join("home/нет.pdf"), Scope::InRoots),
        Err(FilesError::NotFound)
    ));
}

#[test]
fn undo_records_survive_json() {
    let u = Undo::Moved {
        from: crate::pathutil::test_abs("/a"),
        to: crate::pathutil::test_abs("/b"),
        mark: None,
    };
    let s = serde_json::to_string(&u).unwrap();
    assert_eq!(serde_json::from_str::<Undo>(&s).unwrap(), u);
}

impl FileOps<TestShell> {
    fn shell_calls(&self) -> Vec<String> {
        self.shell().calls.lock().unwrap().clone()
    }
}

#[test]
fn audit_undo_should_preserve_new_document_in_copy() {
    let t = Tmp::new();
    let o = ops(&t);
    let src = t.dir("home/original");
    t.file("home/original/base.txt", "v1");
    let dst = t.dir("home/dst");
    let copied = o.copy(&src, &dst, Scope::InRoots).unwrap();
    let extra = copied.path.join("user-added.txt");
    fs::write(&extra, "new work").unwrap();
    let r = o.undo(&copied.undo);
    assert!(
        r.is_err() && extra.is_file(),
        "undo_ok={} new_file_in_place={}",
        r.is_ok(),
        extra.is_file()
    );
}

#[test]
fn audit_undo_should_preserve_edited_file() {
    let t = Tmp::new();
    let o = ops(&t);
    let src = t.file("home/file.txt", "initial");
    let dst = t.dir("home/dst");
    let copied = o.copy(&src, &dst, Scope::InRoots).unwrap();
    fs::write(&copied.path, "new edits by owner").unwrap();
    let r = o.undo(&copied.undo);
    assert!(
        r.is_err() && copied.path.exists(),
        "undo_ok={} edited_file_in_place={}",
        r.is_ok(),
        copied.path.exists()
    );
}

#[test]
fn undo_of_move_and_rename_refuses_when_file_was_changed_or_replaced() {
    let t = Tmp::new();
    let o = ops(&t);
    let src = t.file("home/a.txt", "один");
    let dst = t.dir("home/куда");
    // Изменённый после переноса файл не возвращается.
    let moved = o.move_to(&src, &dst, Scope::InRoots).unwrap();
    fs::write(&moved.path, "правки хозяина, длиннее").unwrap();
    assert!(matches!(
        o.undo(&moved.undo),
        Err(FilesError::UndoImpossible(_))
    ));
    assert_eq!(read(&moved.path), "правки хозяина, длиннее");
    assert!(!src.exists());
    // Подменённый другим файлом с тем же именем - тоже.
    let renamed = o.rename(&moved.path, "б.txt", Scope::InRoots).unwrap();
    fs::remove_file(&renamed.path).unwrap();
    fs::write(&renamed.path, "чужой, совсем другой").unwrap();
    assert!(matches!(
        o.undo(&renamed.undo),
        Err(FilesError::UndoImpossible(_))
    ));
    assert_eq!(read(&renamed.path), "чужой, совсем другой");
}

#[test]
fn restore_by_name_never_overwrites_and_is_unambiguous() {
    let t = Tmp::new();
    let o = ops(&t);
    let a = t.file("home/отчёт за май.txt", "а");
    let b = t.file("home/рецепт.txt", "б");
    o.delete(&a, Scope::InRoots).unwrap();
    o.delete(&b, Scope::InRoots).unwrap();
    // Два разных файла под одним словом - не выбираем за хозяина.
    let c = t.file("home/отчёт за июнь.txt", "в");
    o.delete(&c, Scope::InRoots).unwrap();
    assert!(matches!(
        o.restore_named("отчёт", Scope::InRoots),
        Err(FilesError::Ambiguous(2))
    ));
    let r = o.restore_named("рецепт", Scope::InRoots).unwrap();
    assert_eq!((r.path.clone(), read(&b)), (b.clone(), "б".to_owned()));
    // Прежнее место занято: отказ, чужое не тронуто.
    o.delete(&b, Scope::InRoots).unwrap();
    fs::write(&b, "новый").unwrap();
    assert!(matches!(
        o.restore_named("рецепт", Scope::InRoots),
        Err(FilesError::UndoImpossible(_))
    ));
    assert_eq!(read(&b), "новый");
    assert!(matches!(
        o.restore_named("нет такого", Scope::InRoots),
        Err(FilesError::NotFound)
    ));
}

#[test]
fn archives_html_and_code_files_open_but_not_runnable_names() {
    let t = Tmp::new();
    let o = ops(&t);
    for ok in ["a.zip", "a.html", "a.rs", "a.json", "noext"] {
        let f = t.file(&format!("home/{ok}"), "x");
        o.open(&f, Scope::InRoots)
            .unwrap_or_else(|e| panic!("{ok}: {e:?}"));
    }
    // Поток «файл:поток» и пробелы/точки в конце имени не обходят отказ.
    let f = t.file("home/doc.txt", "x");
    let mut ads = f.clone().into_os_string();
    ads.push(":evil.exe");
    assert!(o.open(std::path::Path::new(&ads), Scope::InRoots).is_err());
}

#[test]
fn month_and_plain_words_by_meaning() {
    // «Мой файл за март» без имени: месяц - время изменения, а «презентацию, которую я делал
    // на прошлой неделе» - класс и неделя, без слов-связок в имени.
    let mut p = QueryParser::new();
    let w = p.parse("мой файл за март");
    assert_eq!(w.query.time, TimeFilter::Month(3));
    assert_eq!(w.query.name, "");
    let w = p.parse("презентацию которую я делал на прошлой неделе");
    assert_eq!(w.query.kind, Some(Kind::Slides));
    assert_eq!(w.query.time, TimeFilter::LastWeek);
    assert_eq!(w.query.name, "");
    let w = p.parse("фото за июнь");
    assert_eq!(w.query.kind, Some(Kind::Image));
    assert_eq!(w.query.time, TimeFilter::Month(6));

    // Сейчас 15 июня 2025: июнь - этот год, июль - прошлый, май - этот.
    let t = Tmp::new();
    t.file("a/июньский.txt", "x");
    set_mtime(&t.0.join("a/июньский.txt"), ago(86_400));
    t.file("a/майский.txt", "x");
    set_mtime(&t.0.join("a/майский.txt"), ago(30 * 86_400));
    let idx = build(&t.0.join("a"));
    let in_month = |m| {
        let q = FileQuery {
            time: TimeFilter::Month(m),
            ..FileQuery::default()
        };
        names(&idx.find(&q, clock(0)))
    };
    assert_eq!(in_month(6), ["июньский.txt"]);
    assert_eq!(in_month(5), ["майский.txt"]);
    assert!(in_month(7).is_empty());
}

#[test]
fn everyday_phrases_lose_verbs_and_get_period_and_folder() {
    let mut p = QueryParser::new();
    let w = p.parse("открой последний скачанный файл");
    assert_eq!(
        (w.query.name.as_str(), w.query.time),
        ("", TimeFilter::Latest)
    );
    let w = p.parse("покажи фото с рабочего стола");
    assert_eq!(
        (w.folder, w.query.kind),
        (Some(KnownFolder::Desktop), Some(Kind::Image))
    );
    let w = p.parse("найди видео за последние три дня");
    assert_eq!(
        (w.query.time, w.query.name.as_str()),
        (TimeFilter::LastDays(3), "")
    );
    let w = p.parse("найди самый большой файл в загрузках");
    assert_eq!((w.query.sort, w.query.name.as_str()), (Sort::Largest, ""));
    let w = p.parse("договор за 2 недели");
    assert_eq!(
        (w.query.time, w.query.name.as_str()),
        (TimeFilter::LastDays(14), "договор")
    );
}

/// Все имена под папкой, чтобы сравнить «до» и «после отмены».
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                dirs.push(p.clone());
            }
            out.push(p);
        }
    }
    out.sort();
    out
}

#[test]
fn sort_by_kind_overwrites_nothing_and_one_undo_returns_everything() {
    let t = Tmp::new();
    let o = ops(&t);
    let home = t.dir("home");
    for f in [
        "кот.JPG",
        "отчёт.docx",
        "счёт.pdf",
        "ролик.mp4",
        "ярлык.lnk",
        "игра.exe",
        "непонятное.xyz",
        "качается.zip.crdownload",
        "проект/внутри.png",
    ] {
        t.file(&format!("home/{f}"), f);
    }
    // Пустой файл рядом с недокачанным: это заготовка браузера, её не трогаем.
    t.file("home/качается.pdf", "");
    t.file("home/Картинки/кот.JPG", "прежний");
    let before = tree(&home);

    let said = groups("картинки и документы").unwrap();
    let done = o
        .sort_by_kind(&home, &said, Scope::InRoots, &|| false)
        .unwrap();
    assert_eq!((done.moved, done.folders, done.skipped), (3, 2, 2));
    assert_eq!(read(&home.join("Картинки/кот.JPG")), "прежний");
    assert_eq!(read(&home.join("Картинки/кот (2).JPG")), "кот.JPG");
    assert!(home.join("Документы/счёт.pdf").is_file());
    for stays in [
        "ролик.mp4",
        "ярлык.lnk",
        "непонятное.xyz",
        "проект/внутри.png",
    ] {
        assert!(home.join(stays).is_file(), "{stays}");
    }

    o.undo(&done.undo).unwrap();
    assert_eq!(tree(&home), before);
    assert_eq!(read(&home.join("кот.JPG")), "кот.JPG");

    // Изменённый после раскладки файл остаётся, остальные возвращаются, и об этом сказано.
    let again = o
        .sort_by_kind(&home, &said, Scope::InRoots, &|| false)
        .unwrap();
    fs::write(home.join("Документы/отчёт.docx"), "новая правка").unwrap();
    assert!(matches!(
        o.undo(&again.undo),
        Err(FilesError::UndoImpossible(_))
    ));
    assert!(home.join("счёт.pdf").is_file() && home.join("кот.JPG").is_file());
    assert_eq!(read(&home.join("Документы/отчёт.docx")), "новая правка");
}

#[test]
fn sort_by_kind_refuses_foreign_folders_and_unknown_kinds() {
    let t = Tmp::new();
    let o = ops(&t);
    for d in ["system", "чужая"] {
        let file = t.file(&format!("{d}/a.png"), "x");
        let dir = file.parent().unwrap();
        let r = o.sort_by_kind(dir, &groups("").unwrap(), Scope::InRoots, &|| false);
        assert!(matches!(r, Err(FilesError::Refused(_))), "{d}");
        assert!(file.is_file());
    }
    // Условие не отбрасывается молча: по первому слову переехало бы всё.
    for no in [
        "картинки, всякое",
        "картинки с котами",
        "документы старше месяца",
        "картинки кроме скриншотов",
        "не картинки",
        "видеокарта",
        "фотокнига",
        "tabletten",
        "кодекс",
        ",",
    ] {
        assert_eq!(groups(no), None, "{no}");
    }
    for named in [
        "фотографии",
        "видеофайлы",
        "архивы",
        "pictures",
        "spreadsheets",
        "программы",
    ] {
        assert_eq!(groups(named).map(|g| g.len()), Some(1), "{named}");
    }
    assert_eq!(groups("все файлы"), groups(""));
    assert_eq!(groups("все картинки и текстовые файлы").unwrap().len(), 2);
    // Узкий вид важнее общего: таблица идёт в «Таблицы», а не в «Документы».
    t.file("home/смета.xlsx", "x");
    let said = groups("документы, таблицы").unwrap();
    let home = t.0.join("home");
    o.sort_by_kind(&home, &said, Scope::InRoots, &|| false)
        .unwrap();
    assert!(home.join("Таблицы/смета.xlsx").is_file() && !home.join("Документы").exists());
}

/// Открытый другой программой файл не двигается.
#[cfg(windows)]
#[test]
fn sort_by_kind_skips_a_file_held_open() {
    let t = Tmp::new();
    let o = ops(&t);
    let file = t.file("home/a.docx", "x");
    let held = fs::File::open(&file).unwrap();
    let home = t.0.join("home");
    let done = o
        .sort_by_kind(&home, &groups("").unwrap(), Scope::InRoots, &|| false)
        .unwrap();
    assert_eq!((done.moved, done.skipped), (0, 1));
    drop(held);
    assert!(file.is_file());
}

/// Файлы проекта нужны ему на местах: ни он сам, ни его подпапки не раскладываются.
#[test]
fn sort_by_kind_leaves_projects_alone() {
    let t = Tmp::new();
    let o = ops(&t);
    t.dir("home/сайт/.git");
    t.file("home/сайт/README.md", "x");
    t.file("home/сайт/assets/logo.png", "x");
    t.file("home/игра/Игра.sln", "x");
    t.file("home/фото/кот.png", "x");
    let before = tree(&t.0);
    let sort = |dir: &str| {
        let usual = groups("").unwrap();
        o.sort_by_kind(&t.0.join(dir), &usual, Scope::InRoots, &|| false)
    };
    for dir in ["home/сайт", "home/сайт/assets", "home/игра"] {
        assert!(matches!(sort(dir), Err(FilesError::Project)), "{dir}");
    }
    assert_eq!(tree(&t.0), before);
    // Файл проекта прямо в известной папке мешает только ей самой.
    t.file("home/package.json", "x");
    assert!(matches!(sort("home"), Err(FilesError::Project)));
    assert_eq!(sort("home/фото").unwrap().moved, 1);
}

#[test]
fn a_stopped_sort_can_still_be_undone() {
    let t = Tmp::new();
    let o = ops(&t);
    for i in 0..5 {
        t.file(&format!("home/{i}.png"), "x");
    }
    let home = t.0.join("home");
    let before = tree(&home);
    let asked = std::cell::Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 2
    };
    let usual = groups("").unwrap();
    let done = o
        .sort_by_kind(&home, &usual, Scope::InRoots, &stop)
        .unwrap();
    assert_eq!((done.moved, done.stopped), (2, true));
    o.undo(&done.undo).unwrap();
    assert_eq!(tree(&home), before);
}

/// Вес считается со всем, что внутри; по ссылке не ходим; «стоп» и срок обрывают подсчёт честно.
#[test]
fn folder_size_counts_everything_inside_and_can_be_cut() {
    let t = Tmp::new();
    t.file("home/a.txt", "123");
    t.file("home/в/глубине/b.txt", "12345");
    #[cfg(unix)]
    {
        t.file("home/.скрытый", "123456");
        t.file("чужое/big.bin", "1234567890");
        std::os::unix::fs::symlink(t.0.join("чужое"), t.0.join("home/ссылка")).unwrap();
        // Круг из ссылок не зацикливает.
        std::os::unix::fs::symlink(t.0.join("home"), t.0.join("home/в/круг")).unwrap();
    }
    let home = t.0.join("home");
    let long = Duration::from_mins(1);
    let size = folder_size(&home, long, &|| false).unwrap();
    let hidden = if cfg!(unix) { (6, 1) } else { (0, 0) };
    assert_eq!((size.bytes, size.files), (8 + hidden.0, 2 + hidden.1));
    assert!(!size.partial);
    // Самый большой ищется и в глубине, но не среди скрытых и не по ссылке.
    assert_eq!((size.largest.as_str(), size.largest_bytes), ("b.txt", 5));
    // Папка внутри весит всё, что в ней на любой глубине.
    assert_eq!(size.inner, [("в".to_owned(), 5)]);
    let size = folder_size(&home, long, &|| true).unwrap();
    assert!(size.stopped && size.partial);
    let size = folder_size(&home, Duration::ZERO, &|| false).unwrap();
    assert!(size.partial && !size.stopped);
    assert!(folder_size(&t.0.join("нет"), long, &|| false).is_err());
}

/// Новые файлы за срок: скрытое и недокачанное не в счёт, старая подпапка мессенджера видна,
/// распакованный сегодня архив нет.
#[test]
fn fresh_files_are_what_came_within_the_period() {
    let t = Tmp::new();
    t.file("d/билет.pdf", "x");
    t.file("d/кино.mkv.crdownload", "x");
    t.file("d/~$план.docx", "x");
    t.file("d/Архив/внутри.txt", "x");
    let dir = t.0.join("d");
    // Часы сдвигаются вместо времени файлов: время создания файла подменить нельзя.
    let at = |days: u64| Clock {
        now: SystemTime::now() + Duration::from_hours(24 * days),
        utc_offset_secs: 0,
    };
    let ask = |inside, time, days, limit, stop: bool| {
        fresh_files(&dir, inside, time, at(days), limit, &|| stop).unwrap()
    };
    let long = Duration::from_mins(1);
    let names = |inside, time, days| ask(inside, time, days, long, false).names();
    assert!(ask(true, TimeFilter::Today, 0, long, true).stopped);
    let cut = ask(true, TimeFilter::Today, 0, Duration::ZERO, false);
    assert!(cut.partial && !cut.stopped);
    assert_eq!(names(true, TimeFilter::Today, 0), ["билет.pdf"]);
    assert_eq!(names(true, TimeFilter::LastDays(3), 2), ["билет.pdf"]);
    assert!(names(false, TimeFilter::Today, 3).is_empty());
    let long_ago = TimeFilter::between((2020, 1, 1), (2020, 12, 31));
    // Подпапка вне срока просматривается, но и её файл в этот срок не попал.
    assert!(names(true, long_ago, 0).is_empty());
    let clock = clock(3 * 3600);
    let day = TimeFilter::between((2025, 6, 15), (2025, 6, 15));
    let start = 1_749_934_800_000; // 2025-06-15 00:00 по Москве
    assert!(crate::query::time_ok(day, start, clock));
    assert!(!crate::query::time_ok(day, start - 1, clock));
    assert!(!crate::query::time_ok(day, start + 86_400_000, clock));
}
