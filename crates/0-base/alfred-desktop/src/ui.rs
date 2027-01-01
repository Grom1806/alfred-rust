//! Руки внутри программ: найти элемент окна и нажать его (UI Automation).
//!
//! Нажатие может повиснуть: модальный диалог «Сохранить изменения?» не отпускает вызов,
//! пока хозяин не ответит (в старом Альфреде это стоило ~1 минуты хода). Поэтому у каждого
//! действия есть предел времени, а [`InvokeOutcome::TimedOut`] значит «вызов передан и ещё
//! идёт в фоне»: вызывающий НЕ заблокирован и может продолжать ход.

use std::ops::Range;
use std::time::Duration;

use alfred_domain::{Held, MouseDo, WindowRef};

use crate::{
    Content, ContentLimits, DesktopError, ElementState, FieldText, OpenText, Patterns, Properties,
    PropertyLimits, UiActed, UiOp, UiRect,
};

/// Вид элемента интерфейса (грубо, по типу управления UI Automation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiRole {
    /// Кнопка.
    Button,
    /// Поле ввода.
    Edit,
    /// Пункт меню.
    MenuItem,
    /// Элемент списка.
    ListItem,
    /// Вкладка.
    Tab,
    /// Флажок.
    CheckBox,
    /// Ссылка.
    Hyperlink,
    /// Выпадающий список с полем.
    ComboBox,
    /// Переключатель из группы.
    RadioButton,
    /// Ветка дерева.
    TreeItem,
    /// Подпись или текст.
    Text,
    /// Документ или область содержимого.
    Document,
    /// Число: ползунок или поле со стрелками.
    Number,
    /// Всё остальное.
    Other,
}

impl UiRole {
    /// Это нажимают или заполняют. Текст, документ и «прочее» только показывают.
    #[must_use]
    pub const fn is_control(self) -> bool {
        !matches!(self, Self::Text | Self::Document | Self::Other)
    }
}

/// Что искать в окне.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiQuery {
    /// Часть имени в нормальной форме (см. [`normalize`]); пустая — любое имя.
    /// Собирать через [`UiQuery::new`], он нормализует сам.
    pub name: Box<str>,
    /// Нужный вид элемента; `None` — любой.
    pub role: Option<UiRole>,
}

impl UiQuery {
    /// Запрос по части имени (без учёта регистра, `&` и «…») и, возможно, по виду.
    pub fn new(name: &str, role: Option<UiRole>) -> Self {
        let mut buf = String::new();
        normalize_into(name, &mut buf);
        Self {
            name: buf.into_boxed_str(),
            role,
        }
    }

    /// Подходит ли элемент. `scratch` — буфер для переиспользования между элементами,
    /// чтобы обход двух тысяч элементов не выделял память на каждый.
    pub fn matches(&self, name: &str, role: UiRole, scratch: &mut String) -> bool {
        if self.role.is_some_and(|want| want != role) {
            return false;
        }
        if self.name.is_empty() {
            return true;
        }
        normalize_into(name, scratch);
        scratch.contains(&*self.name)
    }
}

/// Нормальная форма имени: нижний регистр, без `&` (ускорителей меню) и «…»,
/// пробелы схлопнуты. Так «&Файл», «Файл…» и «файл» — одно и то же.
pub fn normalize(name: &str) -> String {
    let mut buf = String::new();
    normalize_into(name, &mut buf);
    buf
}

fn normalize_into(name: &str, out: &mut String) {
    out.clear();
    let mut gap = false;
    for c in name.chars() {
        if c == '&' || c == '…' {
            continue;
        }
        if c.is_whitespace() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        out.extend(c.to_lowercase());
    }
}

/// С этого числа начинается личность элемента, которому программа своего номера не дала (она
/// рассказывает о себе через старый MSAA). У настоящих номеров первое число положительное.
const NO_NUMBER: i32 = -1;

/// Личность элемента без номера: вид и место на экране. Без места её нет: такой элемент не виден, и
/// нажатие по нему было бы вслепую.
#[must_use]
pub fn id_by_place(role: UiRole, rect: Option<UiRect>) -> Option<Box<[i32]>> {
    let r = rect?;
    Some([NO_NUMBER, role as i32, r.left, r.top, r.right, r.bottom].into())
}

/// Найденный элемент. Позже ищется заново по `runtime_id` в том же окне.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiElement {
    /// Идентификатор UI Automation на время жизни элемента или [`id_by_place`].
    pub runtime_id: Box<[i32]>,
    /// Имя как отдала программа (не нормализованное).
    pub name: Box<str>,
    /// Вид элемента.
    pub role: UiRole,
    /// Доступен ли элемент (серые кнопки не нажать).
    pub enabled: bool,
    /// `AutomationId`: стабильный между запусками, по нему элемент берётся напрямую.
    /// Пусто, если программа его не задала.
    pub automation_id: Box<str>,
    /// Прямоугольник на экране, если элемент его отдал.
    pub rect: Option<UiRect>,
    /// Какие образцы поддерживает элемент (из кэша, без обращения к программе).
    pub patterns: Patterns,
    /// Лежит в меню или диалоге поверх самого окна.
    pub over: bool,
}

/// Чем кончается отказ нажать выключенное.
pub const SWITCHED_OFF: &str = "элемент сейчас выключен";

/// Отказ рук: программа запущена от администратора, и Windows не даёт ни читать её окно, ни
/// нажимать в нём. Сколько ни пробуй, другого пути тут нет.
pub const ELEVATED: &str = "окно с повышенными правами";

/// Отказ помощника с правами администратора: систему и защиту он не закрывает.
pub const ADMIN_GUARD: &str = "это часть Windows или защита, её окна я не закрываю";

/// Он же: консоль или установщик на просьбу закрыться не ответили, а силой их не останавливаем.
pub const ADMIN_WORKING: &str =
    "программа с правами администратора занята, а останавливать её посреди работы нельзя";

/// Программа администратора не закрылась по просьбе. Остановка стёрла бы несохранённое, поэтому она
/// только по слову хозяина.
pub const ADMIN_SILENT: &str =
    "она занята или зависла. Скажите «закрой силой» и её имя: остановлю, но несохранённое пропадёт";

/// Отказ рук: посреди работы мышь взял хозяин. Остаток плана писался под окно, где он теперь сам.
pub const MOUSE_TAKEN: &str = "вы взяли мышь, остановился";

/// Отказ рук: личное окно самого Альфреда, код входа из почты или данные хозяина. Мозг его не видит
/// ни при каком доступе, а нажимает и пишет в нём только хозяин. Другого пути тут тоже нет.
pub const OWN_PRIVATE: &str = "это личное окно Альфреда, его видит и нажимает только хозяин";

impl UiElement {
    /// Элемент без дополнительных сведений: образцы не известны, поэтому считаются любыми
    /// ([`Patterns::ALL`]) и нужный отбирается самим действием.
    pub fn new(runtime_id: Box<[i32]>, name: &str, role: UiRole, enabled: bool) -> Self {
        Self {
            runtime_id,
            name: name.into(),
            role,
            enabled,
            automation_id: Box::default(),
            rect: None,
            patterns: Patterns::ALL,
            over: false,
        }
    }

    /// Дала ли программа этому элементу свой номер.
    #[must_use]
    pub fn numbered(&self) -> bool {
        self.runtime_id.first() != Some(&NO_NUMBER)
    }
}

/// Элемент в фокусе: имя и вид (значение не читается).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focused {
    /// Имя элемента как отдала программа.
    pub name: Box<str>,
    /// Вид элемента.
    pub role: UiRole,
}

/// Куда сейчас идёт набор в окне впереди.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputAt {
    /// В поле, лист, список или место, о котором программа ничего особенного не говорит.
    #[default]
    Place,
    /// На кнопку или флажок посреди окна.
    Button,
    /// На кнопку панели инструментов: буквы там пропадают, а `Enter` нажимает её ещё раз.
    Bar,
    /// В меню: буква выбирает его пункт и сразу выполняет.
    Menu,
}

/// Чем кончилось действие над элементом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvokeOutcome {
    /// Действие выполнено в срок.
    Done,
    /// Выполнено, и над окном открылся модальный диалог. Видна только длина заголовка:
    /// сам текст в журнал не идёт.
    DialogOpened {
        /// Длина заголовка диалога в символах.
        title_len: usize,
    },
    /// Срок вышел: вызов передан и ещё идёт в фоне (скорее всего, его держит модальный
    /// диалог). Вызывающий не заблокирован.
    TimedOut,
}

/// Руки внутри программ. Реализация потокобезопасна; ни один метод не ждёт дольше срока.
///
/// Значений по умолчанию нет ни у одного метода: обёртка, забывшая вызов, молча отвечала бы за
/// настоящее окно «не знаю» и выключала бы проверки. Пусть лучше не соберётся.
pub trait UiHands: Send + Sync {
    /// Элементы окна, подходящие под запрос. Пусто — не найдено, несколько — неоднозначно.
    fn find(&self, window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError>;

    /// Что лежит внутри элемента `el` по дереву самой программы, не дольше `deadline`. Рамка этого
    /// не скажет: всплывшее окно браузера накрывает страницу и приходит вместе с его окном, но
    /// странице не принадлежит.
    fn inside(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError>;

    /// Что есть у самой программы, кроме содержимого её страниц и документов: кнопки, вкладки, поля и
    /// подписи (сами документы в списке стоят, а внутри них не смотрят). У браузера это сотня мест
    /// вместо тысяч, поэтому каждый раз читается заново. Внутрь кнопок и полей не заглядывает: там их
    /// же надписи. Окон поверх этого окна здесь нет. Ошибка значит «так не прочесть, спросите всё».
    fn outside_documents(&self, window: WindowRef) -> Result<Vec<UiElement>, DesktopError>;

    /// Что внутри `el` видно на экране сейчас, и все поля ввода внутри него, даже за краем: по полю
    /// пароля или сообщения узнаётся страница, которую мозгу не показывают. Большую страницу
    /// программа так отдаёт в несколько раз быстрее, чем целиком ([`Self::inside`]). Ошибка значит
    /// «так не прочесть, спросите всё».
    fn in_view(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError>;

    /// Нажать элемент (invoke / переключить / выбрать), не дольше `deadline`.
    fn invoke(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError>;

    /// Прочитано ли окно `window` в последний раз не целиком (слишком много элементов или
    /// программа отвечала долго): тогда «не нашёл» ещё не значит «нет».
    fn partial(&self, window: WindowRef) -> bool;

    /// Записать текст в поле значением (без набора клавиш и без кражи фокуса).
    fn set_text(
        &self,
        window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError>;

    /// Значение элемента, который сейчас в фокусе, если он отдаёт его (`ValuePattern`).
    /// `None` — прочитать нельзя (нет образца, поле пароля, нет фокуса): тогда набранный
    /// текст остаётся слабо подтверждённым.
    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError>;

    /// Стоит ли фокус на поле пароля. Не смогли узнать - считаем, что да (пароль не печатаем).
    fn focused_is_password(&self) -> Result<bool, DesktopError>;

    /// Вопрос внутри самого окна (браузерные и магазинные программы не открывают для него
    /// отдельное окно): надписи и кнопки диалога, в котором стоит фокус. `None` — фокус не в
    /// диалоге.
    fn dialog_in_focus(&self) -> Result<Option<Vec<Focused>>, DesktopError>;

    /// Элемент, который сейчас в фокусе: имя и вид для контекста мозга. `None` — фокуса нет или
    /// это поле пароля (пароли не читаем никогда).
    fn focused_element(&self) -> Result<Option<Focused>, DesktopError>;

    /// Стоит ли фокус в ячейке таблицы. Во время набора в ней фокус уходит в строку правки.
    fn focused_is_cell(&self) -> Result<bool, DesktopError>;

    /// Идентификатор элемента в фокусе (`runtime_id`): им сверяют, что фокус действительно
    /// на нужном поле, прежде чем выделять всё и печатать. `None` — не прочитать (в том числе
    /// поле пароля): тогда набор клавишами не начинают.
    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError>;

    /// Куда сейчас идёт набор: туда, где пишут, на кнопку панели или в открытое меню.
    fn input_at(&self) -> Result<InputAt, DesktopError>;

    /// Вернуть набор туда, где он был в окне `window` до последнего нажатия этими руками (место они
    /// запоминают сами). Кнопка панели, нажатая через UI Automation, бывает забирает его себе, чего
    /// от щелчка мыши не бывает. `false`: возвращать некуда или программа не послушалась.
    fn input_back(&self, window: WindowRef) -> Result<bool, DesktopError>;

    /// Щёлкнуть в середину поля, только если под ней всё ещё оно само (или поле внутри его
    /// рамки): иначе отказ. Окно впереди и мышь хозяина проверяются, как при рисовании.
    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError>;

    /// Стоит ли фокус в поле ввода внутри этой рамки: после щелчка фокус берёт внутренний
    /// элемент с другим идентификатором. Не прочитать, список без ввода или пароль — нет.
    fn input_focused_within(&self, area: UiRect) -> bool;

    /// Умеет ли реализация отправить это сочетание клавиш (`Ctrl+Shift+S`). Ничего не
    /// отправляет: так исполнитель решает, идти ли по горячей клавише, до записи намерения.
    fn can_send_keys(&self, chord: &str) -> bool;

    /// Отправить сочетание клавиш окну `window`, которое обязано быть впереди: клавиши идут
    /// в окно впереди, а чужому окну их отправлять нельзя. Фокус не меняет.
    ///
    /// Ошибка значит «ничего не нажато» (окно не впереди, сочетание не разобрано); отпущенными
    /// остаются все клавиши, даже если система приняла ввод не целиком. Это самый быстрый путь
    /// к действию из карты программы.
    fn send_keys(&self, window: WindowRef, chord: &str) -> Result<(), DesktopError>;

    /// Умеет ли реализация отправить цепочку сочетаний пакета программы (`ctrl+k s`, голая
    /// клавиша `c`, знаки `ctrl+slash`). Голые клавиши опасны для поля ввода, поэтому этот путь
    /// только для окна впереди с известным пакетом команд.
    fn can_send_sequence(&self, sequence: &str) -> bool;

    /// Отправить цепочку сочетаний окну `window`, которое обязано быть впереди. Ошибка значит
    /// «ничего не нажато»: цепочка проверяется целиком до первой клавиши. Фокус не меняет.
    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError>;

    /// Универсальное действие над элементом: переключить, выбрать, раскрыть, записать значение,
    /// сфокусировать, прокрутить. Возвращает состояние, прочитанное сразу после действия.
    /// Нет нужного образца у элемента — [`DesktopError::UiUnsupported`] (вызывающий решает,
    /// идти ли клавишами).
    fn act(
        &self,
        window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError>;

    /// Прочитать состояние элемента, ничего не меняя.
    fn read(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<ElementState, DesktopError>;

    /// Состояние многих элементов разом, в том же порядке: включено ли, выбрано ли, что вписано.
    /// Спрашиваются элементы уже прочитанного окна, заново оно ради этого не читается. `None`: не
    /// успели за `budget`, элемента нет или программа молчит; пустой список: молчит вся. Пароль не
    /// читается, поле выше строки тоже: там целый документ.
    fn states(
        &self,
        window: WindowRef,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>>;

    /// Взять элемент напрямую по `AutomationId` (без обхода дерева): самый быстрый путь к
    /// кнопке, которую карта программы уже знает. `Ok(None)` — такого нет в окне.
    fn find_by_id(
        &self,
        window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError>;

    /// Что лежит в окне: фигуры, картинки, таблицы, абзацы, элементы списков, выделение. Только
    /// чтение, не дольше `deadline` и не больше пределов `limits`; пароли и значения полей не
    /// читаются.
    ///
    /// Условие: вызывающий обязан сначала проверить `alfred_app_maps::may_capture` для программы
    /// окна. Имена объектов — это текст из окна, а личные программы не читаются вовсе; сами
    /// руки программу не проверяют.
    fn content(
        &self,
        window: WindowRef,
        limits: ContentLimits,
        deadline: Duration,
    ) -> Result<Content, DesktopError>;

    /// Выделенный в окне текст, а без выделения весь открытый документ, не длиннее `max_chars`
    /// знаков (`TextPattern`). `None`: окно текста не отдаёт. Поля паролей не читаются никогда.
    /// Звать только по прямой просьбе хозяина и только для неличных окон.
    ///
    /// `document`: читать его, а не то, что в фокусе, и не первый документ окна: у браузера поверх
    /// страницы бывает документ расширения.
    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError>;

    /// Весь текст поля, в котором хозяин пишет: того, что в фокусе, а если фокус не в тексте, то
    /// первого документа окна. Только поле, которое программа сама называет изменяемым.
    ///
    /// # Errors
    /// [`DesktopError::UiUnsupported`]: такого поля в окне нет; [`DesktopError::Refused`] с причиной:
    /// [`crate::TOO_LONG`], [`crate::READ_ONLY`].
    fn field_text(&self, window: WindowRef, deadline: Duration) -> Result<FieldText, DesktopError>;

    /// Выделить в поле кусок `cut` (байты в `field.text`) и поставить туда ввод; пустой кусок ставит
    /// курсор. Успех только если поле ещё в точности такое, как прочитано, и выделено ровно это.
    ///
    /// # Errors
    /// [`DesktopError::Refused`] с [`crate::CHANGED`], если текст уже другой.
    fn select_piece(
        &self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
        deadline: Duration,
    ) -> Result<(), DesktopError>;

    /// Только выделенное хозяином в `document`, не длиннее `max_chars` знаков. `None`: ничего не
    /// выделено; сам документ тогда не читается, у длинной статьи это заметное время. Условия те же,
    /// что у [`UiHands::open_text`].
    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError>;

    /// Свойства выделенного объекта: поля окна как пары «подпись: значение» (см.
    /// [`crate::Properties`]). Звать, когда на холсте что-то выделено. Только чтение, пароли не
    /// читаются, не дольше `deadline`.
    ///
    /// Условие то же, что у [`UiHands::content`]: вызывающий обязан сначала проверить
    /// `alfred_app_maps::may_capture`; сами руки программу не проверяют.
    fn properties(
        &self,
        window: WindowRef,
        limits: PropertyLimits,
        deadline: Duration,
    ) -> Result<Properties, DesktopError>;

    /// Нажать точку экрана сообщением самому окну `window`: курсор хозяина не двигается. Точка обязана
    /// принадлежать этому окну. Успех значит лишь, что сообщение ушло.
    fn tap(&self, window: WindowRef, point: (i32, i32)) -> Result<(), DesktopError>;

    /// Провести мышью с нажатой левой кнопкой по точкам экрана в окне `window`, которое обязано
    /// быть впереди и не закрыто в этих точках. `stop` смотрится на каждой порции: кнопка
    /// отпускается сразу, как и при любом вмешательстве хозяина. Курсор возвращается на место.
    /// Оборвалось уже после нажатия: [`DesktopError::Broken`].
    fn drag(
        &self,
        window: WindowRef,
        path: &[(i32, i32)],
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError>;

    /// Свободная мышь в окне `window`: щелчок, двойной, правая, протяжка чего угодно, наведение и
    /// колесо. Условия те же, что у [`UiHands::drag`], только своё меню или список поверх окна чужим
    /// не считается. Успех значит лишь, что ввод ушёл; что вышло, видно по окну.
    fn mouse(
        &self,
        window: WindowRef,
        job: &MouseJob<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let _ = (window, job, stop);
        Err(DesktopError::UiUnsupported)
    }

    /// Начало (`true`) и конец (`false`) хода: пока ход идёт, реализация может слушать события
    /// окон, чтобы кэш снимков не устаревал. Вне хода никаких подписок: покой остаётся бесплатным.
    fn turn_events(&self, on: bool);
}

/// Работа свободной мыши в точках экрана.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseJob<'a> {
    /// Что сделать.
    pub act: MouseDo,
    /// Какие клавиши держать.
    pub held: Held,
    /// Точки экрана: одна, а у протяжки путь.
    pub path: &'a [(i32, i32)],
}

impl<U: UiHands + ?Sized> UiHands for &U {
    fn mouse(
        &self,
        window: WindowRef,
        job: &MouseJob<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        (**self).mouse(window, job, stop)
    }
    fn tap(&self, window: WindowRef, point: (i32, i32)) -> Result<(), DesktopError> {
        (**self).tap(window, point)
    }
    fn drag(
        &self,
        window: WindowRef,
        path: &[(i32, i32)],
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        (**self).drag(window, path, stop)
    }
    fn find(&self, window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError> {
        (**self).find(window, query)
    }
    fn invoke(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        (**self).invoke(window, el, deadline)
    }
    fn partial(&self, window: WindowRef) -> bool {
        (**self).partial(window)
    }
    fn set_text(
        &self,
        window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        (**self).set_text(window, el, text, deadline)
    }
    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        (**self).focused_value()
    }
    fn focused_element(&self) -> Result<Option<Focused>, DesktopError> {
        (**self).focused_element()
    }
    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        (**self).focused_is_password()
    }
    fn dialog_in_focus(&self) -> Result<Option<Vec<Focused>>, DesktopError> {
        (**self).dialog_in_focus()
    }
    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        (**self).click_field(window, el, stop)
    }
    fn input_at(&self) -> Result<InputAt, DesktopError> {
        (**self).input_at()
    }

    fn input_back(&self, window: WindowRef) -> Result<bool, DesktopError> {
        (**self).input_back(window)
    }

    fn input_focused_within(&self, area: UiRect) -> bool {
        (**self).input_focused_within(area)
    }
    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        (**self).focused_is_cell()
    }
    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        (**self).focused_runtime_id()
    }
    fn can_send_keys(&self, chord: &str) -> bool {
        (**self).can_send_keys(chord)
    }
    fn send_keys(&self, window: WindowRef, chord: &str) -> Result<(), DesktopError> {
        (**self).send_keys(window, chord)
    }
    fn can_send_sequence(&self, sequence: &str) -> bool {
        (**self).can_send_sequence(sequence)
    }
    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError> {
        (**self).send_sequence(window, sequence)
    }
    fn act(
        &self,
        window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError> {
        (**self).act(window, el, op, deadline)
    }
    fn read(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<ElementState, DesktopError> {
        (**self).read(window, el, deadline)
    }
    fn states(
        &self,
        window: WindowRef,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>> {
        (**self).states(window, all, budget)
    }
    fn find_by_id(
        &self,
        window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError> {
        (**self).find_by_id(window, automation_id)
    }
    fn content(
        &self,
        window: WindowRef,
        limits: ContentLimits,
        deadline: Duration,
    ) -> Result<Content, DesktopError> {
        (**self).content(window, limits, deadline)
    }
    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        (**self).open_text(window, document, max_chars, deadline)
    }
    fn field_text(&self, window: WindowRef, deadline: Duration) -> Result<FieldText, DesktopError> {
        (**self).field_text(window, deadline)
    }
    fn select_piece(
        &self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
        deadline: Duration,
    ) -> Result<(), DesktopError> {
        (**self).select_piece(window, field, cut, deadline)
    }
    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        (**self).selected_text(window, document, max_chars, deadline)
    }
    fn inside(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        (**self).inside(window, el, deadline)
    }
    fn outside_documents(&self, window: WindowRef) -> Result<Vec<UiElement>, DesktopError> {
        (**self).outside_documents(window)
    }
    fn in_view(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        (**self).in_view(window, el, deadline)
    }

    fn properties(
        &self,
        window: WindowRef,
        limits: PropertyLimits,
        deadline: Duration,
    ) -> Result<Properties, DesktopError> {
        (**self).properties(window, limits, deadline)
    }
    fn turn_events(&self, on: bool) {
        (**self).turn_events(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_folds_case_accelerators_and_spaces() {
        assert_eq!(normalize("  &Файл…  "), "файл");
        assert_eq!(normalize("Save   As"), "save as");
    }

    #[test]
    fn query_matches_by_contains_and_role() {
        let q = UiQuery::new("фай", Some(UiRole::MenuItem));
        let mut s = String::new();
        assert!(q.matches("&Файл", UiRole::MenuItem, &mut s));
        assert!(!q.matches("&Файл", UiRole::Button, &mut s));
        assert!(!q.matches("Правка", UiRole::MenuItem, &mut s));
    }

    /// Кнопка, которой программа не дала номера, не пропадает: её личность это вид и место.
    #[test]
    fn an_element_without_a_number_is_known_by_its_place() {
        let at = |left| {
            Some(UiRect {
                left,
                top: 10,
                right: left + 30,
                bottom: 40,
            })
        };
        let id = |role, rect| id_by_place(role, rect).unwrap_or_default();
        assert_eq!(id(UiRole::Button, at(5)), id(UiRole::Button, at(5)));
        assert_ne!(id(UiRole::Button, at(5)), id(UiRole::Button, at(35)));
        assert_ne!(id(UiRole::Button, at(5)), id(UiRole::Edit, at(5)));
        assert_eq!(id_by_place(UiRole::MenuItem, None), None, "не на экране");
        let el = |id| UiElement::new(id, "Жирный", UiRole::Button, true);
        assert!(!el(id(UiRole::Button, at(5))).numbered());
        assert!(el([42, 7].into()).numbered());
    }
}
