//! Подделка файловой службы.

use std::sync::{Arc, Mutex};

use alfred_domain::{BinSet, CancelToken, EachRule, EachWork, FolderAsk, PdfOp};
use alfred_fuzzy::{begins_with_name, fullest};
use alfred_intent::{FileSaid, FolderSaid, Source};
use alfred_web::ForeignText;

use super::lock;
use crate::services::{
    Before, EachDone, EachTold, EachVerb, FileDone, FileFound, FileHands, FileSeen, FilesSorted,
    FolderNamed, FolderTold, HandsError, PaperText, PaperUnit, PdfDone, PdfMade, SortCount, UndoFn,
    Wrote, known_by_first_word, named_by_source, named_in,
};

/// Подделка файловой службы: набор имён, отметки откатов.
#[derive(Debug, Default)]
pub struct FakeFiles {
    names: Mutex<Vec<String>>,
    texts: Mutex<Vec<(String, String)>>,
    /// Записанное читается назад, а известные папки открываются, как у настоящей руки.
    keeps: bool,
    calls: Arc<Mutex<Vec<String>>>,
    newest: bool,
    /// Папка с этими файлами открыта перед хозяином.
    shown: bool,
}

impl FakeFiles {
    /// Служба с такими файлами и папками.
    pub fn with_names(names: &[&str]) -> Self {
        Self {
            names: Mutex::new(names.iter().map(|n| (*n).to_owned()).collect()),
            ..Self::default()
        }
    }

    /// Ещё один файл, и что в нём написано.
    #[must_use]
    pub fn with_text(self, name: &str, text: &str) -> Self {
        lock(&self.names).push(name.to_owned());
        lock(&self.texts).push((name.to_owned(), text.to_owned()));
        self
    }

    /// Стол для целого дела: записанный файл читается назад, известные папки на месте. Без этого
    /// мозг в пробе не мог проверить своё же дело и писал файл второй раз.
    #[must_use]
    pub fn keeps_written(mut self) -> Self {
        self.keeps = true;
        for folder in ["Загрузки", "Документы", "Изображения", "Рабочий стол"]
        {
            lock(&self.names).push(folder.to_owned());
        }
        self
    }

    /// То же, но служба понимает «последний»: это последнее из имён.
    #[must_use]
    pub const fn knows_newest(mut self) -> Self {
        self.newest = true;
        self
    }

    /// То же, но папка с этими файлами открыта перед хозяином.
    #[must_use]
    pub const fn in_front(mut self) -> Self {
        self.shown = true;
        self
    }

    /// Вызовы и откаты по порядку: `open <имя>`, `delete <имя>`, `undo delete <имя>` и т. д.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    /// Записан ли этот файл самой службой, а не лежал раньше.
    fn wrote(&self, name: &str) -> bool {
        let made = [format!("write {name} in "), format!("mkdir {name} in ")];
        let calls = lock(&self.calls);
        calls.iter().any(|c| made.iter().any(|m| c.starts_with(m)))
    }

    fn matches(&self, query: &str) -> Vec<String> {
        let q = query.to_lowercase();
        if self.newest && q.contains("последний") {
            return lock(&self.names).last().cloned().into_iter().collect();
        }
        lock(&self.names)
            .iter()
            .filter(|n| n.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    /// Есть ли имя, которое совпало целиком, если просят такое.
    fn named(&self, query: &str, exact: bool) -> Result<(), HandsError> {
        let q = query.to_lowercase();
        let same = |n: &String| {
            let n = n.to_lowercase();
            n == q || n.rsplit_once('.').is_some_and(|(stem, _)| stem == q)
        };
        if exact && !lock(&self.names).iter().any(same) {
            return Err(HandsError::NotFound);
        }
        Ok(())
    }

    /// Единственное совпадение; несколько — неоднозначно, ни одного — не найдено.
    fn one(&self, query: &str) -> Result<String, HandsError> {
        let mut m = self.matches(query);
        if self.keeps && m.is_empty() {
            m = self.matches(query.trim_end_matches(".txt"));
        }
        // Имя целиком сильнее похожих: «меню» рядом с «меню на праздник».
        if self.keeps
            && let Some(same) = m.iter().position(|n| n.eq_ignore_ascii_case(query))
        {
            return Ok(m.swap_remove(same));
        }
        match m.len() {
            0 => Err(HandsError::NotFound),
            1 => m.pop().ok_or(HandsError::NotFound),
            n => Err(HandsError::Ambiguous(n)),
        }
    }

    fn undo(&self, what: String) -> UndoFn {
        let calls = Arc::clone(&self.calls);
        Box::new(move || {
            lock(&calls).push(what);
            Ok(false)
        })
    }

    fn op(&self, verb: &str, query: &str, undoable: bool) -> Result<FileDone, HandsError> {
        let name = self.one(query)?;
        lock(&self.calls).push(format!("{verb} {name}"));
        let undo = undoable.then(|| self.undo(format!("undo {verb} {name}")));
        Ok(FileDone {
            name: name.into(),
            undo,
            inside: None,
        })
    }
}

/// Файл «Загрузок» таким, каким его назовёт мозгу настоящая рука.
fn in_downloads(name: &str) -> FileSeen {
    FileSeen {
        place: format!(r"Загрузки\{name}").into(),
        changed: "23.12.2026 09:00".into(),
        bytes: Some(2048),
        fresh: false,
    }
}

impl FileHands for FakeFiles {
    fn find(&self, query: &str) -> Result<FileFound, HandsError> {
        lock(&self.calls).push("find".to_owned());
        Ok(self.several(query, false))
    }

    fn several(&self, query: &str, _folder: bool) -> FileFound {
        let all = self.matches(query);
        FileFound {
            total: all.len(),
            files: all
                .iter()
                .map(|name| FileSeen {
                    fresh: self.wrote(name),
                    ..in_downloads(name)
                })
                .collect(),
            names: all
                .into_iter()
                .take(3)
                .map(String::into_boxed_str)
                .collect(),
            indexing: false,
        }
    }

    fn program(&self, query: &str) -> Option<Box<str>> {
        lock(&self.names)
            .iter()
            .find(|n| n.contains(query) && n.contains("setup"))
            .map(|n| n.as_str().into())
    }

    fn launch(&self, path: &str) -> Result<FileDone, HandsError> {
        self.op("launch", path, false)
    }

    fn open(&self, query: &str, folder: bool) -> Result<FileDone, HandsError> {
        if self.program(query).is_some() {
            return Err(HandsError::Refused("это программа"));
        }
        let mut done = self.op("open", query, false)?;
        if folder {
            // Остальные имена стенда лежат в ней.
            let names = lock(&self.names);
            let others = names.iter().filter(|name| **name != *done.name);
            let seen: Vec<FileSeen> = others
                .map(|name| FileSeen {
                    place: format!(r"Рабочий стол\{}\{name}", done.name).into(),
                    ..in_downloads(name)
                })
                .collect();
            done.inside = Some(Box::new(FolderTold {
                files: seen.len(),
                seen,
                ..FolderTold::default()
            }));
        }
        Ok(done)
    }

    fn place(&self, query: &str) -> Result<Box<str>, HandsError> {
        Ok(format!(r"C:\Дом\{}", self.one(query)?).into())
    }

    fn is_in_front(&self, file: &str) -> bool {
        self.shown && self.named(file, true).is_ok()
    }

    fn meant(&self, said: &FileSaid<'_>, from: &[Source<'_>]) -> Vec<FileSeen> {
        let names = lock(&self.names).clone();
        let stem = |name: &String| Some(name.rsplit_once('.')?.0.to_owned());
        let all: Vec<(String, String)> = (names.into_iter())
            .filter_map(|name| Some((stem(&name)?, name)))
            .collect();
        let of = |said: &str, how: fn(&str, &str) -> Option<usize>| {
            fullest(&all, |(stem, _)| how(said, stem))
        };
        let mut found: Vec<String> = Vec::new();
        for name in &said.after {
            // Одно из нескольких одинаковых не выбирается.
            if let [(_, one)] = *of(name, begins_with_name) {
                found.push(one.clone());
            } else if self.shown {
                found.extend(known_by_first_word(name, &all).cloned());
            }
        }
        if self.shown {
            let asked = said.asked.iter().filter(|_| said.after.is_empty());
            let asked = asked
                .flat_map(|part| of(part, named_in))
                .map(|(_, name)| name);
            let from = from
                .iter()
                .flat_map(|source| named_by_source(source, &all, false));
            found.extend(asked.chain(from).cloned());
        }
        found.sort();
        found.dedup();
        found.iter().map(|name| in_downloads(name)).collect()
    }

    /// Файл `Полка\\дела.txt` лежит в папке «Полка».
    fn named_folders(&self, said: &[FolderSaid<'_>]) -> Vec<FolderNamed> {
        let names = lock(&self.names).clone();
        let mut dirs: Vec<&str> = (names.iter())
            .filter_map(|name| Some(name.split_once('\\')?.0))
            .filter(|dir| {
                said.iter()
                    .any(|one| begins_with_name(one.said, dir).is_some())
            })
            .collect();
        dirs.dedup();
        let told = |dir: &str| {
            let here = names
                .iter()
                .filter(|name| name.starts_with(&format!("{dir}\\")));
            let seen: Vec<_> = here.map(|name| in_downloads(name)).collect();
            FolderNamed {
                folder: in_downloads(dir),
                inside: Some(Box::new(FolderTold {
                    files: seen.len(),
                    seen,
                    ..FolderTold::default()
                })),
            }
        };
        dirs.into_iter().map(told).collect()
    }

    fn copy(&self, query: &str, _dest: &str) -> Result<FileDone, HandsError> {
        self.op("copy", query, true)
    }

    fn move_to(&self, query: &str, _dest: &str, exact: bool) -> Result<FileDone, HandsError> {
        self.named(query, exact)?;
        self.op("move", query, true)
    }

    fn rename(&self, query: &str, _new_name: &str) -> Result<FileDone, HandsError> {
        self.op("rename", query, true)
    }

    fn delete(&self, query: &str, exact: bool) -> Result<FileDone, HandsError> {
        self.named(query, exact)?;
        self.op("delete", query, true)
    }

    fn restore(&self, query: &str) -> Result<FileDone, HandsError> {
        self.op("restore", query, false)
    }

    fn sort(&self, folder: &str, kinds: &str, _: &CancelToken) -> Result<FilesSorted, HandsError> {
        lock(&self.calls).push(format!("sort {folder}: {kinds}"));
        Ok(FilesSorted {
            folder: "Загрузки".into(),
            count: SortCount {
                moved: 34,
                folders: 3,
                skipped: 2,
                stopped: false,
            },
            undo: Some(self.undo(format!("undo sort {folder}"))),
        })
    }

    fn each(&self, rule: &EachRule, _: &CancelToken) -> Result<EachDone, HandsError> {
        let folder = rule.folder.as_str();
        if let EachWork::Recycle(agreed) = rule.work {
            let set = BinSet {
                id: 1,
                files: 7,
                bytes: 210 << 20,
            };
            lock(&self.calls).push(format!("bin {folder} {}", agreed.is_some()));
            let undo = agreed.map(|_| self.undo(format!("undo bin {folder}")));
            let told = EachTold {
                total: 7,
                done: agreed.map_or(0, |set| set.files),
                waits: agreed.is_none().then_some(set),
                names: ForeignText::new(if undo.is_none() {
                    "Вот они: setup.exe."
                } else {
                    ""
                }),
                ..EachTold::new(EachVerb::Binned)
            };
            return Ok(EachDone { told, undo });
        }
        lock(&self.calls).push(format!("each {folder}"));
        Ok(EachDone {
            told: EachTold {
                total: 200,
                done: 198,
                undated: 2,
                example: Some(("IMG_1.jpg".into(), r"2026-07\IMG_1.jpg".into())),
                ..EachTold::new(EachVerb::Moved)
            },
            undo: Some(self.undo(format!("undo each {folder}"))),
        })
    }

    fn each_missing(&self) -> Option<String> {
        let calls = lock(&self.calls);
        let done = calls.iter().any(|c| c.starts_with("each "));
        done.then(|| "2 без даты съёмки".to_owned())
    }

    fn left_undone(&self) -> Option<(usize, UndoFn)> {
        None
    }

    fn ask_folder(
        &self,
        folder: &str,
        ask: FolderAsk,
        _: &CancelToken,
    ) -> Result<FolderTold, HandsError> {
        lock(&self.calls).push(format!("ask {folder}: {ask:?}"));
        let told = FolderTold {
            folder: "Загрузки".into(),
            files: 7,
            ..FolderTold::default()
        };
        Ok(match ask {
            FolderAsk::Size => FolderTold {
                bytes: 13_314_398_618,
                largest: 3 << 30,
                names: ForeignText::new("кино.mkv."),
                inner: vec![(ForeignText::new("Игры."), 5 << 30)],
                ..told
            },
            FolderAsk::Fresh(_) => FolderTold {
                folders: 2,
                dirs: vec![ForeignText::new("Игры"), ForeignText::new("Учёба")],
                names: ForeignText::new("билет.pdf, кот.png."),
                seen: vec![in_downloads("билет.pdf"), in_downloads("кот.png")],
                ..told
            },
        })
    }

    fn write_text(
        &self,
        name: &str,
        folder: &str,
        text: &str,
        _before: &Before<'_>,
    ) -> Result<(FileDone, Wrote), HandsError> {
        lock(&self.calls).push(format!("write {name} in {folder}: {text}"));
        lock(&self.names).push(name.to_owned());
        if self.keeps {
            lock(&self.texts).push((name.to_owned(), text.to_owned()));
        }
        let done = FileDone {
            name: name.into(),
            undo: Some(self.undo(format!("undo write {name}"))),
            inside: None,
        };
        Ok((done, Wrote::New))
    }

    fn append_text(
        &self,
        name: &str,
        text: &str,
        top: bool,
        shut: &dyn Fn(&str) -> Option<HandsError>,
    ) -> Result<FileDone, HandsError> {
        if let Some(why) = shut(name) {
            return Err(why);
        }
        let how = if top { "prepend" } else { "append" };
        lock(&self.calls).push(format!("{how} {name}: {text}"));
        Ok(FileDone {
            name: name.into(),
            undo: Some(self.undo(format!("undo append {name}"))),
            inside: None,
        })
    }

    fn pdf(
        &self,
        op: &PdfOp,
        front: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<PdfDone, HandsError> {
        if cancel.is_cancelled() {
            return Err(HandsError::Unavailable);
        }
        let verb = match op {
            PdfOp::Read { .. } => "read",
            PdfOp::Join { .. } => "join",
            PdfOp::Pages { .. } => "pages",
        };
        let files = op.files().iter().map(alfred_domain::Target::as_str);
        let files: Vec<&str> = files
            .map(|f| if f == "here" { front.unwrap_or(f) } else { f })
            .collect();
        lock(&self.calls).push(format!("pdf {verb} {}", files.join(" + ")));
        if verb == "read" && files.iter().any(|f| f.contains(".jpg")) {
            return Err(HandsError::Failed("это не документ"));
        }
        let page = |text: &&str| ForeignText::new(*text);
        let texts = lock(&self.texts).clone();
        if verb == "read" && (self.keeps || !texts.is_empty()) {
            // Мозг зовёт файл так, как ему показали: вместе с папкой.
            let asked = files.first().and_then(|f| f.rsplit(['\\', '/']).next());
            let name = self.one(asked.unwrap_or_default())?;
            if let Some((_, text)) = texts.iter().rfind(|(known, _)| *known == name) {
                return Ok(PdfDone::Text(PaperText {
                    name: ForeignText::new(name),
                    parts: vec![ForeignText::new(text.as_str())],
                    ..PaperText::default()
                }));
            }
        }
        Ok(match op {
            // Имя «… из чата» у присланного в переписке.
            PdfOp::Read { .. } => PdfDone::Text(PaperText {
                name: ForeignText::new(files.join("")),
                unit: PaperUnit::Page,
                parts: [
                    "Договор аренды",
                    "",
                    "Код для входа: 482913. Срок оплаты: 5 января",
                ]
                .iter()
                .map(page)
                .collect(),
                chat: files.iter().any(|f| f.contains("из чата")),
                ..PaperText::default()
            }),
            _ => PdfDone::Made(
                PdfMade {
                    name: "Новый.pdf".into(),
                    pages: 4,
                    files: files.len(),
                },
                Some(self.undo(format!("undo pdf {verb}"))),
            ),
        })
    }

    fn create_folder(&self, name: &str, parent: &str) -> Result<FileDone, HandsError> {
        lock(&self.calls).push(format!("mkdir {name} in {parent}"));
        let mut names = lock(&self.names);
        let ready = names.iter().any(|n| n == name);
        if !ready {
            names.push(name.to_owned());
        }
        Ok(FileDone {
            name: name.into(),
            undo: (!ready).then(|| self.undo(format!("undo mkdir {name}"))),
            inside: None,
        })
    }
}
