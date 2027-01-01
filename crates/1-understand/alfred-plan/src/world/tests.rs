//! Тесты строк плана про сайты, файлы и память.

use alfred_intent::AppCatalog;

use super::*;
use crate::parse_line;

fn p(line: &str) -> PlanLine {
    parse_line(line, &AppCatalog::builtin())
}

fn t(s: &str) -> Target {
    Target::new(s)
}

fn act(k: ActionKind) -> PlanLine {
    PlanLine::Act(k)
}

#[test]
fn browser_tab_and_find_lines() {
    assert_eq!(
        p("browser edge"),
        act(ActionKind::UseBrowser {
            browser: WebBrowser::Edge
        })
    );
    assert_eq!(
        p("BROWSER Firefox"),
        act(ActionKind::UseBrowser {
            browser: WebBrowser::Firefox
        })
    );
    assert_eq!(p("browser netscape"), PlanLine::Unknown);
    assert_eq!(
        p("tab switch отпуск"),
        act(ActionKind::WebTab {
            op: WebTabOp::Switch(t("отпуск"))
        })
    );
    assert_eq!(
        p("tab close"),
        act(ActionKind::WebTab {
            op: WebTabOp::Close
        })
    );
    for (line, op) in [
        ("tab close others", WebTabOp::CloseMany(TabSide::Others)),
        ("tab close left", WebTabOp::CloseMany(TabSide::Left)),
        ("tab close right", WebTabOp::CloseMany(TabSide::Right)),
        ("tab reopen", WebTabOp::Reopen),
        ("tab swap", WebTabOp::Swap),
    ] {
        assert_eq!(p(line), act(ActionKind::WebTab { op }), "{line}");
    }
    assert_eq!(p("tab new"), act(ActionKind::WebTab { op: WebTabOp::New }));
    for bad in [
        "tab",
        "tab switch",
        "tab close now",
        "tab dance",
        "find_on_page",
    ] {
        assert_eq!(p(bad), PlanLine::Unknown, "{bad}");
    }
    assert_eq!(
        p("find_on_page цена"),
        act(ActionKind::FindOnPage {
            text: t("цена")
        })
    );
}

#[test]
fn site_app_lines() {
    let form = |page: &str, fields: &[(&str, &str)], save| {
        act(ActionKind::WebApp {
            op: Box::new(WebAppOp::Form {
                page: t(page),
                fields: fields.iter().map(|(l, v)| (t(l), t(v))).collect(),
                save,
            }),
        })
    };
    assert_eq!(
        p("form new post | Title = Hello | Body=a=b | save"),
        form("new post", &[("Title", "Hello"), ("Body", "a=b")], true)
    );
    assert_eq!(
        p("form | Name=Лампа"),
        form("", &[("Name", "Лампа")], false)
    );
    assert_eq!(
        p("learn_site practice"),
        act(ActionKind::WebApp {
            op: Box::new(WebAppOp::Learn { practice: true })
        })
    );
    // Учебная админка на своей машине открывается обычной строкой `site`.
    assert!(matches!(
        p("site http://127.0.0.1:8101/index.html"),
        PlanLine::Act(ActionKind::OpenSite { .. })
    ));
    assert_eq!(
        p("table_sort Price"),
        act(ActionKind::WebApp {
            op: Box::new(WebAppOp::Table(TableOp::Sort(t("Price"))))
        })
    );
    assert_eq!(p("table_open"), PlanLine::Unknown);
    for bad in [
        "form",
        "form page",
        "form page | save",
        "form p | =x",
        "learn_site now",
    ] {
        assert_eq!(p(bad), PlanLine::Unknown, "{bad}");
    }
}

/// 25.12, настоящий Claude: «site википедия дирижабль» уходило ему назад как непонятое, лишний круг.
#[test]
fn a_site_takes_the_words_to_find_on_it() {
    let site = |url: &str| act(ActionKind::OpenSite { site: t(url) });
    for (line, url) in [
        (
            "site википедия дирижабль",
            "https://ru.wikipedia.org/wiki/Special:Search/дирижабль",
        ),
        (
            "site de.wikipedia.org «Orion (Sternbild)»",
            "https://de.wikipedia.org/wiki/Special:Search/Orion_(Sternbild)",
        ),
        (
            "site wikipedia C# и C++?",
            "https://ru.wikipedia.org/wiki/Special:Search/C%23_и_C%2B%2B%3F",
        ),
        (
            "site ru.wikipedia.org/wiki/Дирижабль",
            "https://ru.wikipedia.org/wiki/Дирижабль",
        ),
        ("site google карты", "https://www.google.com/maps"),
        ("site google translate", "https://translate.google.com/"),
    ] {
        assert_eq!(p(line), site(url), "{line}");
    }
    assert_eq!(p("site youtube котики"), p("search youtube котики"));
    assert_eq!(p("site google погода"), p("search google погода"));
    // Где искать на прочих сайтах, код не знает, а чужой адрес Википедией не становится.
    for bad in [
        "site хабр rust",
        "site wikipedia.org.evil.example дирижабль",
    ] {
        assert_eq!(p(bad), PlanLine::Unknown, "{bad}");
    }
}

#[test]
fn result_and_visit_lines() {
    let open = |pick| act(ActionKind::OpenResult { pick });
    assert_eq!(p("result 2"), open(ResultPick::Nth(2)));
    assert_eq!(p("RESULT video 1"), open(ResultPick::NthVideo(1)));
    assert_eq!(
        p("result wikipedia"),
        open(ResultPick::Words(t("wikipedia")))
    );
    assert_eq!(
        p("visit habr.com rust"),
        open(ResultPick::Visited(t("habr.com rust")))
    );
    for bad in ["result", "result 0", "result 99", "visit"] {
        assert_eq!(p(bad), PlanLine::Unknown, "{bad}");
    }
}

#[test]
fn web_lines() {
    assert_eq!(
        p("site youtube"),
        act(ActionKind::OpenSite {
            site: t("https://www.youtube.com/")
        })
    );
    assert_eq!(
        p("SITE example.com"),
        act(ActionKind::OpenSite {
            site: t("https://example.com")
        })
    );
    assert_eq!(
        p("search youtube funny cats"),
        act(ActionKind::WebSearch {
            engine: WebEngine::YouTube,
            query: t("funny cats")
        })
    );
    assert_eq!(
        p("Search GOOGLE погода в Москве"),
        act(ActionKind::WebSearch {
            engine: WebEngine::Google,
            query: t("погода в Москве")
        })
    );
    assert_eq!(p("read"), act(ActionKind::ReadPage));
    assert_eq!(p("back"), act(ActionKind::WebBack));
    for (word, dir) in [
        ("down", WebScroll::Down),
        ("UP", WebScroll::Up),
        ("top", WebScroll::Top),
        ("bottom", WebScroll::Bottom),
    ] {
        assert_eq!(
            p(&format!("scroll {word}")),
            act(ActionKind::WebScroll { dir })
        );
    }
    assert_eq!(
        p("click Войти"),
        act(ActionKind::ClickText {
            text: t("Войти")
        })
    );
}

#[test]
fn file_lines() {
    assert_eq!(
        p("find_file отчёт"),
        act(ActionKind::FindFile {
            query: t("отчёт")
        })
    );
    assert_eq!(
        p("open_file отчёт"),
        act(ActionKind::OpenFile {
            query: t("отчёт"),
            folder: false
        })
    );
    assert_eq!(
        p("open_folder загрузки"),
        act(ActionKind::OpenFile {
            query: t("загрузки"),
            folder: true
        })
    );
    assert_eq!(
        p("copy_file отчёт > документы"),
        act(ActionKind::CopyFile {
            query: t("отчёт"),
            dest: t("документы")
        })
    );
    assert_eq!(
        p("move_file отчёт > загрузки"),
        act(ActionKind::MoveFile {
            query: t("отчёт"),
            dest: t("загрузки")
        })
    );
    assert_eq!(
        p("rename_file отчёт > итоги"),
        act(ActionKind::RenameFile {
            query: t("отчёт"),
            new_name: t("итоги")
        })
    );
    assert_eq!(
        p("delete_file отчёт"),
        act(ActionKind::DeleteFile {
            query: t("отчёт")
        })
    );
    assert_eq!(
        p("write_file Покупки > рабочий стол | молоко\\nхлеб"),
        act(ActionKind::WriteFile {
            file: Box::new(alfred_domain::NewFile {
                name: t("Покупки"),
                folder: t("рабочий стол"),
                text: t("молоко\nхлеб"),
            })
        })
    );
    // В конец готового файла; стрелки внутри нового текста остаются текстом.
    let file = |line: &str| match p(line) {
        PlanLine::Act(ActionKind::WriteFile { file }) => *file,
        other => unreachable!("{other:?}"),
    };
    let end = file("write_file покупки.txt >> сыр | 2\\nчай");
    assert!(end.appends() && !end.on_top());
    let top = file("write_file покупки << сыр >> чай");
    assert!(top.on_top() && top.text == t("сыр >> чай") && top.name == t("покупки"));
    assert_eq!(end.name, t("покупки.txt"));
    assert_eq!(end.text, t("сыр | 2\nчай"));
    let inside = file("write_file покупки > документы >> сыр");
    assert!(inside.appends() && inside.name == t("документы/покупки"));
    assert!(!file("write_file покупки | a >> b").appends());
    // Забытая черта перед сроком и настоящее имя папки из двух слов.
    assert_eq!(p("new_files here all"), p("new_files here | all"));
    assert_eq!(p("new_files 7d"), p("new_files downloads | 7d"));
    assert_eq!(p("new_files Мои фото"), p("new_files Мои фото | today"));
}

/// `later 20m open calc` мозг пишет сам, по образцу `remind 20m`: раньше строка возвращалась ему.
#[test]
fn a_deed_may_be_put_off_from_this_minute() {
    for (line, secs) in [
        ("later 20m open calc", 1200),
        ("later 2h open calc", 7200),
        ("later 5 open calc", 300),
    ] {
        let PlanLine::Act(ActionKind::Wait { op }) = p(line) else {
            panic!("{line}");
        };
        let alfred_domain::WaitOp::Start(plan) = *op else {
            panic!("{line}");
        };
        assert_eq!(plan.until, alfred_domain::WaitUntil::After { secs });
        let open = alfred_domain::WaitThen::Ask(t("открой calc"));
        assert_eq!(plan.then, Some(open), "{line}");
    }
}

#[test]
fn reminder_lines_name_a_day() {
    let at = |minute, day, text: &str| {
        act(ActionKind::RemindAt {
            minute,
            either_half: false,
            day,
            text: t(text),
        })
    };
    assert_eq!(
        p("remind_at 15:00 call mom"),
        at(900, RemindDay::Nearest, "call mom")
    );
    assert_eq!(
        p("remind_at +09:30 tea"),
        at(570, RemindDay::Tomorrow, "tea")
    );
    assert_eq!(
        p("remind_at every day 09:00 tea"),
        at(540, RemindDay::Every(RemindDay::ALL), "tea")
    );
    assert_eq!(
        p("remind_at every mon,fri 09:00 tea"),
        at(540, RemindDay::Every(0b1_0001), "tea")
    );
    let date = RemindDay::Date {
        day: 25,
        month: Some(12),
        year: Some(2026),
    };
    assert_eq!(p("remind_at 2026-12-25 15:00 врач"), at(900, date, "врач"));
    assert_eq!(
        p("remind_at 08:00 alarm: принять таблетки"),
        at(480, RemindDay::Nearest, "Будильник: принять таблетки")
    );
    assert_eq!(
        p("remind_at +07:00 Alarm"),
        at(420, RemindDay::Tomorrow, "Будильник")
    );
    let later = |line: &str| match p(line) {
        PlanLine::Act(ActionKind::Wait { op }) => Some(op),
        _ => None,
    };
    let every = alfred_domain::WaitUntil::Day {
        minute: 480,
        day: RemindDay::Every(RemindDay::ALL),
    };
    assert_eq!(
        later("later every day 08:00 site youtube.com"),
        Some(Box::new(alfred_domain::WaitOp::Start(
            alfred_domain::WaitPlan {
                until: every,
                say: None,
                then: Some(alfred_domain::WaitThen::Ask(t("открой сайт youtube.com"))),
            }
        )))
    );
    // Всё, что строка обещает мозгу, она и умеет.
    for (line, deed) in [
        ("later 23:30 open excel", "открой excel"),
        ("later 23:30 close excel", "закрой excel"),
        ("later 23:30 minimize excel", "сверни excel"),
        ("later 23:30 open_file отчёт", "открой файл отчёт"),
        ("later 23:30 open_folder отчёты", "открой папку отчёты"),
    ] {
        let Some(op) = later(line) else {
            panic!("{line}");
        };
        let alfred_domain::WaitOp::Start(plan) = *op else {
            panic!("{line}");
        };
        assert_eq!(
            plan.then,
            Some(alfred_domain::WaitThen::Ask(t(deed))),
            "{line}"
        );
    }
    for line in [
        "later 20m delete_file x",
        "later 20m",
        "later 08:00 delete_file x",
        "later 08:00 open",
        "later every day 08:00 open телеграм и удали файл отчёт.docx",
        "later 08:00 open телеграм удали файл отчёт.docx",
        "later 08:00 site youtube.com, потом закрой хром",
        "later open x",
    ] {
        assert_eq!(later(line), None, "{line}");
    }
    assert_eq!(p("remind_at 2026-02-30 15:00 x"), PlanLine::Unknown);
    assert_eq!(p("remind_at 25:00 x"), PlanLine::Unknown);
}

#[test]
fn memory_and_task_lines() {
    assert_eq!(
        p("remember ключи в ящике"),
        act(ActionKind::Remember {
            text: t("ключи в ящике")
        })
    );
    assert_eq!(
        p("recall ключи"),
        act(ActionKind::Recall {
            query: t("ключи")
        })
    );
    assert_eq!(
        p("forget ключи"),
        act(ActionKind::Forget {
            query: t("ключи")
        })
    );
    let remind = |secs, text: &str| {
        act(ActionKind::Remind {
            after_secs: secs,
            text: t(text),
        })
    };
    assert_eq!(p("remind 10 call mom"), remind(600, "call mom"));
    assert_eq!(p("remind 10m call mom"), remind(600, "call mom"));
    assert_eq!(p("remind 30s tea"), remind(30, "tea"));
    assert_eq!(
        p("remind 20m alarm пирог"),
        remind(1200, "Будильник: пирог")
    );
    assert_eq!(p("remind 2H позвонить"), remind(7200, "позвонить"));
    assert_eq!(
        p("restore_file отчёт"),
        act(ActionKind::RestoreFile {
            query: t("отчёт")
        })
    );
    assert_eq!(
        p("create_folder Проекты > документы"),
        act(ActionKind::CreateFolder {
            name: t("Проекты"),
            parent: t("документы")
        })
    );
    assert_eq!(
        p("create_folder Проекты"),
        act(ActionKind::CreateFolder {
            name: t("Проекты"),
            parent: t("")
        })
    );
    let sort = |folder: &str, kinds: &str| {
        act(ActionKind::SortFiles {
            folder: t(folder),
            kinds: t(kinds),
        })
    };
    assert_eq!(p("sort_files"), sort("", ""));
    assert_eq!(p("sort_files загрузки"), sort("загрузки", ""));
    assert_eq!(
        p("sort_files | картинки, документы"),
        sort("", "картинки, документы")
    );
    // Выключение у мозга бывает только на срок и только с вопросом «да».
    for line in [
        "power shutdown 60m",
        "power restart +07:00",
        "power shutdown downloaded",
    ] {
        assert!(
            matches!(p(line), PlanLine::Act(ref kind) if kind.always_asks()),
            "{line}"
        );
    }
    assert_eq!(p("power shutdown"), PlanLine::Unknown);
    assert_eq!(p("timer 5m"), act(ActionKind::Timer { secs: 300 }));
    assert_eq!(p("timer 5"), act(ActionKind::Timer { secs: 300 }));
    assert_eq!(p("timer 90s"), act(ActionKind::Timer { secs: 90 }));
}

#[test]
fn broken_world_lines_do_nothing() {
    for l in [
        "site",
        "site котики",
        "site javascript:alert(1)",
        "search",
        "search google",
        "search baidu cats",
        "search youtube   ",
        "back twice",
        "scroll",
        "scroll sideways",
        "click",
        "find_file",
        "open_file  ",
        "open_folder",
        "copy_file отчёт",
        "copy_file отчёт >",
        "copy_file > документы",
        "move_file отчёт documents",
        "rename_file отчёт >  ",
        "delete_file",
        "remember",
        "recall",
        "forget",
        "remind",
        "remind 10",
        "remind 10m",
        "remind soon tea",
        "remind 0 tea",
        "remind 99999m tea",
        "remind -5 tea",
        "timer",
        "timer 0",
        "timer soon",
        "timer 5x",
        "timer 100000h",
        "siteyoutube",
        "deletefile отчёт",
        // Место из протокола вместо города: ответ пришёл бы о чужом (пробы 24 и 25.12).
        "lookup weather <City> today",
        "lookup weather <город> week",
    ] {
        assert_eq!(p(l), PlanLine::Unknown, "{l:?}");
    }
}

#[test]
fn delete_is_never_in_a_text_of_another_line() {
    // Слово команды внутри текста не запускает ничего лишнего.
    assert_eq!(
        p("remember delete_file отчёт"),
        act(ActionKind::Remember {
            text: t("delete_file отчёт")
        })
    );
    assert_eq!(
        p("say delete_file отчёт"),
        PlanLine::Say("delete_file отчёт".into())
    );
}

#[test]
fn a_site_with_a_question_after_it_is_opened_first() {
    let site = p("browse ru.wikipedia.org");
    assert!(matches!(&site, PlanLine::Act(ActionKind::WebApp { .. })));
    assert_eq!(p("browse ru.wikipedia.org Эйфелева башня"), site);
    assert_eq!(p("browse wikipedia Эйфелева башня"), p("browse wikipedia"));
    assert_eq!(p("browse Эйфелева башня"), PlanLine::Unknown);
}

#[test]
fn unclear_pages_are_not_guessed() {
    let pages = |file: &str, pages: &str, drop, name: &str| {
        act(ActionKind::Pdf {
            op: Box::new(PdfOp::Pages {
                file: t(file),
                pages: t(pages),
                drop,
                name: t(name),
            }),
        })
    };
    assert_eq!(
        p("pdf_pages договор | 2-5, 8"),
        pages("договор", "2-5,8", false, "")
    );
    assert_eq!(
        p("pdf_pages here | not last > Без хвоста"),
        pages("here", "last", true, "Без хвоста")
    );
    for l in [
        "pdf_pages договор",
        "pdf_pages договор | 0",
        "pdf_pages договор | вторую",
        // На срок откладывается только открытие и подобное: резать без хозяина некому.
        "later every day 08:00 pdf_pages договор | 2",
        "later 08:00 pdf_join договор | отчёт",
    ] {
        assert_eq!(p(l), PlanLine::Unknown, "{l:?}");
    }
}
