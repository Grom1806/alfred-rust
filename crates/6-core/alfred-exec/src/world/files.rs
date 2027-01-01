//! Файловые действия: поиск, перенос, удаление, разбор папок и запись их откатов.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, Channel, EachRule, EachWork, FailReason,
    NewFile, Origin, PdfOp, Proof, WindowRef,
};

mod append;
pub use append::STALE;

use super::{already, failed, missing, reported};
use crate::screen::material::SELECTED;
use crate::services::{Detail, EachDone, FileDone, FileFound, FilesSorted, HandsError, PdfDone};
use crate::settings::UndoEntry;
use crate::text_edit;
use crate::{CancelToken, Clock, DrawHands, Executor, FileHands, IntentLog, names_passwords};

/// Одно «да» отвечает на один вопрос.
const ONE_QUESTION: &str = "хозяин ещё не ответил на прошлый вопрос, сперва дождитесь его «да»";
/// Имя с датой нашёл мозг, а хозяин такой даты не называл. Файл есть, «не нашёл» было бы неправдой.
const NOT_HIS_DATE: HandsError = HandsError::Failed(
    "в этом имени дата или срок, которых хозяин не называл: назови файл его словами или спроси, о нём ли речь",
);

impl<D, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Лежит ли файл с таким именем в папке, открытой перед хозяином. Файл, который сам назван
    /// паролями, так не выбирают, каким бы он ни был: его открывает только слово хозяина.
    pub fn file_in_front(&self, name: &str) -> bool {
        let files = self.files.as_deref().filter(|_| !names_passwords(name));
        files.is_some_and(|files| files.is_in_front(name))
    }

    /// Что лежит у хозяина под именем `name`, сказанным целиком: папка (`true`) или файл.
    pub fn kept_as(&self, name: &str) -> Option<bool> {
        let files = self.files.as_deref().filter(|_| !names_passwords(name))?;
        let same = |found: &str, folder: bool| {
            plain(found) == plain(name) || !folder && bare(found) == bare(name)
        };
        [true, false].into_iter().find(|&folder| {
            let found = files.several(name, folder);
            found.names.iter().any(|found| same(found, folder))
        })
    }

    /// Файлы, между которыми пришлось бы выбирать, назови хозяин только `name`.
    pub fn files_called(&self, name: &str) -> FileFound {
        let files = self.files.as_deref();
        files.map_or_else(FileFound::default, |files| files.several(name, false))
    }

    /// Нужно ли имя целиком, чтобы удалить или перенести: срок стоит внутри него. `None`: и такого
    /// имени хозяин не называл.
    fn exact_name(&self, query: &str, origin: Origin) -> Option<bool> {
        let Some(said) = self.exact_in.as_deref() else {
            return Some(false);
        };
        let (name, said) = (bare(query), plain(said));
        let dated = alfred_intent::time_named(&name);
        let Some((_, rest)) = said.split_once(name.as_str()) else {
            // «Накладные ноябрь» он назвал: «накладные за ноябрь».
            let his = said.split(|c: char| !c.is_alphanumeric());
            let named = alfred_fuzzy::telling_words(&name)
                .iter()
                .all(|w| his.clone().any(|s| alfred_fuzzy::same_word(s, w)));
            // Имя из того, что он велел прочитать, со словами хозяина уже сверено.
            let read = origin == Origin::Model { foreign_seen: true };
            // «Удали папку завтра», а «План на завтра» он не называл. Имени без срока «завтра» в просьбе
            // не касается: «завтра в дорогу, убери билеты».
            return (named || read || !dated).then_some(named && dated);
        };
        // Мозг написал «план», а хозяин сказал «план на завтра»: срок стоит сразу за именем.
        let rest = rest.split([',', '.', ';', '?', '!']).next().unwrap_or(rest);
        let next: Vec<&str> = rest.split_whitespace().take(3).collect();
        Some(dated || alfred_intent::time_named(&next.join(" ")))
    }

    /// Операция над файлом или папкой `query`: «подходит несколько» несёт с собой, между чем выбирать.
    fn one_of(
        &self,
        f: &dyn FileHands,
        (query, folder): (&str, bool),
        r: Result<FileDone, HandsError>,
    ) -> ActionOutcome {
        self.name_several(f, query, folder, r.as_ref().err());
        self.file_done(r)
    }

    pub(crate) fn name_several(
        &self,
        f: &dyn FileHands,
        query: &str,
        folder: bool,
        err: Option<&HandsError>,
    ) {
        if matches!(err, Some(HandsError::Ambiguous(_))) {
            let found = f.several(query, folder);
            if found.total > 1 {
                self.put_detail(Detail::Found(found));
            }
        }
    }

    /// По имени ничего не нашлось. Голое «не нашёл» мозгу нечем исправить: он узнаёт, чего именно нет и
    /// что есть («на уход», а файл зовётся «когда ухожу», 25.12). Имена с паролями не называются.
    pub(super) fn name_near(&self, f: &dyn FileHands, req: &ActionRequest) {
        let kind = &req.kind;
        let (query, folder) = match kind {
            // О чём не помнит память, часто записано в файле: мозг искал его следующим кругом.
            ActionKind::Recall { query }
            | ActionKind::FindFile { query }
            | ActionKind::RenameFile { query, .. }
            | ActionKind::DeleteFile { query } => (query, false),
            ActionKind::OpenFile { query, folder } => (query, *folder),
            ActionKind::AskFolder { folder, .. } | ActionKind::SortFiles { folder, .. } => {
                (folder, true)
            }
            ActionKind::CopyFile { query, dest } | ActionKind::MoveFile { query, dest } => {
                // Имя нужно было целиком: похожее не находка, нет самого файла, а не папки.
                let whole = matches!(kind, ActionKind::MoveFile { .. })
                    && self.exact_name(query.as_str(), req.origin) != Some(false);
                let same = |name: &str| !whole || bare(name) == bare(query.as_str());
                let found = f
                    .find(query.as_str())
                    .is_ok_and(|f| f.names.iter().any(|name| same(name)));
                if found { (dest, true) } else { (query, false) }
            }
            ActionKind::WriteFile { file } if file.appends() => (&file.name, false),
            ActionKind::Pdf { op } => match &**op {
                PdfOp::Read { file } if !PdfOp::here(file) => (file, false),
                _ => return,
            },
            _ => return,
        };
        let mut near = f.near(query.as_str(), folder);
        near.files.retain(|file| !names_passwords(&file.place));
        let carries = matches!(
            kind,
            ActionKind::CopyFile { .. } | ActionKind::MoveFile { .. }
        );
        near.no_folder = folder && carries;
        near.ask = matches!(
            kind,
            ActionKind::DeleteFile { .. }
                | ActionKind::MoveFile { .. }
                | ActionKind::RenameFile { .. }
        );
        if near.no_folder || near.folder.is_some() || !near.files.is_empty() {
            self.put_detail(Detail::Near(near));
        }
    }

    /// Дело с файлами папки по правилу.
    fn each_file(
        &self,
        f: &dyn FileHands,
        (rule, origin): (&EachRule, Origin),
        cancel: &CancelToken,
    ) -> ActionOutcome {
        // Посчитанное уходит в Корзину только из-под «да» самого хозяина.
        if rule.binning().is_some() && !matches!(origin, Origin::Owner { .. }) {
            return failed(HandsError::Refused(
                "файлы по правилу удаляет только хозяин",
            ));
        }
        let done = match f.each(rule, cancel) {
            Ok(done) => done,
            Err(e) => {
                self.name_several(f, rule.folder.as_str(), true, Some(&e));
                return failed(e);
            }
        };
        if let Some(set) = done.told.waits {
            let agreed = EachRule {
                work: EachWork::Recycle(Some(set)),
                ..rule.clone()
            };
            if !self.offer_files(agreed) {
                return failed(HandsError::Failed(ONE_QUESTION));
            }
        }
        self.each_done(done)
    }

    /// Папка разобрана: сколько переехало и как это вернуть.
    fn files_sorted(&self, r: Result<FilesSorted, HandsError>) -> ActionOutcome {
        let sorted = match r {
            Ok(sorted) => sorted,
            Err(e) => return failed(e),
        };
        if let Some(undo) = sorted.undo {
            self.undo.push(UndoEntry::File(undo));
        }
        let count = sorted.count;
        self.put_detail(Detail::Sorted(sorted.folder, count));
        if count.stopped {
            ActionOutcome::Cancelled {
                before_start: false,
                observed: None,
            }
        } else if count.moved == 0 {
            already("files", Proof::Reported)
        } else {
            reported("files")
        }
    }

    /// Большое дело: счёт хозяину и одна запись отката на всё.
    fn each_done(&self, EachDone { told, undo }: EachDone) -> ActionOutcome {
        if let Some(undo) = undo {
            self.undo.push(UndoEntry::File(undo));
        }
        let (stopped, none) = (told.stopped, told.done == 0 && told.waits.is_none());
        self.put_detail(Detail::Each(told));
        if stopped {
            ActionOutcome::Cancelled {
                before_start: false,
                observed: None,
            }
        } else if none {
            already("files", Proof::Reported)
        } else {
            reported("files")
        }
    }

    /// Файловая операция: итог и запись отката в общую стопку.
    fn file_done(&self, r: Result<FileDone, HandsError>) -> ActionOutcome {
        match r {
            Ok(FileDone { name, undo, inside }) => {
                if let Some(undo) = undo {
                    self.undo.push(UndoEntry::File(undo));
                }
                self.put_detail(match inside {
                    Some(told) => Detail::Opened(name, told),
                    None => Detail::File(name),
                });
                reported("files")
            }
            Err(e) => failed(e),
        }
    }
}

/// Слова через один пробел, без регистра и «ё».
fn plain(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").to_lowercase().replace('ё', "е")
}

/// Имя файла без места и расширения: «Загрузки\\Проба\\Отчёт.docx» это «отчет».
fn bare(name: &str) -> String {
    let name = plain(name.rsplit(['\\', '/']).next().unwrap_or(name));
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.contains(' ') => stem.to_owned(),
        _ => name,
    }
}

pub(super) fn files<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(f) = ex.files.as_deref() else {
        return missing("файлы");
    };
    let outcome = ex.logged(req, || match &req.kind {
        ActionKind::FindFile { query } => match f.find(query.as_str()) {
            Ok(found) if found.total == 0 && !found.indexing => {
                ActionOutcome::Failed(FailReason::NotFound)
            }
            Ok(found) => {
                ex.put_detail(Detail::Found(found));
                reported("files")
            }
            Err(e) => failed(e),
        },
        ActionKind::OpenFile { query, folder } => {
            let opened = f.open(query.as_str(), *folder);
            // Программу открывает только сам хозяин и за своим компьютером: спросит движок.
            let here =
                matches!(req.origin, Origin::Owner { channel } if channel != Channel::Remote);
            if matches!(opened, Err(HandsError::Refused(_)))
                && here
                && !*folder
                && let Some(path) = f.program(query.as_str())
            {
                ex.put_detail(Detail::Program(alfred_domain::Target::new(&path)));
            }
            ex.one_of(f, (query.as_str(), *folder), opened)
        }
        ActionKind::RunFile { path } => match req.origin {
            Origin::Owner { .. } => ex.file_done(f.launch(path.as_str())),
            _ => failed(HandsError::Refused("программу запускает только хозяин")),
        },
        ActionKind::MoveFile { dest, .. } | ActionKind::CopyFile { dest, .. }
            if matches!(req.origin, Origin::Model { .. })
                && f.nicknamed(dest.as_str()).is_some() =>
        {
            failed(HandsError::Failed(NICKNAME))
        }
        ActionKind::CopyFile { query, dest } => {
            let query = query.as_str();
            ex.one_of(f, (query, false), f.copy(query, dest.as_str()))
        }
        ActionKind::MoveFile { query, dest } => match ex.exact_name(query.as_str(), req.origin) {
            Some(exact) => {
                let query = query.as_str();
                ex.one_of(f, (query, false), f.move_to(query, dest.as_str(), exact))
            }
            None => failed(NOT_HIS_DATE),
        },
        ActionKind::RenameFile { query, new_name } => {
            let query = query.as_str();
            ex.one_of(f, (query, false), f.rename(query, new_name.as_str()))
        }
        ActionKind::DeleteFile { query } => match ex.exact_name(query.as_str(), req.origin) {
            Some(exact) => {
                let query = query.as_str();
                ex.one_of(f, (query, false), f.delete(query, exact))
            }
            None => failed(NOT_HIS_DATE),
        },
        ActionKind::RestoreFile { query } => ex.file_done(f.restore(query.as_str())),
        ActionKind::CreateFolder { name, parent } => {
            match f.create_folder(name.as_str(), parent.as_str()) {
                Ok(FileDone {
                    name, undo: None, ..
                }) => {
                    ex.put_detail(Detail::File(name));
                    already("files", Proof::Reported)
                }
                made => ex.file_done(made),
            }
        }
        ActionKind::SortFiles { folder, kinds } => {
            ex.files_sorted(f.sort(folder.as_str(), kinds.as_str(), cancel))
        }
        ActionKind::EachFile { rule } => ex.each_file(f, (rule, req.origin), cancel),
        ActionKind::AskFolder { folder, ask } => {
            match f.ask_folder(folder.as_str(), *ask, cancel) {
                Ok(told) if told.stopped => ActionOutcome::Cancelled {
                    before_start: false,
                    observed: None,
                },
                Ok(told) => {
                    ex.put_detail(Detail::Folder(told));
                    reported("files")
                }
                Err(e) => {
                    ex.name_several(f, folder.as_str(), true, Some(&e));
                    failed(e)
                }
            }
        }
        ActionKind::WriteFile { file } => write_file(ex, f, file),
        ActionKind::Pdf { op } => pdf(ex, f, op, cancel),
        _ => ActionOutcome::Unknown,
    });
    if outcome == ActionOutcome::Failed(FailReason::NotFound) {
        ex.name_near(f, req);
    }
    outcome
}

/// Документ этого окна, если его ведёт `draw`: его сохраняет сама программа, а не чтение текста.
fn built_in<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Option<(&dyn DrawHands, AppId)> {
    let draw = ex.draw.as_deref()?;
    let app = ex.desktop.observe(window).ok()?.app;
    draw.edits(&app).then_some((draw, app))
}

/// Мозг переносит «в фото», а это кличка «Изображений»: чаще хозяин просил новую папку рядом с файлами,
/// и мозг забыл её создать (большие дела b032, 25.12). Что делать, мозгу говорит строка дел.
pub const NICKNAME: &str = "папки с таким именем рядом нет, а сам я не решаю, та ли это папка";
/// Документ Word, Excel или `PowerPoint` просили сохранить простым текстом: мозгу об этом говорит
/// строка дел.
pub const NOT_PLAIN: &str = "простым текстом этот документ сам не сохраняется";

/// Имя простого текстового файла: программа документа дописала бы к нему своё окончание.
fn plain_text(name: &str) -> bool {
    ends_as(name, &["txt", "md", "csv", "log"])
}

/// Документу дали слова мозга вместо содержимого: вышел бы «расходы.xlsx.txt» (25.12).
pub const NOT_WORDS: &str = "это не простой текст, такой файл собирает сама программа";

/// Имя документа Word, Excel, `PowerPoint` или PDF.
fn document(name: &str) -> bool {
    ends_as(
        name,
        &[
            "docx", "doc", "odt", "xlsx", "xls", "ods", "pptx", "ppt", "odp", "pdf",
        ],
    )
}

fn ends_as(name: &str, kinds: &[&str]) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ext)| ext.trim());
    kinds.iter().any(|kind| ending.eq_ignore_ascii_case(kind))
}

/// Новый файл или строка в конец готового; текст мозга, выделенный или весь открытый.
fn write_file<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    f: &dyn FileHands,
    file: &NewFile,
) -> ActionOutcome {
    let (name, folder) = (file.name.as_str(), file.folder.as_str());
    let write = |text: &str| {
        if file.appends() {
            append::to_ready(ex, f, (name, file.on_top()), text)
        } else {
            append::to_new(ex, f, (name, folder), text)
        }
    };
    if file.text.as_str() == NewFile::OPEN {
        // «Сохрани это под следующим номером»: чтобы узнать номер, дело открыло папку, и впереди теперь
        // она, а текст остался в окне, где хозяин просил (25.12).
        let windows = match ex.his_windows() {
            Ok(windows) => windows,
            Err(why) => return why,
        };
        for window in windows {
            if let Some((draw, app)) = built_in(ex, window).filter(|_| !file.appends()) {
                if plain_text(name) {
                    return failed(HandsError::Refused(NOT_PLAIN));
                }
                return ex.file_done(draw.save_open(&app, name, folder));
            }
            match text_edit::whole(ex, window) {
                Ok(Some(text)) => return write(&text),
                Ok(None) => {}
                Err(why) => return why,
            }
        }
        return text_edit::nothing_open();
    }
    if !file.appends() && document(name) {
        return failed(HandsError::Refused(NOT_WORDS));
    }
    if file.text.as_str().trim() != SELECTED {
        return write(file.text.as_str());
    }
    let picked = ex.selected_slot().clone();
    match picked {
        Some(text) => write(&text),
        None => failed(HandsError::Failed("не вижу выделенного текста")),
    }
}

/// Прочитанный документ уходит мозгу, собранный PDF можно вернуть.
fn pdf<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    f: &dyn FileHands,
    op: &PdfOp,
    cancel: &CancelToken,
) -> ActionOutcome {
    let files = op.files();
    let front = files.iter().any(PdfOp::here).then(|| ex.front_pdf());
    let done = f.pdf(op, front.flatten().as_deref(), cancel);
    if let [file] = files {
        ex.name_several(f, file.as_str(), false, done.as_ref().err());
    }
    match done {
        Ok(PdfDone::Text(text)) => match ex.paper_for_brain(text) {
            Ok(text) => {
                ex.put_detail(Detail::Pdf(Box::new(text)));
                reported("files")
            }
            Err(e) => failed(e),
        },
        Ok(PdfDone::Made(made, undo)) => {
            if let Some(undo) = undo {
                ex.undo.push(UndoEntry::File(undo));
            }
            ex.put_detail(Detail::PdfMade(made));
            reported("files")
        }
        Ok(PdfDone::Stopped) => ActionOutcome::Cancelled {
            before_start: false,
            observed: None,
        },
        Err(e) => failed(e),
    }
}
