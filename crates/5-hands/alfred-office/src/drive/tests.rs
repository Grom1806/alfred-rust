//! Поддельная объектная модель: объект — путь, по которому до него дошли; всё записывается.

use std::cell::RefCell;

use super::*;

#[derive(Default)]
struct Fake {
    log: RefCell<Vec<String>>,
    /// Что прочитается по имени члена.
    reads: Vec<(&'static str, Val<String>)>,
    /// Член, запись которого программа отвергает.
    refuses: Option<&'static str>,
}

impl Fake {
    fn note(&self, line: String) {
        self.log.borrow_mut().push(line);
    }
}

impl Com for Fake {
    type Obj = String;

    fn aside(&self, window: i32) {
        self.note(format!("aside {window}"));
    }

    fn attach(&self, prog_id: &str) -> Result<String, ComError> {
        Ok(prog_id.split('.').next().unwrap().to_owned())
    }

    fn create(&self, prog_id: &str) -> Result<String, ComError> {
        self.attach(prog_id)
    }

    fn call(
        &self,
        obj: &String,
        name: &str,
        args: &[Val<String>],
    ) -> Result<Val<String>, ComError> {
        self.note(format!("{obj}.{name}"));
        if let Some((_, value)) = self.reads.iter().find(|(n, _)| *n == name) {
            return Ok(value.clone());
        }
        Ok(match name {
            "Count" | "StoryType" | "Type" => Val::Int(1),
            "End" => Val::Int(500),
            "Information" => Val::Bool(false),
            "SlideWidth" => Val::Num(960.0),
            "SlideHeight" => Val::Num(540.0),
            "Name" => Val::Str("Лист1".to_owned()),
            _ => Val::Obj(match args.first() {
                Some(Val::Str(a)) => format!("{obj}.{name}({a})"),
                _ => format!("{obj}.{name}"),
            }),
        })
    }

    fn put(
        &self,
        obj: &String,
        name: &str,
        _args: &[Val<String>],
        value: Val<String>,
    ) -> Result<(), ComError> {
        if self.refuses == Some(name) {
            return Err(ComError::Failed(format!("{name}: отказ")));
        }
        self.note(format!("{obj}.{name}={value:?}"));
        Ok(())
    }
}

fn run(app: App, options: Options) -> (Report, Vec<String>) {
    let fake = Fake::default();
    let spec = crate::sample(app).unwrap();
    let _one = super::alone();
    let report = run_job(&fake, app, &spec, options, &|| false, &|| {}).unwrap();
    (report, fake.log.into_inner())
}

/// Члены, вызов которых мог бы навредить документам хозяина.
fn dangerous(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|l| {
            let last = l.split('=').next().unwrap().rsplit('.').next().unwrap();
            let chart_data = last == "Close" && l.contains("ChartData.Workbook");
            !chart_data && FORBIDDEN.contains(&last)
        })
        .collect()
}

fn quick() -> Options {
    Options {
        pause: std::time::Duration::ZERO,
        ..Options::default()
    }
}

#[test]
fn samples_build_real_objects_and_never_save_or_close() {
    for app in [App::PowerPoint, App::Word, App::Excel] {
        let (report, log) = run(app, quick());
        assert!(report.failed.is_empty(), "{app:?}: {:?}", report.failed);
        assert_eq!(report.done, crate::sample(app).unwrap().ops.len());
        assert!(dangerous(&log).is_empty(), "{:?}", dangerous(&log));
    }
    let (_, log) = run(App::PowerPoint, quick());
    let has = |part: &str| log.iter().any(|l| l.contains(part));
    assert!(has("Slides.Add") && has("Shapes.AddShape") && has("Shapes.AddChart2"));
}

#[test]
fn owner_document_is_extended_not_overwritten() {
    // Новая таблица идёт в новую книгу: открытая книга хозяина не меняется.
    let discard = Options {
        discard: true,
        ..quick()
    };
    let (_, log) = run(App::Excel, quick());
    assert!(log.iter().any(|l| l.ends_with("Workbooks.Add")));
    assert!(!log.iter().any(|l| l.ends_with("Worksheets.Add")));
    assert_eq!(dangerous(&log), [] as [&std::string::String; 0]);
    // Непустой документ Word: ни стилей, ни полей.
    let (_, log) = run(App::Word, quick());
    assert!(
        !log.iter()
            .any(|l| l.contains(".Styles") || l.contains("PageSetup"))
    );
    // Созданный нами документ выбрасывается без сохранения.
    let new = Options {
        new_document: true,
        ..discard
    };
    let (_, log) = run(App::Word, new);
    assert_eq!(
        log.last().map(String::as_str),
        Some("Word.Documents.Add.Close")
    );
}

#[test]
fn forbidden_members_are_refused_and_cancel_stops() {
    let _one = super::alone();
    let fake = Fake::default();
    let s = Session { com: &fake };
    let obj = "Word".to_owned();
    for name in ["Save", "saveas2", "Run", "Quit"] {
        assert!(s.call(&obj, name, &[]).is_err(), "{name}");
    }
    assert!(fake.log.borrow().is_empty());
    let spec = crate::sample(App::PowerPoint).unwrap();
    let report = run_job(&fake, App::PowerPoint, &spec, quick(), &|| true, &|| {}).unwrap();
    assert!(report.stopped && report.done == 0);
    assert_eq!(literal("=cmd|x!A1"), "'=cmd|x!A1");
    assert_eq!(rgb("#112233"), 0x0033_2211);
}

#[test]
fn a_plain_table_goes_to_the_cursor_inside_one_undo_record() {
    let _one = super::alone();
    let fake = Fake::default();
    let spec = crate::quick(App::Word, "вставь таблицу 3 на 4").unwrap();
    let options = Options {
        in_place: true,
        ..quick()
    };
    let report = run_job(&fake, App::Word, &spec, options, &|| false, &|| {}).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let log = fake.log.into_inner();
    let at = |part: &str| log.iter().position(|l| l.contains(part));
    let record = at("StartCustomRecord").unwrap();
    assert!(record < at("Selection.Range.Collapse").unwrap(), "{log:?}");
    assert!(record < at("Tables.Add").unwrap() && at("Tables.Add") < at("EndCustomRecord"));
    // Ни нового абзаца в конце, ни непрошеной шапки.
    assert!(
        at("InsertParagraphAfter").is_none() && at("HeadingFormat").is_none(),
        "{log:?}"
    );
}

#[test]
fn word_paragraph_look_and_page_numbers_only_where_allowed() {
    let _one = super::alone();
    let reply = r##"{"name":"Письмо","ops":[
{"op":"page_numbers"},
{"op":"paragraph","text":"Уважаемые коллеги","bold":true,"italic":true,"size":14,"color":"#112233","justify":true}]}"##;
    let spec = crate::parse_reply(App::Word, reply).unwrap();
    let go = |options: Options| {
        let fake = Fake::default();
        run_job(&fake, App::Word, &spec, options, &|| false, &|| {}).unwrap();
        fake.log.into_inner()
    };
    // Документ хозяина (непустой): колонтитулы не трогаем, абзац оформляем.
    let log = go(quick());
    assert!(!log.iter().any(|l| l.contains("PageNumbers")));
    assert!(log.iter().any(|l| l.contains("Font.Bold=")));
    // Новый документ: номера страниц ставятся.
    let log = go(Options {
        new_document: true,
        ..quick()
    });
    assert!(
        log.iter()
            .any(|l| l.contains("Footers") && l.contains("PageNumbers.Count"))
    );
    let bad = reply.replace("#112233", "red");
    assert!(crate::parse_reply(App::Word, &bad).is_err());
}

/// Беды из живого прогона: ячейка отвергает перенос строк, заголовок чёрный на тёмном фоне.
#[test]
fn a_dark_slide_keeps_table_text_and_readable_titles() {
    let _one = super::alone();
    let fake = Fake {
        // Чёрный текст темы, записанный текст читается обратно.
        reads: vec![("RGB", Val::Int(0)), ("Text", Val::Str("есть".to_owned()))],
        refuses: Some("WordWrap"),
        ..Fake::default()
    };
    let spec = crate::parse_reply(
        App::PowerPoint,
        r##"{"name":"т","ops":[
{"op":"add_slide","layout":"title_only","title":"Планеты"},
{"op":"set_background","color":"#0B1026"},
{"op":"table","x":48,"y":130,"w":860,"h":300,"data":[["Планета","Тип"],["Марс","земная"]]}]}"##,
    )
    .unwrap();
    let report = run_job(&fake, App::PowerPoint, &spec, quick(), &|| false, &|| {}).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let log = fake.log.into_inner();
    assert!(
        log.iter().any(|l| l.contains("Text=Str(\"земная\")")),
        "{log:?}"
    );
    // Заголовок перекрашен в белый.
    assert!(
        log.iter()
            .any(|l| l.contains("Placeholders") && l.ends_with("Color.RGB=Int(16777215)")),
        "{log:?}"
    );
    assert!(report.fixed >= 1);
}

/// Уже открытая программа: переносится только окно нашего нового документа.
#[test]
fn only_the_window_of_the_new_document_is_moved() {
    let _one = super::alone();
    let fake = Fake {
        reads: vec![("Hwnd", Val::Int(7))],
        ..Fake::default()
    };
    let options = Options {
        new_document: true,
        ..quick()
    };
    let spec = crate::sample(App::PowerPoint).unwrap();
    run_job(&fake, App::PowerPoint, &spec, options, &|| false, &|| {}).unwrap();
    let log = fake.log.into_inner();
    let hwnd: Vec<_> = log.iter().filter(|l| l.ends_with(".Hwnd")).collect();
    assert_eq!(
        hwnd,
        ["PowerPoint.Presentations.Add.Windows.Item.Hwnd"],
        "{log:?}"
    );
    assert_eq!(log.iter().filter(|l| *l == "aside 7").count(), 1);
}

#[test]
fn owner_document_styles_change_only_on_direct_request() {
    let (_, log) = run(App::Word, quick());
    assert!(!log.iter().any(|l| l.contains(".Styles")));
    let asked = Options {
        change_owner: true,
        ..quick()
    };
    let (_, log) = run(App::Word, asked);
    assert!(log.iter().any(|l| l.contains(".Styles")));
    assert!(log.iter().any(|l| l.contains("PageSetup")));
    assert_eq!(dangerous(&log), [] as [&std::string::String; 0]);
}

/// Дело открыло «закупка.xlsx»: без неё не заводится пустая книга, а в чужую ничего не пишется.
#[test]
fn an_edit_of_the_opened_file_never_lands_in_another_book() {
    let spec = crate::parse_reply(
        App::Excel,
        r#"{"name":"t","ops":[{"op":"on_sheet"},{"op":"range","at":"B3","values":[["18"]]}]}"#,
    )
    .unwrap();
    let ask = |count: i32, name: &str| {
        let fake = Fake {
            reads: vec![
                ("Count", Val::Int(count)),
                ("Name", Val::Str(name.to_owned())),
            ],
            ..Fake::default()
        };
        let options = Options {
            file: Some(crate::ThisFile::of("закупка.xlsx")),
            ..quick()
        };
        let _one = super::alone();
        let report = run_job(&fake, App::Excel, &spec, options, &|| false, &|| {}).unwrap();
        (report, fake.log.into_inner())
    };
    for (count, name) in [(0, "закупка.xlsx"), (1, "Книга1"), (2, "смета.xlsx")] {
        let (report, log) = ask(count, name);
        assert_eq!(report.done, 0, "{name}");
        assert_eq!(report.failed[0].1, crate::NOT_THAT_FILE);
        let wrote = |l: &String| l.ends_with(".Add") || l.contains('=');
        let wrote: Vec<_> = log.iter().filter(|l| wrote(l)).collect();
        assert!(
            wrote
                .iter()
                .all(|l| l.contains(".Visible=") || l.contains(".UserControl=")),
            "{wrote:?}"
        );
    }
    let (report, _) = ask(1, "Закупка");
    assert_ne!(
        report.failed.first().map(|f| f.1.as_str()),
        Some(crate::NOT_THAT_FILE)
    );
}

/// Две «сметы» из разных папок: пока новая грузится, впереди стоит старая.
#[test]
fn a_namesake_from_another_folder_is_not_the_opened_file() {
    let finds = |full: Option<&str>, opened: &str| {
        let mut reads = vec![("Name", Val::Str("Смета.docx".to_owned()))];
        reads.extend(full.map(|full| ("FullName", Val::Str(full.to_owned()))));
        let fake = Fake {
            reads,
            ..Fake::default()
        };
        crate::shows(&fake, App::Word, crate::ThisFile::of(opened))
    };
    let opened = r"C:\Работа\2026\смета.docx";
    let shows = |full: &str| finds(Some(full), opened);
    assert!(shows(r"c:\работа\2026\Смета.docx"));
    assert!(!shows(r"C:\Работа\2025\Смета.docx"));
    // Файл из `OneDrive` программа зовёт адресом в сети: остаётся имя.
    assert!(shows("https://d.docs.live.net/1/Работа/Смета.docx"));
    // Занятая программа пути не назвала: впереди может стоять и старая.
    assert!(!finds(None, opened));
    let share = r"\\?\UNC\сервер\дом\смета.docx";
    assert!(finds(Some(r"\\сервер\дом\Смета.docx"), share));
}
