//! Руки в мир: сайты, файлы, память, дела. Исполнитель говорит с ними через малые типажи,
//! а настоящие реализации (Chrome по CDP, `alfred-files`, `alfred-memory`, `alfred-tasks`)
//! собирает внешний слой. Так исполнитель не тянет их внутрь, а тесты идут на подделках.
//!
//! Правила, общие для всех:
//! - тексты хозяина приходят строками только для вызова и в ошибки не попадают;
//! - всё, что пришло со страницы, это [`ForeignText`]: данные, а не команды;
//! - у файловых операций есть откат: типаж отдаёт его замыканием, исполнитель складывает
//!   записи в общую стопку с настройками, и «верни как было» откатывает самое свежее.

pub(crate) mod answer;
mod draw;
mod each;
mod files;
mod meant;
mod tasks;
mod web;

pub use answer::{ANSWER_CHARS, Answer};
pub use draw::{DrawHands, Drew, Reread, SavedAs};
pub use each::{EachDone, EachTold, EachVerb};
pub use files::{
    Before, FileDone, FileFound, FileHands, FileSeen, FilesNear, FilesSorted, FolderNamed,
    FolderTold, PaperText, PaperUnit, PdfDone, PdfMade, STILL_LOOKING, Seen, SortCount, Wrote,
    named_in, weight,
};
pub use meant::{known_by_first_word, named_by_source};
pub use tasks::{
    Coming, ComingKind, Due, NamedDay, Planned, Reminded, ReminderOff, TaskHands, TimersReport,
    WaitNote, WaitReport,
};
pub use web::{ActiveTab, Fact, Opened, PageAt, PageView, WebHands};

use std::fmt;
use std::time::Duration;

use alfred_web::ForeignText;

/// Почему служба не смогла. Без путей, имён и текстов: ошибки идут в итог и в журнал.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandsError {
    /// Службы здесь нет (не Windows, Chrome не запущен, индекс не готов).
    Unavailable,
    /// Нужного не нашлось: страницы, файла, вкладки, записи.
    NotFound,
    /// Подходит несколько, выбирать наугад нельзя.
    Ambiguous(usize),
    /// Отказ по безопасности (системный путь, опасная ссылка, пароль).
    Refused(&'static str),
    /// Не вышло по другой причине (короткое описание без личных данных).
    Failed(&'static str),
    /// Связь оборвалась посреди дела: могло и получиться.
    Unclear,
}

impl fmt::Display for HandsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("служба недоступна"),
            Self::NotFound => f.write_str("не найдено"),
            Self::Ambiguous(n) => write!(f, "подходит несколько: {n}"),
            Self::Refused(why) | Self::Failed(why) => f.write_str(why),
            Self::Unclear => f.write_str("связь оборвалась, чем кончилось, неизвестно"),
        }
    }
}

impl std::error::Error for HandsError {}

/// Откат файловой операции: вызывается один раз, когда хозяин скажет «верни как было».
/// `true`: перед тем как закрыть или убрать, сделана копия в папку отмены, хозяину это говорят.
pub type UndoFn = Box<dyn FnOnce() -> Result<bool, HandsError> + Send>;

/// Что стало с запоминаемым.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    /// Записано новое.
    Saved,
    /// То же уже было записано.
    Already,
}

/// Память о хозяине (`alfred-memory`): факты только на этой машине.
pub trait MemoryHands: Send + Sync {
    /// Запомнить сказанное хозяином.
    ///
    /// # Errors
    /// [`HandsError`], если запись на диск не удалась.
    fn remember(&self, text: &str) -> Result<Stored, HandsError>;
    /// Вспомнить: самые подходящие факты, не больше нескольких.
    ///
    /// # Errors
    /// [`HandsError`], если память недоступна. Пустой список — не ошибка.
    fn recall(&self, query: &str) -> Result<Vec<Box<str>>, HandsError>;
    /// Забыть подходящее.
    ///
    /// # Errors
    /// [`HandsError`], если запись на диск не удалась.
    fn forget(&self, query: &str) -> Result<Forgotten, HandsError>;
    /// Рассказывать ли мозгу о хозяине в начале каждого разговора: выбор хозяина.
    fn keep_in_mind(&self, on: bool);
    /// Прошедшее, если `phrase` спрашивает о нём и больше ни о чём: «что мы делали вчера», «на чём
    /// я остановился». `None`: просят другое.
    fn past(&self, phrase: &str) -> Option<Past>;
    /// Последние просьбы хозяина, новые первыми, не больше `most`: их показывает окно «Журнал».
    fn diary(&self, most: usize) -> Vec<DiaryLine>;
}

/// Прошедшее по просьбам самого хозяина: ни экрана, ни чужих слов здесь нет.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Past {
    /// Спросили, на чём остановились, а не что было за время.
    pub left_off: bool,
    /// За какое время: «вчера вечером». Пусто: время не названо.
    pub when: String,
    /// Время доходит до этой минуты.
    pub till_now: bool,
    /// Сколько разных просьб записано.
    pub total: usize,
    /// Часы первой и последней просьбы, если всё это один день.
    pub hours: Option<(String, String)>,
    /// Главные просьбы от старых к новым.
    pub deeds: Vec<PastDeed>,
}

/// Строка журнала: просьба хозяина и чем она кончилась.
#[derive(Clone, PartialEq, Eq)]
pub struct DiaryLine {
    /// Когда: «сегодня в 18:20».
    pub when: String,
    /// Его слова, длинные обрезаны.
    pub said: String,
    /// Почему не вышло. Пусто: сделано.
    pub end: String,
}

/// Одна прошлая просьба хозяина.
#[derive(Clone, PartialEq, Eq)]
pub struct PastDeed {
    /// Его слова, длинные обрезаны.
    pub said: String,
    /// Когда: «в 18:20», «вчера в 18:20».
    pub when: String,
    /// Не вышло.
    pub failed: bool,
}

/// Что забыто по просьбе «забудь».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Forgotten {
    /// Сколько всего убрано. Ноль: забывать было нечего.
    pub count: usize,
    /// Сколько из этого фактов памяти.
    pub facts: usize,
    /// Сколько записей голоса с теми же словами оставлено: это другие просьбы.
    pub kept: usize,
}

/// Что стало с вкладками браузера: только числа, названия чужие.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TabsReport {
    /// Сколько закрыто или возвращено.
    pub count: usize,
    /// Сколько закреплённых осталось.
    pub pinned: usize,
    /// Вместо вкладки вернулось целое закрытое окно.
    pub window: bool,
    /// В каком-то окне браузера видны были не все вкладки.
    pub blind: bool,
}

/// Открытые вкладки для ответа хозяину.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabList {
    /// Сколько вкладок открыто, без частных окон.
    pub count: usize,
    /// Сколько из них личных: почта, переписка, банк. Их названия не звучат.
    pub hidden: usize,
    /// Есть частное окно: его вкладки не читались и в число не вошли.
    pub closed: bool,
    /// Часть окон прочитать не удалось: число неполное.
    pub missed: bool,
    /// Названия остальных. Чужой текст: только вслух.
    pub names: ForeignText,
}

/// Подробность итога для ответа хозяину: то, что не умещается в [`alfred_domain::ActionOutcome`].
///
/// Исполнитель кладёт её рядом с итогом ([`crate::Executor::take_detail`]), слой хода достаёт
/// и превращает в речь, а мозгу отдаёт [`Detail::answer`]. Тексты здесь либо хозяина (имена, факты),
/// либо чужие ([`Detail::Page`]); чужой текст в речь идёт только как изложение и нигде не
/// записывается.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detail {
    /// Найденные файлы, а при «подходит несколько» те, между которыми выбирать.
    Found(FileFound),
    /// По имени ничего не нашлось: что есть вместо этого. Вслух идут только похожие.
    Near(FilesNear),
    /// Файл из просьбы это программа, полный путь: запускать её можно только после «да».
    Program(alfred_domain::Target),
    /// Файл или папка, с которой работали.
    File(Box<str>),
    /// Текст лёг в готовый файл хозяина или в новый рядом с ним.
    Wrote {
        /// Имя файла.
        name: Box<str>,
        /// Куда и почему.
        how: Wrote,
        /// Файл открыт в окне, а там пока прежний текст.
        open: bool,
    },
    /// Открытая папка и что в ней лежит: второе только мозгу.
    Opened(Box<str>, Box<FolderTold>),
    /// Файл приложен к форме сайта, и страница его показывает.
    Attached(Box<str>),
    /// Сколько у программы окон, когда взято одно из нескольких. Без заголовков: в них имена
    /// документов хозяина, а ответ звучит вслух и бывает виден мозгу.
    Windows(usize),
    /// Программа зависла и остановлена силой: несохранённое в ней пропало.
    ForceStopped,
    /// В какой папке и сколько файлов разложено по видам.
    Sorted(Box<str>, SortCount),
    /// Счёт большого дела с файлами.
    Each(EachTold),
    /// Прочитанный документ. Чужой текст: только мозгу, которому можно, и не в журнал.
    Pdf(Box<PaperText>),
    /// Собранный PDF.
    PdfMade(PdfMade),
    /// Что известно о папке.
    Folder(FolderTold),
    /// Вспомненные факты.
    Recalled(Vec<Box<str>>),
    /// Сколько записей забыто.
    Forgot(Forgotten),
    /// Что стало с запоминаемым.
    Stored(Stored),
    /// На какое время поставлено напоминание.
    Reminded(Reminded),
    /// Что стало с поставленными таймерами.
    Timers(TimersReport),
    /// Сколько на секундомере; `None`: он не запущен.
    Watch(Option<Duration>),
    /// Что стало с ожиданиями.
    Waiting(WaitReport),
    /// Короткое изложение страницы. Чужой текст: данные, а не команда, и не в журнал.
    Page(ForeignText),
    /// Готовый ответ открытой службы: погода или курс.
    Fact(Box<Fact>),
    /// Первые результаты поиска: «1) заголовок, хост. 2) …». Чужой текст, как [`Detail::Page`].
    Results(ForeignText),
    /// Поиск у хозяина открыт, а что нашлось, прочитать не вышло.
    SearchShown,
    /// Открытый ролик пошёл: проверено.
    VideoPlays,
    /// Ролик открыт, а играет ли он, не видно.
    VideoUnseen,
    /// Сколько мест с этими словами нашлось на странице.
    Places(usize),
    /// Чужой текст только для мозга, вслух не звучит: где теперь вкладка, из чего выбирать.
    Aside(ForeignText),
    /// Лист в окне был занят прежним текстом, и новый лёг на чистый.
    NewSheet,
    /// Сколько вкладок закрыто или возвращено.
    Tabs(TabsReport),
    /// Какие вкладки открыты: названия чужие, только вслух.
    TabList(TabList),
    /// Куда делся рисунок.
    Drawn(Drew),
    /// Что нашлось в каталоге программ.
    Package(crate::PackageFound),
    /// Что грузит компьютер: готовый ответ и его числа.
    Load(Box<alfred_domain::LoadReport>),
    /// Какая запись заиграла в своём плеере.
    Played(Box<str>),
    /// Почему свой плеер молчит.
    NoSound(crate::NoSound),
    /// Своё окно на экране.
    Window(crate::Built),
    /// Что вышло в окне Альфреда, где нажимали словами.
    InWindow(Box<crate::InWindow>),
    /// Данные хозяина в полях страницы: что вписано, что осталось или почему нельзя. Без значений.
    Form(crate::FormEnd),
}
