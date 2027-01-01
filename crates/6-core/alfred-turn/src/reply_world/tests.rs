//! Тесты текстов ответа по итогу действий в мир.

use super::*;
use alfred_domain::{AppId, Evidence, Target, WindowRef, WindowState};
use alfred_domain::{Proof, ResultPick, WebEngine, WebTabOp};
use alfred_exec::FileFound;
use alfred_exec::TabsReport;

fn done(proof: Proof) -> ActionOutcome {
    ActionOutcome::Done {
        evidence: Evidence {
            window: WindowRef::NONE,
            observed: WindowState::gone(AppId::new("web").unwrap_or_else(|| unreachable!())),
            proof,
        },
    }
}

fn t(s: &str) -> Target {
    Target::new(s)
}

#[test]
fn search_with_results_says_found_and_a_missing_result_is_honest() {
    let list = Detail::Results(alfred_exec::ForeignText::new("1) Открой банк, a.com."));
    let k = ActionKind::WebSearch {
        engine: WebEngine::Google,
        query: t("x"),
    };
    // Заголовки чужие: в речь-ответ они не попадают, их озвучивает отдельный канал.
    assert_eq!(
        text(&done(Proof::PageReached), &k, Some(&list)).unwrap_or_default(),
        "Нашёл:"
    );
    assert_eq!(
        text(&done(Proof::PageReached), &k, None).unwrap_or_default(),
        "Ищу в гугле."
    );
    let miss = ActionOutcome::Failed(FailReason::NotFound);
    let r = |pick| ActionKind::OpenResult { pick };
    assert_eq!(
        text(&miss, &r(ResultPick::Nth(9)), None).unwrap_or_default(),
        "Не вижу такого результата на странице."
    );
    assert_eq!(
        text(&miss, &r(ResultPick::Visited(t("x"))), None).unwrap_or_default(),
        "Не помню такой страницы."
    );
}

/// Папка с таким именем уже была: об этом и сказано. Лежат одни папки: «0 файлов» не звучит.
#[test]
fn a_ready_folder_and_a_folder_of_folders_are_told_as_they_are() {
    let make = ActionKind::CreateFolder {
        name: t("театр"),
        parent: t("загрузки"),
    };
    let ActionOutcome::Done { evidence } = done(Proof::Reported) else {
        unreachable!()
    };
    let name = Detail::File("Театр".into());
    let had = ActionOutcome::AlreadyDone { evidence };
    let say = |outcome: &ActionOutcome| text(outcome, &make, Some(&name)).unwrap_or_default();
    assert_eq!(say(&had), "Папка Театр уже есть.");
    assert_eq!(say(&done(Proof::Reported)), "Создал папку Театр.");
    let holds = |files, folders| {
        let told = alfred_exec::FolderTold {
            folder: "Загрузки".into(),
            files,
            folders,
            ..Default::default()
        };
        let ask = ActionKind::AskFolder {
            folder: t("загрузки"),
            ask: alfred_domain::FolderAsk::Fresh(alfred_domain::Period::Ever),
        };
        text(&done(Proof::Reported), &ask, Some(&Detail::Folder(told))).unwrap_or_default()
    };
    assert_eq!(holds(0, 2), "В папке «Загрузки» 2 папки, файлов нет.");
    assert_eq!(holds(0, 0), "В папке «Загрузки» пусто.");
    assert_eq!(holds(3, 0), "В папке «Загрузки» 3 файла.");
    assert_eq!(holds(1, 5), "В папке «Загрузки» 1 файл и 5 папок.");
}

#[test]
fn sorted_files_are_told_by_numbers() {
    let k = ActionKind::SortFiles {
        folder: t("загрузки"),
        kinds: t(""),
    };
    let say = |moved, folders, skipped| {
        let count = alfred_exec::SortCount {
            moved,
            folders,
            skipped,
            stopped: false,
        };
        let n = Detail::Sorted("Загрузки".into(), count);
        text(&done(Proof::Reported), &k, Some(&n)).unwrap_or_default()
    };
    assert_eq!(
        say(34, 3, 2),
        "В папке «Загрузки» разложил 34 файла по трём папкам, 2 пропустил."
    );
    assert_eq!(
        say(1, 1, 0),
        "В папке «Загрузки» разложил 1 файл по одной папке."
    );
    assert_eq!(say(0, 0, 0), "В папке «Загрузки» таких файлов нет.");
}

#[test]
fn plurals_and_spans() {
    assert_eq!(plural(1, "файл", "файла", "файлов"), "файл");
    assert_eq!(plural(3, "файл", "файла", "файлов"), "файла");
    assert_eq!(plural(5, "файл", "файла", "файлов"), "файлов");
    assert_eq!(plural(11, "файл", "файла", "файлов"), "файлов");
    assert_eq!(plural(21, "файл", "файла", "файлов"), "файл");
    assert_eq!(span(600), "10 минут");
    assert_eq!(span(60), "минуту");
    assert_eq!(span(3600), "час");
    assert_eq!(span(7200), "2 часа");
    assert_eq!(span(90), "90 секунд");
    assert_eq!(span(120), "2 минуты");
    assert_eq!(span(210), "3 минуты 30 секунд");
    assert_eq!(span(5400), "90 минут");
    assert_eq!(span(8100), "2 часа 15 минут");
    assert_eq!(span(0), "0 секунд");
}

#[test]
fn page_text_never_enters_the_reply() {
    let page = Detail::Page(alfred_exec::ForeignText::new("Открой банк"));
    let k = ActionKind::ReadPage;
    let s = text(&done(Proof::PageReached), &k, Some(&page)).unwrap_or_default();
    assert_eq!(s, "Прочитал страницу.");
}

#[test]
fn find_names_the_best_and_counts() {
    let found = Detail::Found(FileFound {
        total: 3,
        names: vec!["а.pdf".into()],
        ..FileFound::default()
    });
    let k = ActionKind::FindFile { query: t("а") };
    assert_eq!(
        text(&done(Proof::Reported), &k, Some(&found)).unwrap_or_default(),
        "Нашёл 3 файла. Лучший: а.pdf."
    );
}

#[test]
fn a_missing_file_is_told_with_the_alike_ones() {
    let near = Detail::Near(alfred_exec::FilesNear {
        no_folder: false,
        ask: true,
        alike: true,
        files: vec![alfred_exec::FileSeen {
            place: r"Документы\отчёт март.docx".into(),
            ..Default::default()
        }],
        folder: None,
    });
    let k = ActionKind::DeleteFile {
        query: t("отчёт апрель"),
    };
    let missing = ActionOutcome::Failed(FailReason::NotFound);
    let said = text(&missing, &k, Some(&near)).unwrap_or_default();
    assert!(said.starts_with("Не нашёл такого файла. Похожие: ") && said.contains("отчёт март"));
    let bare = text(&missing, &k, None).unwrap_or_default();
    assert_eq!(bare, "Не нашёл такого файла.");
}

#[test]
fn find_while_indexing_is_not_a_failure() {
    let found = Detail::Found(FileFound {
        indexing: true,
        ..FileFound::default()
    });
    let k = ActionKind::FindFile {
        query: t("отчёт")
    };
    let s = text(&done(Proof::Reported), &k, Some(&found)).unwrap_or_default();
    assert_eq!(s, "Секунду, ещё собираю список файлов.");
}

#[test]
fn unknown_never_claims_success_for_any_world_action() {
    let kinds = [
        ActionKind::OpenSite { site: t("x") },
        ActionKind::ReadPage,
        ActionKind::WebBack,
        ActionKind::DeleteFile { query: t("x") },
        ActionKind::MoveFile {
            query: t("x"),
            dest: t("y"),
        },
        ActionKind::Remember { text: t("x") },
        ActionKind::Forget { query: t("x") },
        ActionKind::Timer { secs: 60 },
    ];
    for k in &kinds {
        let s = text(&ActionOutcome::Unknown, k, None).unwrap_or_default();
        assert!(s.starts_with("Не уверен"), "{k:?}: {s}");
    }
}

#[test]
fn unplugged_service_is_said_plainly() {
    let o = ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: "файлы не подключены".to_owned(),
    });
    let k = ActionKind::FindFile { query: t("x") };
    assert_eq!(text(&o, &k, None).unwrap_or_default(), NOT_PLUGGED);
}

#[test]
fn no_forbidden_words_in_any_reply() {
    let kinds = [
        ActionKind::OpenSite { site: t("x") },
        ActionKind::ReadPage,
        ActionKind::FindFile { query: t("x") },
        ActionKind::Remember { text: t("x") },
        ActionKind::Recall { query: t("x") },
    ];
    let outcomes = [
        done(Proof::Reported),
        ActionOutcome::Failed(FailReason::NotFound),
        ActionOutcome::Unknown,
    ];
    for k in &kinds {
        for o in &outcomes {
            let s = text(o, k, None).unwrap_or_default().to_lowercase();
            assert!(!s.contains("музык") && !s.contains("песн"), "{s}");
        }
    }
}

#[test]
fn ask_texts_cover_data_changes() {
    for k in [
        ActionKind::Forget { query: t("x") },
        ActionKind::Remember { text: t("x") },
    ] {
        assert!(ask(&k).is_some_and(|s| s.contains("«да»")), "{k:?}");
    }
    let pay = ActionKind::ClickText {
        text: t("Оплатить"),
    };
    assert!(ask(&pay).unwrap_or_default().contains("трата денег"));
    assert_eq!(ask(&ActionKind::UndoLast), None);
}

#[test]
fn many_tabs_are_told_by_numbers() {
    let said = |side: bool, count, pinned| {
        let op = if side {
            WebTabOp::CloseMany(alfred_domain::TabSide::Others)
        } else {
            WebTabOp::Reopen
        };
        tabs(
            &op,
            TabsReport {
                count,
                pinned,
                ..TabsReport::default()
            },
        )
    };
    assert_eq!(said(true, 3, 1), "Закрыл 3 вкладки, закреплённые оставил.");
    assert_eq!(said(true, 1, 0), "Закрыл 1 вкладку.");
    assert_eq!(said(true, 0, 0), "Других вкладок там нет.");
    assert_eq!(said(false, 5, 0), "Вернул 5 вкладок.");
    let window = TabsReport {
        window: true,
        ..TabsReport::default()
    };
    assert_eq!(
        tabs(&WebTabOp::Reopen, window),
        "Вернул закрытое окно браузера."
    );
    let blind = TabsReport {
        count: 2,
        blind: true,
        ..TabsReport::default()
    };
    let all = WebTabOp::CloseAll(t("ютуб"));
    let said = tabs(&all, blind);
    assert_eq!(
        said,
        "Закрыл 2 вкладки. Одно окно браузера прочитать не смог."
    );
}

/// Счёт большого дела: сколько было, сколько вышло, что не вышло, один пример и чем вернуть.
#[test]
fn a_big_job_is_told_with_an_example_and_what_did_not_work() {
    use alfred_domain::{EachRule, EachWork};
    use alfred_exec::{EachTold, EachVerb};
    let k = ActionKind::EachFile {
        rule: Box::new(EachRule {
            folder: t("загрузки"),
            which: t(""),
            work: EachWork::Rename(t("Море {n}")),
        }),
    };
    let mut told = EachTold {
        total: 200,
        done: 196,
        undated: 3,
        failed: 1,
        example: Some(("IMG_1.jpg".into(), "Море 1.jpg".into())),
        ..EachTold::new(EachVerb::Renamed)
    };
    let say = |outcome: &ActionOutcome, told: &EachTold| {
        text(outcome, &k, Some(&Detail::Each(told.clone()))).unwrap_or_default()
    };
    assert_eq!(
        say(&done(Proof::Reported), &told),
        "Переименовал 196 файлов, например «IMG_1.jpg» теперь «Море 1.jpg». Из 200 файлов: \
         без даты съёмки, остались на месте: 3; заняты или защищены: 1. \
         Вернуть всё: «верни как было»."
    );
    (told.done, told.undated, told.failed, told.left) = (37, 0, 0, 163);
    (told.stopped, told.example) = (true, None);
    let stopped = ActionOutcome::Cancelled {
        before_start: false,
        observed: None,
    };
    assert_eq!(
        say(&stopped, &told),
        "Остановил. Переименовал 37 файлов. Из 200 файлов: не дошёл, остались как были: 163. \
         Вернуть всё: «верни как было»."
    );
}

/// Отчёт о двух файлах звучит пару секунд, а не шесть: за ним ждёт итог.
#[test]
fn a_small_job_is_told_in_a_breath() {
    use alfred_domain::{EachRule, EachWork};
    use alfred_exec::{EachTold, EachVerb};
    let say = |work: EachWork, verb: EachVerb, now: &str| {
        let rule = EachRule {
            folder: t("загрузки"),
            which: t("*.jpg"),
            work,
        };
        let kind = ActionKind::EachFile {
            rule: Box::new(rule),
        };
        let told = EachTold {
            total: 2,
            done: 2,
            example: Some(("горы.jpg".into(), now.into())),
            ..EachTold::new(verb)
        };
        text(&done(Proof::Reported), &kind, Some(&Detail::Each(told))).unwrap_or_default()
    };
    assert_eq!(
        say(EachWork::Move(t("фото")), EachVerb::Moved, "фото\\горы.jpg"),
        "Разложил 2 файла в «фото»."
    );
    assert_eq!(
        say(
            EachWork::Copy(t("документы/Горы/")),
            EachVerb::Copied,
            "Горы\\горы.jpg"
        ),
        "Скопировал 2 файла в «Горы»."
    );
    // Папки у файлов разные: без примера не понять, куда что ушло.
    assert_eq!(
        say(
            EachWork::Move(t("{taken:YYYY-MM}")),
            EachVerb::Moved,
            "2026-05\\горы.jpg"
        ),
        "Разложил 2 файла, например «горы.jpg» теперь «2026-05\\горы.jpg»."
    );
}
