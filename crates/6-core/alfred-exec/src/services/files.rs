//! Файлы и папки: типаж и то, что он отдаёт.

use std::fmt::{self, Write as _};

use alfred_domain::{CancelToken, EachRule, FolderAsk, PdfOp};
use alfred_fuzzy::holds_name;
use alfred_intent::{FileSaid, FolderSaid, Source, asks_to_read};
use alfred_web::ForeignText;

use super::{EachDone, HandsError, UndoFn};

/// Причина отказа: диск ещё просматривается, ответ будет чуть позже.
pub const STILL_LOOKING: &str = "ещё просматриваю диск";

/// Итог файловой операции.
pub struct FileDone {
    /// Имя файла или папки, с которыми работали (для ответа хозяину).
    pub name: Box<str>,
    /// Как отменить; `None`, если отменять нечего (открытие).
    pub undo: Option<UndoFn>,
    /// Открыта папка: что в ней лежит. Мозгу не нужен ради этого взгляд на её окно.
    pub inside: Option<Box<FolderTold>>,
}

impl fmt::Debug for FileDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileDone")
            .field("name_len", &self.name.chars().count())
            .field("undo", &self.undo.is_some())
            .field("inside", &self.inside.is_some())
            .finish()
    }
}

/// Числа раскладки по видам. Имён здесь нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortCount {
    /// Сколько файлов разложено.
    pub moved: usize,
    /// По скольким папкам.
    pub folders: usize,
    /// Сколько пропущено: не докачаны или заняты.
    pub skipped: usize,
    /// Остановлено хозяином на полпути.
    pub stopped: bool,
}

/// Что хозяину сказать о папке. Имена файлов дали не он, а сайты и собеседники: они чужой текст.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FolderTold {
    /// Название папки, если хозяин назвал её сам или она из известных; пусто - открытая в Проводнике.
    pub folder: Box<str>,
    /// Сколько файлов: посчитанных или появившихся за срок.
    pub files: usize,
    /// Сколько в ней папок (на вопрос, что в ней лежит).
    pub folders: usize,
    /// Вес в байтах (на вопрос о весе).
    pub bytes: u64,
    /// Посчитано не всё.
    pub partial: bool,
    /// Сколько лежит только в облаке и в вес не вошло.
    pub cloud: usize,
    /// Остановлено хозяином.
    pub stopped: bool,
    /// Имена появившихся файлов, не больше нескольких, новые впереди; на вопрос о весе - имя
    /// самого большого файла.
    pub names: ForeignText,
    /// Имена появившихся файлов по одному, те же самые: для рисунка на экране хозяина.
    pub fresh: Vec<ForeignText>,
    /// Имена папок в ней, новые впереди: для мозга (на вопрос, что в ней лежит).
    pub dirs: Vec<ForeignText>,
    /// Появившиеся файлы подробно, новые впереди: для мозга.
    pub seen: Vec<FileSeen>,
    /// Вес самого большого файла.
    pub largest: u64,
    /// Самые тяжёлые папки внутри: имя и вес, тяжёлые впереди (на вопрос о весе).
    pub inner: Vec<(ForeignText, u64)>,
}

impl FolderTold {
    /// Имена строкой для мозга.
    pub(super) fn lines(&self) -> String {
        if self.seen.is_empty() && self.dirs.is_empty() {
            let one = |name: &ForeignText, bytes| {
                let name = name.expose();
                let name = name.strip_suffix('.').unwrap_or(name);
                format!("{name}, {}", weight(bytes))
            };
            let file = one(&self.names, self.largest);
            let inner: Vec<_> = self.inner.iter().map(|(n, w)| one(n, *w)).collect();
            let inner = match &inner[..] {
                [] => "папок с файлами внутри нет".to_owned(),
                all => format!("самые большие папки внутри: {}", all.join("; ")),
            };
            return format!("самый большой файл: {file}; {inner}");
        }
        inside(&self.dirs, self.folders, &self.seen, self.files)
    }
}

/// Файл или папка, как их видит мозг.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileSeen {
    /// Место от известной папки: «Загрузки\\Проба\\бюджет.xlsx». Этими же словами мозг называет файл
    /// в следующей строке, и выбирать уже не из чего.
    pub place: Box<str>,
    /// Когда изменён, по местному времени: «24.12.2026 09:41»; пусто - неизвестно.
    pub changed: Box<str>,
    /// Вес в байтах; `None` у папки.
    pub bytes: Option<u64>,
    /// Создан или изменён только что. Мозгу не говорится.
    pub fresh: bool,
}

impl FileSeen {
    /// Для голоса: «бюджет.xlsx в папке «Проба»».
    #[must_use]
    pub fn spoken(&self) -> String {
        let mut parts = self.place.rsplit('\\');
        let name = parts.next().unwrap_or_default();
        match parts.next() {
            Some(folder) => format!("{name} в папке «{folder}»"),
            None => name.to_owned(),
        }
    }
}

/// Имена это данные хозяина: печатается только их длина.
impl fmt::Debug for FileSeen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSeen")
            .field("place_len", &self.place.chars().count())
            .field("changed", &self.changed)
            .field("bytes", &self.bytes)
            .field("fresh", &self.fresh)
            .finish()
    }
}

impl fmt::Display for FileSeen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.place)?;
        if !self.changed.is_empty() {
            write!(f, ", {}", self.changed)?;
        }
        match self.bytes {
            // Записки весят по «1 КБ» все до одной, и какая из них больше, мозг не видел.
            Some(bytes @ ..10_240) => write!(f, ", {bytes} Б"),
            Some(bytes) => write!(f, ", {}", weight(bytes)),
            None => f.write_str(", папка"),
        }
    }
}

/// Файлы одной строкой; `total`: сколько их всего.
fn lines(files: &[FileSeen], total: usize) -> String {
    let mut text = files
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    if total > files.len() {
        let _ = write!(text, "; ещё {}", total - files.len());
    }
    text
}

/// Папка, которую назвал хозяин.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderNamed {
    /// Она сама и где она лежит.
    pub folder: FileSeen,
    /// Что в ней. `None`: не прочиталась или одноимённых несколько, и какая нужна, неизвестно.
    pub inside: Option<Box<FolderTold>>,
}

/// Для мозга, теми же словами, что и о только что открытой.
impl fmt::Display for FolderNamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inside {
            Some(told) => f.write_str(&opened(&self.folder.place, told)),
            None => self.folder.fmt(f),
        }
    }
}

/// Что лежит в только что открытой папке `name`.
pub(super) fn opened(name: &str, told: &FolderTold) -> String {
    let all = inside(&told.dirs, told.folders, &told.seen, told.files);
    let all = if all.is_empty() { "пусто" } else { &all };
    let part = if told.partial {
        " (просмотрено не всё)"
    } else {
        ""
    };
    format!("в папке «{name}»{part}: {all}")
}

/// Что лежит в папке: имена её папок, потом файлы подробно. `folders` и `total`: сколько тех и других
/// всего.
fn inside(dirs: &[ForeignText], folders: usize, files: &[FileSeen], total: usize) -> String {
    let files = lines(files, total);
    if dirs.is_empty() {
        return files;
    }
    let names: Vec<&str> = dirs.iter().map(ForeignText::expose).collect();
    let mut text = format!("папки: {}", names.join("; "));
    if folders > dirs.len() {
        let _ = write!(text, "; ещё {}", folders - dirs.len());
    }
    if !files.is_empty() {
        let _ = write!(text, "; файлы: {files}");
    }
    text
}

/// Сколько слов имени `name` назвал хозяин в вопросе `asked`, если назвал его целиком. Одного слова
/// мало, пока он не просит прочитать: «сколько в шахматах пешек» это не о файле «шахматы».
#[must_use]
pub fn named_in(asked: &str, name: &str) -> Option<usize> {
    holds_name(asked, name).filter(|count| *count > 1 || asks_to_read(asked))
}

/// Вес как в свойствах папки: «12,4 ГБ», «340 МБ».
#[must_use]
pub fn weight(bytes: u64) -> String {
    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;
    if bytes >= GB {
        // Без десятичной дроби по частям: u128, чтобы умножение не переполнилось.
        let tenths = u128::from(bytes) * 10 / u128::from(GB);
        format!("{},{} ГБ", tenths / 10, tenths % 10)
    } else if bytes >= MB {
        format!("{} МБ", bytes / MB)
    } else {
        format!("{} КБ", bytes.div_ceil(1024))
    }
}

/// Раскладка по видам и её отмена одним шагом.
pub struct FilesSorted {
    /// Название папки для ответа.
    pub folder: Box<str>,
    /// Числа для ответа.
    pub count: SortCount,
    /// Как отменить; `None`, если ничего не тронуто.
    pub undo: Option<UndoFn>,
}

/// На что делится документ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaperUnit {
    /// Ни на что: весь текст одним куском.
    #[default]
    Whole,
    /// На страницы.
    Page,
    /// На листы книги.
    Sheet,
    /// На слайды.
    Slide,
}

/// Текст документа с диска.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaperText {
    /// Имя файла: его мог дать не хозяин.
    pub name: ForeignText,
    /// На что он делится.
    pub unit: PaperUnit,
    /// Текст каждой части по порядку; у страницы-картинки он пустой.
    pub parts: Vec<ForeignText>,
    /// Имена листов книги; у остальных пусто.
    pub names: Vec<ForeignText>,
    /// Прочитано не всё: документ длиннее предела.
    pub cut: bool,
    /// Откуда он скачан: адреса, которые записал браузер. Чужой текст: только для проверки.
    pub from: Vec<Box<str>>,
    /// Лежит там, куда складывает файлы программа для переписки или почты, или сделан из такого.
    pub chat: bool,
}

/// Что известно о готовом файле, прежде чем заменить его текст; спрашивают по имени файла.
pub struct Before<'a> {
    /// Открыт ли он с несохранённой правкой.
    pub busy: &'a dyn Fn(&str) -> bool,
    /// Что из него видел мозг за эту просьбу.
    pub read: &'a dyn Fn(&str) -> Seen,
}

/// Что мозг видел из файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Ничего.
    No,
    /// Не весь.
    Part,
    /// Весь текст, ровно таким.
    Whole(String),
}

/// Куда лёг текст.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrote {
    /// В новый файл.
    New,
    /// В файл, который создала эта же просьба.
    Again,
    /// В готовый файл хозяина: сколько непустых строк было и стало.
    Fixed {
        /// Было.
        was: usize,
        /// Стало.
        now: usize,
    },
    /// В новый рядом с готовым; почему не в него.
    Beside(&'static str),
}

/// Новый PDF.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PdfMade {
    /// Имя нового файла.
    pub name: Box<str>,
    /// Сколько в нём страниц.
    pub pages: usize,
    /// Из скольких файлов собран.
    pub files: usize,
}

/// Что вышло с PDF.
pub enum PdfDone {
    /// Прочитан.
    Text(PaperText),
    /// Собран новый; второе - как отменить.
    Made(PdfMade, Option<UndoFn>),
    /// Хозяин остановил, ничего не создано.
    Stopped,
}

impl fmt::Debug for PdfDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "Text",
            Self::Made(..) => "Made",
            Self::Stopped => "Stopped",
        })
    }
}

/// Найденное по имени.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileFound {
    /// Сколько всего нашлось.
    pub total: usize,
    /// Имена лучших, не больше нескольких, по убыванию похожести.
    pub names: Vec<Box<str>>,
    /// Лучшие подробно, больше, чем вслух: для мозга.
    pub files: Vec<FileSeen>,
    /// Ничего не найдено, но индекс ещё строится: это не «нет такого файла».
    pub indexing: bool,
}

impl FileFound {
    /// Найденное строкой для мозга, лучшие впереди.
    pub(super) fn lines(&self) -> String {
        lines(&self.files, self.total)
    }
}

/// По названному имени ничего нет: чего именно нет и что у хозяина есть вместо этого.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilesNear {
    /// Нет папки назначения, а сам файл нашёлся.
    pub no_folder: bool,
    /// Имена похожи на названное, лучшие впереди. Иначе это просто самое свежее.
    pub alike: bool,
    /// Просили удалить, перенести или переименовать: похожее вместо названного трогать нельзя.
    pub ask: bool,
    /// Файла нет, а есть папка с таким именем: её место. Тогда `files` это то, что лежит в ней.
    pub folder: Option<Box<str>>,
    /// Что у хозяина есть.
    pub files: Vec<FileSeen>,
}

impl FilesNear {
    /// Строкой для мозга.
    pub(super) fn lines(&self) -> String {
        let files = lines(&self.files, self.files.len());
        match &self.folder {
            Some(place) if self.files.is_empty() => {
                return format!("это папка «{place}», файлов прямо в ней нет");
            }
            Some(place) => return format!("это папка «{place}», файлы в ней: {files}"),
            None => {}
        }
        let have = if self.alike {
            "похожие"
        } else {
            "похожих нет, свежие"
        };
        match (self.no_folder, self.files.is_empty()) {
            (true, true) => "файл нашёлся, а папки с таким именем нет".to_owned(),
            (true, false) => {
                format!("файл нашёлся, а папки с таким именем нет; {have} папки: {files}")
            }
            (false, _) if self.ask => {
                format!("{have}: {files}; это другие имена, без слова хозяина их не трогай, спроси")
            }
            (false, _) => format!("{have}: {files}"),
        }
    }
}

/// Файлы и папки по имени хозяина. Как искать и куда класть, решает реализация
/// (`alfred-files`: известные папки, индекс имён, защита системных путей, удаление в Корзину).
pub trait FileHands: Send + Sync {
    /// Найти по имени.
    ///
    /// # Errors
    /// [`HandsError::Unavailable`] при сбое службы; пока индекс строится, а совпадений нет,
    /// ответ `Ok` с `indexing: true`.
    fn find(&self, query: &str) -> Result<FileFound, HandsError>;
    /// Между чем выбирать, когда действие над `query` ответило [`HandsError::Ambiguous`]; `folder`
    /// — искали именно папку. Пусто: не узнать.
    fn several(&self, query: &str, folder: bool) -> FileFound;
    /// Что есть у хозяина, когда по имени `query` ничего не нашлось; `folder`: искали папку.
    fn near(&self, _query: &str, _folder: bool) -> FilesNear {
        FilesNear::default()
    }
    /// Открыть файл или папку; `folder` — искали именно папку.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ защиты.
    fn open(&self, query: &str, folder: bool) -> Result<FileDone, HandsError>;
    /// Полный путь найденного файла, если это программа или установщик ([`FileHands::launch`]).
    fn program(&self, query: &str) -> Option<Box<str>>;
    /// Запустить программу по полному пути из [`FileHands::program`]. Согласие уже получено.
    ///
    /// # Errors
    /// Это не программа, файла нет или отказ защиты.
    fn launch(&self, path: &str) -> Result<FileDone, HandsError>;
    /// Полный путь одного файла, чтобы отдать его окну выбора файла; пусто: последний, что
    /// Альфред только что создал сам.
    ///
    /// # Errors
    /// Как у [`FileHands::open`]; ещё это папка.
    fn place(&self, query: &str) -> Result<Box<str>, HandsError>;
    /// Лежит ли файл с таким именем в папке, которая открыта в Проводнике перед хозяином. Сверяется
    /// с диском, а не с экраном.
    fn is_in_front(&self, file: &str) -> bool;
    /// Документы, из которых хозяин ждёт ответа или нового текста. `said`: названное после слова «файл»
    /// ищется везде, а в вопросах целые имена из папки перед ним ([`named_in`]); `from`: другие источники
    /// просьбы, они лежат в названной или открытой папке ([`super::named_by_source`]).
    fn meant(&self, said: &FileSaid<'_>, from: &[Source<'_>]) -> Vec<FileSeen>;
    /// Папки, которые назвал хозяин: лежащие на рабочем столе, в документах, в загрузках и в открытой
    /// папке, а после слова «папка» и единственная с таким именем в другом месте.
    fn named_folders(&self, said: &[FolderSaid<'_>]) -> Vec<FolderNamed>;
    /// Скопировать найденный файл в папку.
    ///
    /// # Errors
    /// Как у [`FileHands::open`]; ещё — папки назначения нет.
    fn copy(&self, query: &str, dest: &str) -> Result<FileDone, HandsError>;
    /// Перенести найденный файл в папку. `exact`: имена файла и папки назначения только целиком.
    ///
    /// # Errors
    /// Как у [`FileHands::copy`].
    fn move_to(&self, query: &str, dest: &str, exact: bool) -> Result<FileDone, HandsError>;
    /// Переименовать найденный файл.
    ///
    /// # Errors
    /// Как у [`FileHands::open`]; ещё — недопустимое имя.
    fn rename(&self, query: &str, new_name: &str) -> Result<FileDone, HandsError>;
    /// Удалить найденный файл в Корзину. `exact`: только с именем, которое совпало целиком (регистр
    /// и расширение не важны), похожее не подходит.
    ///
    /// # Errors
    /// Как у [`FileHands::open`].
    fn delete(&self, query: &str, exact: bool) -> Result<FileDone, HandsError>;
    /// Вернуть файл из Корзины на прежнее место по имени. Занятое место не перезаписывается.
    ///
    /// # Errors
    /// [`HandsError::NotFound`] (в Корзине такого нет), [`HandsError::Ambiguous`] (подходит
    /// несколько разных файлов), [`HandsError::Failed`] (место занято) или отказ защиты.
    fn restore(&self, query: &str) -> Result<FileDone, HandsError>;
    /// Создать папку `name` внутри известной папки `parent` (пусто - открытая
    /// впереди в Проводнике, а без него рабочий стол). Без отката: такая там уже лежит.
    ///
    /// # Errors
    /// [`HandsError::NotFound`] (такой известной папки нет), недопустимое имя или отказ защиты.
    fn create_folder(&self, name: &str, parent: &str) -> Result<FileDone, HandsError>;
    /// Разложить файлы папки `folder` (пусто - открытой в Проводнике) по подпапкам видов `kinds`
    /// (словами хозяина; пусто - обычные виды). Только верхний уровень, ничего не затирая.
    /// `cancel` останавливает между файлами, перенесённое можно вернуть.
    ///
    /// # Errors
    /// [`HandsError::NotFound`] (папки нет), [`HandsError::Failed`] (папка не названа и не открыта,
    /// вид непонятен) или отказ защиты.
    fn sort(
        &self,
        folder: &str,
        kinds: &str,
        cancel: &CancelToken,
    ) -> Result<FilesSorted, HandsError>;
    /// Одно и то же с каждым отобранным файлом папки. Все новые имена проверены до первого переноса,
    /// прежние записаны на диск; `cancel` останавливает между файлами.
    ///
    /// # Errors
    /// Как у [`FileHands::sort`]; ещё непонятный образец или под условие ничего не подошло. Тогда
    /// ничего не тронуто.
    fn each(&self, rule: &EachRule, cancel: &CancelToken) -> Result<EachDone, HandsError>;
    /// Сверить последнее большое дело с диском: `None` - такого дела не было, иначе чего не хватает
    /// (пусто, если сделано со всеми).
    fn each_missing(&self) -> Option<String>;
    /// Большое дело, оставшееся от прошлого запуска: сколько файлов и как их вернуть.
    fn left_undone(&self) -> Option<(usize, UndoFn)>;
    /// Рассказать о папке `folder` (`here` или пусто - открытой в Проводнике). Только чтение,
    /// `cancel` останавливает подсчёт.
    ///
    /// # Errors
    /// Как у [`FileHands::sort`].
    fn ask_folder(
        &self,
        folder: &str,
        ask: FolderAsk,
        cancel: &CancelToken,
    ) -> Result<FolderTold, HandsError>;
    /// Записать новый текстовый файл `name` в известную папку `folder` (пусто - открытая
    /// впереди в Проводнике, а без него рабочий стол).
    /// Готовый файл никогда не затирается: занятое имя получает «(2)».
    ///
    /// Второй раз под тем же именем в той же просьбе: мозг исправляет свой файл, и тот переписывается,
    /// если его никто не менял. Так же и готовый `.txt` или `.md` хозяина, если эта просьба прочитала
    /// его целиком: прежний ложится копией в Корзину. Иначе рядом новый, и сказано почему.
    ///
    /// # Errors
    /// Как у [`FileHands::create_folder`]; ещё — расширение не текстовое.
    fn write_text(
        &self,
        name: &str,
        folder: &str,
        text: &str,
        before: &Before<'_>,
    ) -> Result<(FileDone, Wrote), HandsError>;
    /// Место, куда лёг бы файл, перенесённый в `dest`, если это обычная папка хозяина, а названа она
    /// кличкой: «фото» это «Изображения».
    fn nicknamed(&self, _dest: &str) -> Option<&'static str> {
        None
    }
    /// Хозяин просит новое: созданное раньше больше не переписывается.
    fn new_request(&self) {}
    /// Дописать `text` в конец готового простого файла `name` или, если `top`, в начало; кодировка и
    /// концы строк остаются его. `shut` по имени найденного файла говорит, почему его не трогать.
    ///
    /// # Errors
    /// Файла нет, подходит несколько, это не простой текст или `shut` не разрешил.
    fn append_text(
        &self,
        name: &str,
        text: &str,
        top: bool,
        shut: &dyn Fn(&str) -> Option<HandsError>,
    ) -> Result<FileDone, HandsError>;
    /// Прочитать PDF или собрать новый. Исходные файлы только читаются, новый ложится рядом с
    /// первым из них под свободным именем. `front`: путь или имя документа в окне впереди, если
    /// он виден; `cancel` останавливает работу.
    ///
    /// # Errors
    /// Как у [`FileHands::open`]; ещё - файл повреждён, под паролем, без текста или страниц таких
    /// в нём нет.
    fn pdf(
        &self,
        op: &PdfOp,
        front: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<PdfDone, HandsError>;
}
