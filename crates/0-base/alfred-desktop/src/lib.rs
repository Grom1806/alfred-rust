//! Граница рабочего стола.
//!
//! Всё, что Альфред делает с окнами, идёт через типаж [`Desktop`]. Ядро не знает,
//! настоящая это Windows или поддельный стол из тестов: так проверки быстрые,
//! детерминированные и не трогают окна хозяина.
//!
//! Настоящая реализация для Windows появится отдельным модулем за `cfg(windows)`;
//! только в нём будет `unsafe`, с описанными условиями безопасности.

mod content;
mod error;
mod explore;
mod eyes;
mod fake;
mod field;
mod guard;
mod ops;
mod program_facts;
mod props;
mod snapshot;
mod text;
mod title;
mod ui;
mod window_class;

pub use content::{
    Content, ContentCut, ContentItem, ContentKind, ContentLimits, NAME_CHARS, OpenText, clip_name,
};
pub use error::{DesktopError, PART_DONE};
pub use explore::{
    ExploreLimits, Explored, FakeExplore, Info, Kind, Stop, Sub, Tree, UiExplore, Via, danger_name,
    lists_documents, past_name, section_key, walk,
};
pub use eyes::{WindowEyes, WindowFrame};
pub use fake::{
    BackgroundScript, CloseScript, FakeDesktop, FakeRoom, FakeUiHands, LaunchScript, Moused,
    NewSheet, PageTab, UiScript,
};
pub use field::{CHANGED, FIELD_CHARS, FieldText, READ_ONLY, TOO_LONG, one_break};
pub use guard::{AfterStep, MEMORY_GROWTH_LIMIT, Wait, after_step, look_until};
pub use ops::{ElementState, ExpandState, Patterns, Standing, ToggleState, UiActed, UiOp, UiRect};
pub use program_facts::{AutomationClass, ProgramFacts};
pub use props::{Properties, Property, PropertyLimits, RawField, VALUE_CHARS, pair_properties};
pub use snapshot::{FakeSnapshot, RawNode, SnapshotLimits, UiSnapshot};
pub use text::TextLine;
pub use title::names_file;
pub use ui::{
    ADMIN_GUARD, ADMIN_SILENT, ADMIN_WORKING, ELEVATED, Focused, InputAt, InvokeOutcome,
    MOUSE_TAKEN, MouseJob, OWN_PRIVATE, SWITCHED_OFF, UiElement, UiHands, UiQuery, UiRole,
    id_by_place, normalize,
};
pub use window_class::{DIALOG, SYSTEM_DIALOGS, is_console, is_desktop_surface, is_shell_surface};

use alfred_domain::{AppId, LaunchRef, WindowCmd, WindowRef, WindowState};

/// Чем кончилось закрытие программы, у которой нет видимых окон (трей, фон).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundClose {
    /// Процессов программы нет: закрывать нечего.
    NotRunning,
    /// Все процессы программы, которые можно закрыть, ушли.
    Closed,
    /// Программа в ответ о чём-то спрашивает («Сохранить изменения?») и осталась.
    Asks,
    /// Что-то осталось (повышенные права, чужой пользователь, отказ системы).
    Survived,
}

/// Что ответил помощник с правами администратора ([`Desktop::close_as_admin`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminHelp {
    /// Помочь нечем: программа без прав администратора, помощник не поставлен или не взялся.
    None,
    /// Окну ушла просьба закрыться.
    Asked,
    /// Зависшая программа остановлена.
    Stopped,
    /// Такое он не закрывает ни по чьей просьбе: почему, словами для хозяина.
    Refused(&'static str),
}

/// Насколько окно отзывчиво: ответ на пустое сообщение (`WM_NULL`) за `latency_ms`; `hung` —
/// система считает программу зависшей (или ответа не было за срок проверки).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Responsiveness {
    /// Сколько миллисекунд окно отвечало (при зависании — весь срок проверки).
    pub latency_ms: u64,
    /// Окно не отвечает.
    pub hung: bool,
}

/// Рука хозяина за время слежения. Только счёт: какие клавиши нажаты, не читается никогда.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OwnerHand {
    /// События клавиатуры: одно нажатие это два события, нажать и отпустить.
    pub keys: u32,
    /// Нажатия кнопок мыши. Движение и колесо не считаются.
    pub clicks: u32,
}

impl OwnerHand {
    /// Хозяин печатает. Одно событие это ещё отпускание клавиши, нажатой до начала дела
    /// (`Enter` после просьбы текстом).
    #[must_use]
    pub const fn typing(self) -> bool {
        self.keys >= 2
    }

    /// Печатал ли хозяин с того мига, как рука была `then`.
    #[must_use]
    pub const fn typed_since(self, then: Self) -> bool {
        self.keys.saturating_sub(then.keys) >= 2
    }
}

/// Что ядро умеет делать с рабочим столом.
///
/// Методы синхронные и короткие: ожидание и таймауты — забота исполнителя.
/// Реализация обязана быть потокобезопасной (`Send + Sync`).
///
/// Значений по умолчанию нет ни у одного метода: обёртка, забывшая вызов, молча отвечала бы за
/// настоящее окно «не знаю» и выключала бы проверки. Пусть лучше не соберётся.
pub trait Desktop: Send + Sync {
    /// Все видимые окна программы `app` (без свёрнутых в трей). Пусто — окон нет.
    fn find_app(&self, app: &AppId) -> Result<Vec<WindowRef>, DesktopError>;

    /// Запустить программу. Успех значит только «процесс создан», не «окно есть».
    fn open_app(&self, app: &AppId) -> Result<LaunchRef, DesktopError>;

    /// Окна, принадлежащие процессу запуска (чтобы узнать, что открылось не то).
    fn windows_of(&self, launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError>;

    /// Жив ли запущенный процесс. `None`: запуск ушёл через оболочку, и спросить не у кого.
    fn launch_alive(&self, launch: LaunchRef) -> Option<bool>;

    /// Процессы того же файла, что и у запуска, но работавшие ещё до него: такая программа держит
    /// один процесс на все окна, и новый лишь передаёт ей просьбу. Пусто: таких нет или не узнать.
    fn passed_to(&self, launch: LaunchRef) -> Vec<u32>;

    /// Посмотреть на окно заново: чьё оно и в каком состоянии.
    fn observe(&self, window: WindowRef) -> Result<WindowState, DesktopError>;

    /// Попросить окно закрыться (на Windows — `WM_CLOSE`). Не ждёт и не завершает процесс:
    /// программа сама решает, закрыться ли (может спросить «Сохранить?»). Успех значит
    /// «просьба доставлена», а не «окно закрылось». Окна уже нет — `WindowGone`.
    fn close(&self, window: WindowRef) -> Result<(), DesktopError>;

    /// То же для программы, запущенной от администратора: обычную просьбу Windows к ней не пускает.
    /// Просит маленький помощник, если хозяин его поставил. Звать только со слов хозяина у
    /// компьютера.
    fn close_as_admin(&self, window: WindowRef) -> AdminHelp;

    /// Остановить такую программу силой, если её окно после [`Desktop::close_as_admin`] зависло.
    /// Помощник сам смотрит на окно ещё несколько секунд. Правила те же.
    fn stop_hung_as_admin(&self, window: WindowRef) -> AdminHelp;

    /// Свернуть, развернуть или вывести окно вперёд. Возврат — просьба принята;
    /// результат проверяется заново через [`Desktop::observe`] и [`Desktop::foreground`].
    fn set_state(&self, window: WindowRef, cmd: WindowCmd) -> Result<(), DesktopError>;

    /// Где и каким окно стоит сейчас. `None`: окна нет или его место не читается.
    fn standing(&self, window: WindowRef) -> Option<Standing>;

    /// Вернуть окно туда, где оно стояло. Возврат: окно встало на место.
    fn stand_back(&self, window: WindowRef, was: &Standing) -> Result<(), DesktopError>;

    /// Окно, которое сейчас впереди и принимает ввод (для диалога — окно-владелец).
    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError>;

    /// Видимые диалоги процесса `pid`: окна с владельцем, которых нет среди окон
    /// [`Desktop::find_app`]. Так видно, что закрытию мешает вопрос программы.
    fn dialogs_of(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError>;

    /// Видимые диалоги Windows (класс [`DIALOG`]) всех программ, сверху вниз, не больше
    /// [`SYSTEM_DIALOGS`]. Так видно окно ошибки, которое закрыло чужое окно.
    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError>;

    /// Окно, куда сейчас идут клавиши, если оно ждёт ответа (вопрос, диалог): в нём `Enter`
    /// нажимает кнопку по умолчанию. [`Self::foreground`] вместо диалога отдаёт его владельца,
    /// поэтому класс и кнопки диалога видны только здесь. Без значения по умолчанию: обёртка,
    /// забывшая этот вызов, выключила бы защиту.
    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError>;

    /// Все видимые окна процесса `pid`: и обычные, и окна с владельцем (диалоги). Нужен, чтобы
    /// заметить окно, появившееся после нажатия, и закрыть именно его. Без значения по умолчанию:
    /// обёртка, забывшая вызов, закрывала бы чужие окна по пустому списку «до».
    fn process_windows(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError>;

    /// Рабочий набор памяти процесса, байт. `None` — узнать нельзя (нет доступа, не поддержано):
    /// предохранитель тогда память не сторожит. Без значения по умолчанию: обёртка, забывшая
    /// вызов, молча выключила бы предохранитель.
    fn process_memory(&self, pid: u32) -> Result<Option<u64>, DesktopError>;

    /// Напечатать текст там, где стоит курсор в окне впереди: клавиши Unicode, без буфера обмена.
    /// Возврат значит «ввод отправлен в очередь системы», не «текст появился»:
    /// появление проверяет вызывающий через [`UiHands::focused_value`].
    fn type_text(&self, text: &str) -> Result<(), DesktopError>;

    /// То же, но новая строка идёт как Shift+Enter: в переписке простой `Enter` отправил бы
    /// первую строку. Без значения по умолчанию: забытый вызов отправлял бы сообщения.
    fn type_unsent(&self, text: &str) -> Result<(), DesktopError>;

    /// Заголовок окна для контекста мозга. Чужой текст: мозгу он идёт только в помеченном блоке
    /// данных, в журнал не попадает.
    fn window_title(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError>;

    /// Программы, у которых сейчас есть видимое окно (только известные каталогу).
    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError>;

    /// Видимые окна от верхнего к нижнему, без рабочего стола и панели задач.
    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError>;

    /// Имя исполняемого файла окна строчными (`code.exe`): по нему выбирается пакет команд
    /// программы, какое бы имя ей ни дал индекс установленных.
    fn window_exe(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError>;

    /// Программа окна известна: она из каталога, из «Пуска» или её открыл сам Альфред. Переносной
    /// файл с незнакомым именем это `false`: что в нём делает клавиша, никто не знает.
    fn installed(&self, window: WindowRef) -> Result<bool, DesktopError>;

    /// Класс окна (`#32770` у диалогов): по нему, а не по словам заголовка, узнаются системные
    /// диалоги на любом языке Windows.
    fn window_class(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError>;

    /// Стоит ли окно само по себе, хотя построено как диалог: видимого хозяина нет, его можно
    /// свернуть, других окон программы оно не запирает. Так сделаны целые программы («Таблица
    /// символов»): это рабочее окно, а не вопрос. Не прочитать: нет.
    fn stands_alone(&self, window: WindowRef) -> bool;

    /// Подсказка версии программы окна (размер и время exe-файла): по ней карты понимают, что
    /// программа обновилась. Пустая — не узнать.
    fn version_hint(&self, window: WindowRef) -> Box<str>;

    /// Закрывает ли окно весь экран без рамки и без обычного «развёрнуто»: так стоят игра,
    /// видео и показ слайдов. Рабочий стол не в счёт.
    fn fills_screen(&self, window: WindowRef) -> Result<bool, DesktopError>;

    /// Отвечает ли окно: короткая проверка без ожидания зависшей программы. Нужна, чтобы пачки
    /// ввода не шли быстрее, чем программа успевает их разбирать.
    fn responsiveness(&self, window: WindowRef) -> Result<Responsiveness, DesktopError>;

    /// Работает ли программа без видимых окон (приложение в трее, скрытое окно). Только чтение.
    fn background_running(&self, app: &AppId) -> Result<bool, DesktopError>;

    /// Номера работающих процессов программы, с окнами или без. Пусто: не работает или не узнать.
    fn processes(&self, app: &AppId) -> Vec<u32>;

    /// Закрыть программу без видимых окон: просьба закрыться всем её окнам, в том числе скрытым,
    /// одно ограниченное ожидание, и только если процесс остался и ни о чём не спрашивает, завершить
    /// собственные процессы этой программы (никогда системные, чужие и самого Альфреда). Блокирует
    /// на две секунды, а пока программа пишет на диск, до двенадцати.
    fn close_background(&self, app: &AppId) -> Result<BackgroundClose, DesktopError>;

    /// Начать (`true`) или кончить (`false`) слежение за рукой хозяина. Счёт начинается с нуля.
    fn watch_hand(&self, on: bool);

    /// Что хозяин нажал с начала слежения; ввод самого Альфреда не считается. `None`: слежения
    /// нет, и о руке хозяина ничего не известно.
    fn owner_hand(&self) -> Option<OwnerHand>;
}

impl<D: Desktop + ?Sized> Desktop for &D {
    fn find_app(&self, app: &AppId) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).find_app(app)
    }
    fn open_app(&self, app: &AppId) -> Result<LaunchRef, DesktopError> {
        (**self).open_app(app)
    }
    fn windows_of(&self, launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).windows_of(launch)
    }
    fn launch_alive(&self, launch: LaunchRef) -> Option<bool> {
        (**self).launch_alive(launch)
    }
    fn passed_to(&self, launch: LaunchRef) -> Vec<u32> {
        (**self).passed_to(launch)
    }
    fn observe(&self, window: WindowRef) -> Result<WindowState, DesktopError> {
        (**self).observe(window)
    }
    fn close(&self, window: WindowRef) -> Result<(), DesktopError> {
        (**self).close(window)
    }
    fn close_as_admin(&self, window: WindowRef) -> AdminHelp {
        (**self).close_as_admin(window)
    }
    fn stop_hung_as_admin(&self, window: WindowRef) -> AdminHelp {
        (**self).stop_hung_as_admin(window)
    }
    fn set_state(&self, window: WindowRef, cmd: WindowCmd) -> Result<(), DesktopError> {
        (**self).set_state(window, cmd)
    }
    fn standing(&self, window: WindowRef) -> Option<Standing> {
        (**self).standing(window)
    }
    fn stand_back(&self, window: WindowRef, was: &Standing) -> Result<(), DesktopError> {
        (**self).stand_back(window, was)
    }
    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError> {
        (**self).foreground()
    }
    fn dialogs_of(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).dialogs_of(pid)
    }
    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).system_dialogs()
    }
    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError> {
        (**self).front_dialog()
    }
    fn process_windows(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).process_windows(pid)
    }
    fn process_memory(&self, pid: u32) -> Result<Option<u64>, DesktopError> {
        (**self).process_memory(pid)
    }
    fn type_text(&self, text: &str) -> Result<(), DesktopError> {
        (**self).type_text(text)
    }
    fn type_unsent(&self, text: &str) -> Result<(), DesktopError> {
        (**self).type_unsent(text)
    }
    fn window_title(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        (**self).window_title(window)
    }
    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError> {
        (**self).open_apps()
    }
    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError> {
        (**self).stacked()
    }
    fn window_exe(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        (**self).window_exe(window)
    }
    fn installed(&self, window: WindowRef) -> Result<bool, DesktopError> {
        (**self).installed(window)
    }
    fn window_class(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        (**self).window_class(window)
    }
    fn stands_alone(&self, window: WindowRef) -> bool {
        (**self).stands_alone(window)
    }
    fn version_hint(&self, window: WindowRef) -> Box<str> {
        (**self).version_hint(window)
    }
    fn fills_screen(&self, window: WindowRef) -> Result<bool, DesktopError> {
        (**self).fills_screen(window)
    }
    fn responsiveness(&self, window: WindowRef) -> Result<Responsiveness, DesktopError> {
        (**self).responsiveness(window)
    }
    fn background_running(&self, app: &AppId) -> Result<bool, DesktopError> {
        (**self).background_running(app)
    }
    fn processes(&self, app: &AppId) -> Vec<u32> {
        (**self).processes(app)
    }
    fn close_background(&self, app: &AppId) -> Result<BackgroundClose, DesktopError> {
        (**self).close_background(app)
    }
    fn watch_hand(&self, on: bool) {
        (**self).watch_hand(on);
    }
    fn owner_hand(&self) -> Option<OwnerHand> {
        (**self).owner_hand()
    }
}
