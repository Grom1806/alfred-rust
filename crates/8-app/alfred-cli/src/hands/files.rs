//! Руки в файлы: `FileHands` поверх `alfred-files` (индекс имён, защита путей, операции с откатом).
//!
//! Ищем только внутри известных папок хозяина (корни индекса и охранника совпадают): всё, что
//! вне них, операции отклонит сама защита. Каждая правка отдаёт замыкание отката, исполнитель
//! складывает его в общую стопку «верни как было». После правки индекс перестраивается в фоне.

mod create;
mod each;
mod made;
mod meant;
mod ops;
mod origin;
mod pdf;
mod place;
mod search;
mod shell;
mod words;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use alfred_exec::{FileDone, HandsError, UndoFn};
use alfred_files::{
    Done, EachLog, FileOps, FilesError, Guard, IndexService, KnownFolder, QueryParser, Shell, Undo,
};

use self::each::Last;
use self::made::{Made, Written};
pub(crate) use self::shell::QuietShell;
#[cfg(windows)]
pub(crate) use self::shell::{FrontShell, opened_at};
use self::words::map_err;

/// Сколько имён отдаём хозяину при поиске.
const NAMES: usize = 3;
/// Сколько новых файлов называем вслух.
const FRESH_NAMES: usize = 5;
/// Сколько букв имени звучит.
const NAME_CHARS: usize = 60;
/// Сколько смотрим папку, пока хозяин ждёт ответа.
const ASK_WAIT: std::time::Duration = std::time::Duration::from_secs(6);
/// Сколько ждём, пока снимок индекса догонит диск.
const INDEX_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);
/// Больше тронутых папок сразу не перечитывается.
const READ_NOW: usize = 8;
/// То же в проверках: достаточно, чтобы успеть построиться, но не тормозить набор.
#[cfg(test)]
const TEST_UNREADY_WAIT: std::time::Duration = std::time::Duration::from_millis(30);

/// Папка не названа, а в Проводнике ничего подходящего не открыто.
pub(crate) const NO_FOLDER: HandsError = HandsError::Failed("не вижу открытой папки, назовите её");

/// Работа с PDF; `None`: хозяин остановил.
type PdfWork = fn(&alfred_pdf::Job, &dyn Fn() -> bool) -> Option<alfred_pdf::Answer>;

/// Файловая служба: индекс, операции и известные папки.
pub(crate) struct FsHands<S: Shell + Send + Sync + 'static> {
    /// Недавно созданное здесь, новое в конце: «и перенеси туда» это про него, а не про старое с тем же именем.
    made: Mutex<Vec<Made>>,
    /// Что и когда Альфред сам положил на место: у перенесённого и скопированного время на диске старое.
    put: Mutex<Vec<(PathBuf, std::time::Instant)>>,
    /// Файлы, которые эта просьба прочитала.
    read: Mutex<Vec<PathBuf>>,
    /// Текстовые файлы, созданные и исправленные этой просьбой.
    written: Mutex<Vec<Written>>,
    ops: Arc<FileOps<S>>,
    index: Arc<IndexService>,
    folders: Vec<(KnownFolder, PathBuf)>,
    parser: Mutex<QueryParser>,
    /// Какая папка открыта в Проводнике; спрашивается, только когда хозяин папку не назвал.
    open_folder: fn() -> Result<PathBuf, HandsError>,
    /// Папка Проводника, который сейчас впереди: туда ложится новое, если место не названо.
    front_folder: fn() -> Option<PathBuf>,
    /// Что выделено в Проводнике впереди; спрашивается, когда хозяин говорит «эти фото».
    selected: fn() -> Vec<PathBuf>,
    /// Кто работает с PDF: отдельный процесс, а в проверках этот же.
    pdf_work: PdfWork,
    /// Прежние имена больших дел: их возвращают и после перезапуска.
    each_log: EachLog,
    /// Последнее большое дело: чем сверить «готово».
    each_last: Mutex<Option<Last>>,
    /// Посчитанное для Корзины: номер счёта и список.
    bin_sets: Mutex<Vec<(u32, alfred_files::Counted)>>,
    /// Сколько ждать свежий снимок индекса при поиске.
    index_wait: std::time::Duration,
}

/// Пока место не названо, записи живут не дольше этого запуска.
fn log_nearby() -> PathBuf {
    std::env::temp_dir().join(format!("alfred-each-{}", std::process::id()))
}

/// Снимок диска узнаёт о деле Альфреда: несколько папок перечитываются сразу, и следующая строка мозга
/// находит новое имя без ожидания, а большая раскладка обходится целиком в фоне.
fn changed(index: &IndexService, mut dirs: Vec<PathBuf>) {
    dirs.sort();
    dirs.dedup();
    if dirs.len() <= READ_NOW {
        index.touched(&dirs);
    } else {
        // Сбой запуска потока не мешает ответу.
        let _ = index.rebuild();
    }
}

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Служба над готовыми частями. `folders` — известные папки и их пути (они же корни охранника).
    pub(crate) fn new(
        guard: Guard,
        shell: S,
        index: IndexService,
        folders: Vec<(KnownFolder, PathBuf)>,
    ) -> Self {
        Self {
            made: Mutex::new(Vec::new()),
            put: Mutex::new(Vec::new()),
            read: Mutex::default(),
            written: Mutex::default(),
            ops: Arc::new(FileOps::new(guard, shell)),
            index: Arc::new(index),
            folders,
            parser: Mutex::new(QueryParser::new()),
            open_folder: || Err(NO_FOLDER),
            front_folder: || None,
            selected: Vec::new,
            pdf_work: |job, _| Some(alfred_pdf::worker::here(job)),
            each_log: EachLog::new(log_nearby()),
            each_last: Mutex::new(None),
            bin_sets: Mutex::default(),
            index_wait: INDEX_WAIT,
        }
    }

    /// Где лежат прежние имена больших дел.
    pub(crate) fn with_each_log(mut self, dir: PathBuf) -> Self {
        self.each_log = EachLog::new(dir);
        self
    }

    /// Чем узнать папку, открытую в Проводнике.
    pub(crate) fn with_open_folder(
        mut self,
        open: fn() -> Result<PathBuf, HandsError>,
        front: fn() -> Option<PathBuf>,
    ) -> Self {
        self.open_folder = open;
        self.front_folder = front;
        self
    }

    /// Чем узнать выделенное в Проводнике и кто работает с PDF.
    pub(crate) fn with_pdf(mut self, selected: fn() -> Vec<PathBuf>, work: PdfWork) -> Self {
        self.selected = selected;
        self.pdf_work = work;
        self
    }

    /// Как назвать папку хозяину.
    fn title(&self, dir: &Path) -> Box<str> {
        let known = self.folders.iter().find(|(_, p)| *p == dir);
        known.map_or_else(
            || {
                dir.file_name()
                    .map_or_else(|| "".into(), |n| n.to_string_lossy().into())
            },
            |(f, _)| f.title().into(),
        )
    }

    /// Дождаться конца обновления индекса (в проверках; обычная работа не ждёт).
    pub(crate) fn settle(&self) {
        self.index.wait();
    }

    fn folder_path(&self, f: KnownFolder) -> Option<&Path> {
        self.folders
            .iter()
            .find(|(k, _)| *k == f)
            .map(|(_, p)| p.as_path())
    }

    /// Итог правки: имя, замыкание отката и снимок диска, который о ней уже знает.
    fn finish(&self, done: &Done) -> FileDone {
        // Возвращённый из Корзины Альфред на место не клал: «сделано» по нему не доказать.
        if done.undo != Undo::Nothing {
            self.put(&done.path);
        }
        let mut dirs = done.undo.dirs();
        dirs.extend(done.path.parent().map(Path::to_path_buf));
        changed(&self.index, dirs);
        self.told_done(done)
    }

    /// Как назвать сделанное хозяину и как его вернуть.
    fn told_done(&self, done: &Done) -> FileDone {
        // Папка «Downloads» по-русски зовётся «Загрузки», как в Проводнике.
        let known = self.folders.iter().find(|(_, dir)| *dir == done.path);
        let name = match (known, done.path.file_name()) {
            (Some((folder, _)), _) => folder.title().into(),
            (None, Some(name)) => name.to_string_lossy().into(),
            (None, None) => "".into(),
        };
        FileDone {
            name,
            undo: self.back(done.undo.clone()),
            inside: None,
        }
    }

    /// Замыкание отката; `None`, если отменять нечего.
    fn back(&self, undo: Undo) -> Option<UndoFn> {
        if undo == Undo::Nothing {
            return None;
        }
        let (ops, index) = (Arc::clone(&self.ops), Arc::clone(&self.index));
        // Свой файл просьба могла переписать: возврат один на все записи, и убирает он файл целиком.
        let now = self
            .written_undo(&undo)
            .unwrap_or_else(|| Arc::new(Mutex::new(Some(undo))));
        Some(Box::new(move || {
            let mut now = now.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(undo) = now.take() else {
                return Ok(false);
            };
            let r = ops.undo(&undo).map(|_| false).map_err(|e| map_err(&e));
            changed(&index, undo.dirs());
            if r.is_err() {
                *now = Some(undo);
            }
            r
        }))
    }

    fn run(&self, r: Result<Done, FilesError>) -> Result<FileDone, HandsError> {
        r.map(|d| self.finish(&d)).map_err(|e| map_err(&e))
    }

    /// Открытое и запущенное на диске ничего не меняет.
    fn opened(&self, r: Result<Done, FilesError>) -> Result<FileDone, HandsError> {
        r.map(|d| self.told_done(&d)).map_err(|e| map_err(&e))
    }
}

#[cfg(test)]
mod tests;
