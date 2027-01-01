//! «Сохрани как PDF», «сохрани копию в папку»: новый файл с открытого документа. Сам документ не
//! меняется, готовый файл не затирается, и успехом считается только файл, который появился на диске.
//!
//! `"save":"pdf","file":"Отчёт","folder":"desktop"`: одним ответом или рядом с правками.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::com::{Com, Val};
use crate::drive::excel_backup::{copy_extension, job_sheets};
use crate::drive::sheet_map::place;
use crate::drive::{Res, Session, find_book};
use crate::ops::App;

mod itself;
pub use itself::{save_itself, wants_save};

/// Каким файлом сохранить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveAs {
    /// PDF.
    Pdf,
    /// Копия в формате самой программы: другое имя или другая папка.
    Copy,
}

/// О чём просили. Без `Debug`: имена сюда приходят от хозяина и в журнал не идут.
#[derive(Clone, PartialEq, Eq)]
pub struct SaveRequest {
    /// Чем сохранить.
    pub kind: SaveAs,
    /// Рядом с копией нужен и PDF.
    pub pdf_too: bool,
    /// Имя, если хозяин его назвал.
    pub file: Option<String>,
    /// Папка, если он её назвал: `desktop`, `documents`, `downloads` или своя.
    pub folder: Option<String>,
    /// Как мозг назвал сделанный документ: имя файлу, если документ ещё нигде не лежит, а хозяин
    /// имени не сказал. «Книга1» ему ничего не говорит.
    pub title: Option<String>,
}

/// Просьба сохранить в ответе мозга, одна или рядом с правками.
#[must_use]
pub fn save_request(reply: &str) -> Option<SaveRequest> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |name: &str| {
        let text = value.get(name)?.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    // «no» и прочее, чего не просили писать, файла не создаёт.
    let (kind, pdf_too) = match text("save")?.to_lowercase().as_str() {
        "pdf" => (SaveAs::Pdf, false),
        "copy" | "docx" | "xlsx" | "pptx" => (SaveAs::Copy, false),
        "both" => (SaveAs::Copy, true),
        _ => return None,
    };
    Some(SaveRequest {
        kind,
        pdf_too,
        file: text("file"),
        folder: text("folder"),
        title: ["ops", "slides"]
            .iter()
            .any(|made| value.get(made).is_some())
            .then(|| text("name"))
            .flatten(),
    })
}

/// Поля просьбы сохранить: операциями они не разбираются.
pub(crate) const SAVE_FIELDS: [&str; 3] = ["save", "file", "folder"];

/// Тот же ответ без просьбы сохранить: файл не вышел, и сохранять ещё предстоит.
#[must_use]
pub fn without_save(reply: &str) -> String {
    let json = reply
        .find('{')
        .zip(reply.rfind('}'))
        .and_then(|(from, to)| reply.get(from..=to));
    let value = json.and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok());
    let Some(serde_json::Value::Object(mut fields)) = value else {
        return reply.to_owned();
    };
    for name in SAVE_FIELDS {
        fields.remove(name);
    }
    serde_json::Value::Object(fields).to_string()
}

fn words(phrase: &str) -> Vec<String> {
    let low = phrase.to_lowercase();
    let words = low.split(|c: char| !c.is_alphanumeric());
    words.filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// Во фразе есть слово о сохранении: выученная правка без мозга его бы не исполнила.
#[must_use]
pub fn speaks_of_saving(phrase: &str) -> bool {
    const STEMS: [&str; 7] = [
        "сохран",
        "экспорт",
        "pdf",
        "пдф",
        "save",
        "saving",
        "export",
    ];
    let is_saving = |w: &String| STEMS.iter().any(|stem| w.starts_with(stem));
    words(phrase).iter().any(is_saving)
}

/// Просят положить документ в папку, под другое имя или копией: «и сохрани в папку Отчёты».
#[must_use]
pub fn wants_copy(phrase: &str) -> bool {
    const DO: [&str; 3] = ["сохрани", "сохраните", "save"];
    const WHERE: [&str; 11] = [
        "папк",
        "рабоч",
        "документы",
        "загрузк",
        "копи",
        "именем",
        "названием",
        "folder",
        "desktop",
        "copy",
        "name",
    ];
    let words = words(phrase);
    words.iter().enumerate().any(|(at, w)| {
        DO.contains(&w.as_str())
            && words[at + 1..]
                .iter()
                .take(5)
                .any(|w| WHERE.iter().any(|stem| w.starts_with(stem)))
    })
}

fn is_pdf(words: &[String], at: usize) -> bool {
    // «Сделай таблицу из PDF»: он источник, а не то, что сохранить.
    let source = at > 0 && matches!(words[at - 1].as_str(), "из" | "from");
    matches!(words[at].as_str(), "pdf" | "пдф") && !source
}

/// Рядом с копией назван и PDF: «сохрани в папку География и рядом положи пдф».
#[must_use]
pub fn wants_pdf_too(phrase: &str) -> bool {
    let words = words(phrase);
    let copy = words
        .iter()
        .position(|w| w.starts_with("сохран") || w == "save");
    let pdfs = (0..words.len()).filter(|&at| is_pdf(&words, at));
    // «Сохрани копию в пдф»: файл один, и он PDF.
    let beside = |at: usize| {
        let near = &words[at.saturating_sub(4)..at];
        near.iter().any(|w| {
            ["рядом", "также", "тоже", "ещё", "еще", "и", "and", "also"].contains(&w.as_str())
        })
    };
    copy.is_some_and(|copy| pdfs.into_iter().any(|at| at > copy && beside(at)))
}

/// Просят именно файл PDF: «сохрани PDF», «и сделай пдф», «save it as PDF».
#[must_use]
pub fn wants_pdf(phrase: &str) -> bool {
    const DO: [&str; 6] = ["сохран", "экспорт", "сдела", "save", "export", "make"];
    let words = words(phrase);
    (0..words.len()).any(|at| {
        is_pdf(&words, at)
            && words[at.saturating_sub(4)..at]
                .iter()
                .any(|w| DO.iter().any(|stem| w.starts_with(stem)))
    })
}

/// Документ последнего дела: сохраняется он, а не тот, куда хозяин успел перейти.
static WORKED: Mutex<Option<(App, String)>> = Mutex::new(None);

pub(crate) fn worked_on(app: App, name: Option<String>) {
    *WORKED.lock().unwrap_or_else(PoisonError::into_inner) = name.map(|name| (app, name));
}

/// С чего снимать файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Документ впереди; у Excel метка листа, чью карту видел мозг.
    Shown(Option<u64>),
    /// Документ, который Альфред только что правил.
    Edited(Option<u64>),
}

/// Новый файл на диске.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    /// Имя с расширением.
    pub name: String,
    /// Такое имя уже было занято, и к нему добавлена цифра.
    pub numbered: bool,
}

/// Расширение копии Word по `SaveFormat` документа: содержимое пишется в нём же.
fn word_extension(format: f64) -> Option<&'static str> {
    #[allow(clippy::cast_possible_truncation)]
    Some(match format as i32 {
        0 => "doc",
        6 => "rtf",
        12 | 16 | 24 => "docx",
        13 => "docm",
        14 => "dotx",
        15 => "dotm",
        23 => "odt",
        _ => return None,
    })
}

/// Свободное имя и занято ли само названное: «Склад.pdf», «Склад (2).pdf»…
fn free(folder: &Path, stem: &str, extension: &str) -> Option<(PathBuf, bool)> {
    (1..100).find_map(|n| {
        let name = if n == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem} ({n}).{extension}")
        };
        let path = folder.join(name);
        // Битая ссылка с этим именем тоже занимает его.
        std::fs::symlink_metadata(&path)
            .is_err()
            .then_some((path, n > 1))
    })
}

/// Имя файла от имени документа: без расширения и знаков, которых в файле не бывает.
fn stem(name: &str) -> String {
    let base = name.rsplit_once('.').map_or(name, |(base, extension)| {
        if (2..=5).contains(&extension.len()) {
            base
        } else {
            name
        }
    });
    clean(base)
}

/// Имя, которое назвал хозяин. «Отчёт 24.12» это не расширение «12».
fn named(name: &str) -> String {
    const KNOWN: [&str; 13] = [
        "pdf", "docx", "docm", "doc", "rtf", "odt", "xlsx", "xlsm", "xlsb", "xls", "pptx", "pptm",
        "ppt",
    ];
    clean(match name.rsplit_once('.') {
        Some((base, end)) if KNOWN.contains(&end.to_lowercase().as_str()) => base,
        _ => name,
    })
}

fn clean(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(80)
        .collect();
    let clean = clean.trim().trim_end_matches('.').to_owned();
    if clean.is_empty() {
        "Документ".to_owned()
    } else {
        clean
    }
}

/// Документ, с которого снимается файл. `None`: правленого среди открытых уже нет.
fn document<C: Com>(
    s: &Session<'_, C>,
    app: App,
    application: &C::Obj,
    source: Source,
) -> Res<Option<C::Obj>> {
    let (all, active) = match app {
        App::Excel => ("Workbooks", "ActiveWorkbook"),
        App::Word => ("Documents", "ActiveDocument"),
        App::PowerPoint => ("Presentations", "ActivePresentation"),
    };
    if matches!(source, Source::Shown(_)) {
        return s.obj(application, active, &[]).map(Some);
    }
    let worked = WORKED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(name) = worked.clone().filter(|w| w.0 == app).map(|w| w.1) else {
        return Ok(None);
    };
    drop(worked);
    Ok(find_book(s, &s.obj(application, all, &[])?, &name))
}

/// Что из книги идёт в PDF: лист, о котором речь, один новый лист этого дела или, если их
/// несколько, вся книга.
fn sheet<C: Com>(
    s: &Session<'_, C>,
    application: &C::Obj,
    book: &C::Obj,
    source: Source,
) -> Res<Option<C::Obj>> {
    let (Source::Shown(pin) | Source::Edited(pin)) = source;
    if matches!(source, Source::Edited(_))
        && let Ok(sheet) = job_sheets(s, book)
    {
        return Ok(Some(sheet));
    }
    // Листа, чью карту видел мозг, впереди нет: чужой не сохраняется.
    let sheet = s.obj(application, "ActiveSheet", &[])?;
    let front = s.obj(application, "ActiveWorkbook", &[])?;
    Ok((pin.is_some() && pin == place(s, &front, &sheet).ok()).then_some(sheet))
}

/// Копия документа Word. Если после неё он счёл сохранённым и сам документ, закрылся бы он без вопроса,
/// и правка пропала бы: несохранённый остаётся несохранённым.
fn copy_word<C: Com>(s: &Session<'_, C>, document: &C::Obj, path: &str) -> Res<()> {
    let unsaved = matches!(s.com.call(document, "Saved", &[])?, Val::Bool(false));
    let done = s.com.save_file_copy(document, path);
    if unsaved && !matches!(s.com.call(document, "Saved", &[]), Ok(Val::Bool(false))) {
        s.com.put(document, "Saved", &[], Val::Bool(false))?;
    }
    done
}

fn write<C: Com>(
    s: &Session<'_, C>,
    app: App,
    ask: &SaveRequest,
    folder: &Path,
    source: Source,
) -> Res<Result<SavedFile, &'static str>> {
    let Ok(application) = s.com.attach(app.prog_id()) else {
        return Ok(Err("программа не открыта, сохранять нечего"));
    };
    let Some(document) = document(s, app, &application, source)? else {
        return Ok(Err("того документа среди открытых уже нет"));
    };
    let new = || s.text(&document, "Path").is_ok_and(|path| path.is_empty());
    let title = ask.title.as_deref().filter(|_| ask.file.is_none() && new());
    let name = ask.file.as_deref().or(title).map_or_else(
        || s.text(&document, "Name").map(|n| stem(&n)),
        |n| Ok(named(n)),
    )?;
    let extension = match (ask.kind, app) {
        (SaveAs::Pdf, _) => "pdf".to_owned(),
        (SaveAs::Copy, App::Excel) => copy_extension(s, &document),
        (SaveAs::Copy, App::Word) => match word_extension(s.number(&document, "SaveFormat")?) {
            Some(extension) => extension.to_owned(),
            None => return Ok(Err("такой вид документа копией не сохраняю")),
        },
        (SaveAs::Copy, App::PowerPoint) => "pptx".to_owned(),
    };
    let Some((path, numbered)) = free(folder, &name, &extension) else {
        return Ok(Err("там уже слишком много таких файлов"));
    };
    let place = path.to_string_lossy().into_owned();
    let file = Val::Str(place.clone());
    // Эти методы пишут только новый файл; документ остаётся как был.
    match (ask.kind, app) {
        (SaveAs::Pdf, App::Excel) => {
            let Some(sheet) = sheet(s, &application, &document, source)? else {
                return Ok(Err("открыт уже другой лист, ничего не сохранял"));
            };
            // xlTypePDF = 0.
            s.com
                .call(&sheet, "ExportAsFixedFormat", &[Val::Int(0), file])?;
        }
        // wdExportFormatPDF = 17.
        (SaveAs::Pdf, App::Word) => {
            s.com
                .call(&document, "ExportAsFixedFormat", &[file, Val::Int(17)])?;
        }
        // ppSaveAsPDF = 32.
        (SaveAs::Pdf, App::PowerPoint) => s.save_deck_copy(&document, &place, 32)?,
        (SaveAs::Copy, App::Excel) => s.save_copy(&document, &place)?,
        // Не «Сохранить как»: открытым стал бы другой файл, и отмена бы пропала.
        (SaveAs::Copy, App::Word) => copy_word(s, &document, &place)?,
        // ppSaveAsOpenXMLPresentation = 24.
        (SaveAs::Copy, App::PowerPoint) => s.save_deck_copy(&document, &place, 24)?,
    }
    let written = std::fs::metadata(&path).is_ok_and(|m| m.len() > 0);
    Ok(match path.file_name() {
        Some(name) if written => Ok(SavedFile {
            name: name.to_string_lossy().into_owned(),
            numbered,
        }),
        _ => Err("не получилось: файл не появился"),
    })
}

/// Снять с документа программы `app` новый файл в папку `folder`.
///
/// # Errors
/// Причина словами для хозяина.
pub fn save_document<C: Com>(
    com: &C,
    app: App,
    ask: &SaveRequest,
    folder: &Path,
    source: Source,
) -> Result<SavedFile, &'static str> {
    let s = Session { com };
    write(&s, app, ask, folder, source).unwrap_or(Err("программа не записала файл"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComError;

    /// Документ «Склад.xlsx»; экспорт пишет файл, а при `silent` молча не пишет.
    struct Fake {
        silent: bool,
        /// Нет ли в документе несохранённого.
        saved: std::cell::Cell<bool>,
        /// Документ ещё ни разу не сохраняли.
        new: std::cell::Cell<bool>,
    }

    fn fake(silent: bool) -> Fake {
        Fake {
            silent,
            saved: false.into(),
            new: false.into(),
        }
    }

    impl Com for Fake {
        type Obj = ();
        fn attach(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }
        fn create(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }
        fn call(&self, (): &(), name: &str, args: &[Val<()>]) -> Result<Val<()>, ComError> {
            Ok(match name {
                "Name" => Val::Str("Склад.xlsx".to_owned()),
                "Path" if self.new.get() => Val::Str(String::new()),
                "Path" => Val::Str("C:\\Работа".to_owned()),
                "SaveFormat" => Val::Int(12),
                "Saved" => Val::Bool(self.saved.get()),
                "ExportAsFixedFormat" | "SaveCopyAs" => {
                    if let (false, Some(Val::Str(path))) = (self.silent, args.first()) {
                        std::fs::write(path, "%PDF").unwrap();
                    }
                    Val::Empty
                }
                _ => Val::Obj(()),
            })
        }
        fn save_file_copy(&self, (): &(), path: &str) -> Result<(), ComError> {
            if !self.silent {
                std::fs::write(path, "PK").unwrap();
            }
            self.saved.set(true);
            Ok(())
        }
        fn put(&self, (): &(), name: &str, _: &[Val<()>], to: Val<()>) -> Result<(), ComError> {
            assert_eq!(
                (name, to),
                ("Saved", Val::Bool(false)),
                "документ не меняется"
            );
            self.saved.set(false);
            Ok(())
        }
    }

    #[test]
    fn a_ready_file_is_never_overwritten_and_silence_is_not_success() {
        let folder = std::env::temp_dir().join(format!("alfred-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Excel без метки листа не сохраняет: неизвестно, тот ли это лист.
        let mut ask = save_request(r#"{"name":"pdf","save":"pdf"}"#).unwrap();
        let shown = Source::Shown(None);
        let loud = fake(false);
        assert!(save_document(&loud, App::Excel, &ask, &folder, shown).is_err());
        let save = |silent| save_document(&fake(silent), App::Word, &ask, &folder, shown);
        let file = |name: &str, numbered| SavedFile {
            name: name.to_owned(),
            numbered,
        };
        assert_eq!(save(false).unwrap(), file("Склад.pdf", false));
        std::fs::write(folder.join("Склад.pdf"), "чужой").unwrap();
        assert_eq!(save(false).unwrap(), file("Склад (2).pdf", true));
        assert_eq!(
            std::fs::read_to_string(folder.join("Склад.pdf")).unwrap(),
            "чужой"
        );
        assert!(save(true).is_err());
        // Правленого документа среди открытых нет: чужой вместо него не сохраняется.
        worked_on(App::Word, None);
        assert!(save_document(&loud, App::Word, &ask, &folder, Source::Edited(None)).is_err());
        // Имя от мозга только новому документу: у этого своё, «Склад».
        ask.title = Some("Сравнение".to_owned());
        let titled = || save_document(&loud, App::Word, &ask, &folder, shown).unwrap();
        assert_eq!(titled(), file("Склад (3).pdf", true));
        loud.new.set(true);
        assert_eq!(titled(), file("Сравнение.pdf", false));
        ask.file = Some("Отчёт 24.12.pdf".to_owned());
        let named = save_document(&loud, App::Word, &ask, &folder, shown);
        assert_eq!(named.unwrap(), file("Отчёт 24.12.pdf", false));
        ask.kind = SaveAs::Copy;
        let copy = save_document(&loud, App::PowerPoint, &ask, &folder, shown);
        assert_eq!(copy.unwrap(), file("Отчёт 24.12.pptx", false));
        let copy = || save_document(&loud, App::Word, &ask, &folder, shown).unwrap();
        assert_eq!(copy(), file("Отчёт 24.12.docx", false));
        assert_eq!(copy(), file("Отчёт 24.12 (2).docx", true));
        assert!(
            !loud.saved.get(),
            "несохранённая правка не считается сохранённой"
        );
        let silent = fake(true);
        assert!(save_document(&silent, App::Word, &ask, &folder, shown).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn saving_stands_beside_the_edits_and_does_not_spoil_them() {
        let reply = r#"{"name":"t","ops":[{"op":"replace_text","find":"а","with":"б"}],"save":"pdf","folder":"downloads"}"#;
        let ask = save_request(reply).unwrap();
        assert!(ask.kind == SaveAs::Pdf && ask.folder.as_deref() == Some("downloads"));
        let mut stream = crate::Stream::new(App::Word);
        assert_eq!(stream.push(reply).unwrap().len(), 1);
        assert_eq!(stream.finish().unwrap(), []);
        assert!(save_request(r#"{"name":"t","ops":[],"save":"no"}"#).is_none());
        let both = save_request(r#"{"name":"t","ops":[],"save":"both"}"#).unwrap();
        assert!(both.kind == SaveAs::Copy && both.pdf_too);
        let bare = without_save(reply);
        assert!(save_request(&bare).is_none() && bare.contains("replace_text"));
        assert!(wants_pdf(
            "Сделай заголовок по центру и сохрани PDF на рабочий стол"
        ));
        assert!(wants_pdf("отсортируй и сохрани это всё в пдф"));
        assert!(!wants_pdf("допиши абзац о том, что такое PDF"));
        assert!(!wants_pdf("сделай таблицу из PDF"));
        assert!(wants_copy("допиши вывод и сохрани в папку География"));
        assert!(!wants_copy("допиши, как сохранить копию"));
        assert!(speaks_of_saving("отсортируй и сохрани под другим именем"));
    }

    /// 25.12: «сохрани в папку География и рядом положи пдф» дало один docx, а сказано было «Готово».
    #[test]
    fn a_pdf_beside_the_copy_is_a_second_file() {
        for (phrase, too) in [
            (
                "сохрани в папку география как доклад вулканы и рядом положи пдф",
                true,
            ),
            ("сохрани как «Отчёт», а также PDF", true),
            ("сохрани копию на рабочий стол", false),
            ("сохрани в папку Отчёты в пдф", false),
            ("собери таблицу из pdf и сохрани на рабочий стол", false),
        ] {
            assert_eq!(wants_pdf_too(phrase), too, "{phrase}");
        }
    }
}
