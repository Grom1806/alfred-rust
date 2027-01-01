//! UI Automation: найти элемент окна и подействовать на него. Весь COM и `unsafe` рук живёт здесь;
//! безопасная обёртка с потоками и сроками — в `hands.rs`.
//!
//! Правила:
//! - объект [`Uia`] создаётся в рабочем потоке и там же умирает (COM-квартира MTA,
//!   `CoInitializeEx` один раз на поток, `CoUninitialize` в `Drop`): один тёплый экземпляр на
//!   поток, а не новый на каждый вызов;
//! - фокус не воруем: `SetFocus` только по явной операции [`UiOp::Focus`] и чтобы вернуть ввод туда,
//!   откуда его забрало наше же нажатие (см. `input`), ни `SetForegroundWindow`.
//!   Текст пишется через `ValuePattern`; если у поля его нет, это [`UiaFail::Unsupported`], а
//!   набор клавиш решает вызывающий;
//! - одним запросом `FindAllBuildCache` забираются имя, вид, `AutomationId`, рамка и список
//!   образцов всех потомков; дальше поиск идёт по этим данным без обращений к программе;
//! - искать по снимку окна можно, пока ход идёт и события окна его не отменили (см. `events`);
//!   вне хода он ещё две секунды отвечает только о том, что в нём уже нашли;
//! - элемент между вызовами опознаётся по `runtime_id` (плюс имя и вид для скорости):
//!   живые COM-указатели наружу не выходят.

mod careful;
mod content;
mod element;
mod events;
mod explore;
mod find;
mod focus;
mod input;
mod inside;
mod legacy;
mod live;
mod locate;
mod named;

/// Включено ли живое зеркало окон (`ALFRED_LIVE=1`).
pub(crate) fn live_enabled() -> bool {
    live::enabled()
}
mod ops;
mod outside;
mod piece;
mod props;
mod states;
mod text;

use element::{
    PATTERN_PROPERTIES, cached_flag, identity, listed, modal_title_len, press, read_items, role_of,
    runtime_id, to_hwnd, write_value,
};

pub(crate) use careful::guarded;
pub(crate) use explore::explore_window;
pub(crate) use legacy::{draws_itself, root as drawn_root};

use crate::fields::{Item, is_new};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use crate::watch::{Watcher, cache_trusted};
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    SAFEARRAY,
};
use ::windows::Win32::System::Ole::SafeArrayDestroy;
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement, TreeScope,
    TreeScope_Descendants, TreeScope_Element, TreeScope_Parent, TreeScope_Subtree,
    UIA_AcceleratorKeyPropertyId, UIA_AccessKeyPropertyId, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    UIA_DataItemControlTypeId, UIA_DocumentControlTypeId, UIA_HelpTextPropertyId,
    UIA_ImageControlTypeId, UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_TextControlTypeId, UIA_ValueValuePropertyId,
};
use ::windows::core::BSTR;
use alfred_desktop::{InvokeOutcome, RawNode, UiElement, UiRect};

use super::{is_shut, is_visible, windows_over};

/// Поколение событий: каждый обработчик событий окон и каждое наше действие прибавляют единицу.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Идёт ли ход: только тогда слушаем события и доверяем кэшу окна.
static TURN_ON: AtomicBool = AtomicBool::new(false);
/// Заказчик подписок: поток событий подписывается сам, снимок и действия его не ждут.
static WATCHER: Watcher<events::EventBackend> =
    Watcher::new(events::EventBackend::new, bump_generation);

/// Сколько снимков окна построено и сколько это заняло: числа для замера `--plan`.
static SNAPSHOTS: AtomicU64 = AtomicU64::new(0);
static SNAPSHOT_US: AtomicU64 = AtomicU64::new(0);

/// Построенные с запуска снимки окон: сколько и сколько микросекунд всего.
pub(crate) fn snapshot_stats() -> (u64, u64) {
    (
        SNAPSHOTS.load(Ordering::Relaxed),
        SNAPSHOT_US.load(Ordering::Relaxed),
    )
}

/// Прибавить поколение: всё построенное раньше устарело.
pub(super) fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Начало и конец хода. Подписки заказывает после первого снимка и снимает в конце хода
/// отдельный поток событий; здесь никто никого не ждёт.
pub(crate) fn set_turn_events(on: bool) {
    TURN_ON.store(on, Ordering::Release);
    if on {
        WATCHER.begin_turn();
    } else {
        WATCHER.end_turn();
    }
    bump_generation();
}

/// Больше элементов за один обход не смотрим (Chromium-окна бывают на десятки тысяч).
pub(crate) const MAX_ELEMENTS: usize = 5000;
/// Глубже этого фокус в окне не бывает: дальше считаем, что дерево не прочитать.
const MAX_ANCESTORS: usize = 128;
/// Дольше окно с вредным узлом по узлам не читается.
const WALK_BUDGET: Duration = Duration::from_secs(2);

/// Сколько времени отведено на один обход; по истечении отдаём найденное.
pub(crate) const FIND_BUDGET: Duration = Duration::from_millis(300);
/// Сколько ответов прицельного поиска разбираем.
const MAX_DIRECT: i32 = 32;
/// У скольких найденных за раз спрашиваются образцы.
const MAX_PATTERN_ASKS: usize = 64;
/// Подсказка длиннее — уже объяснение, а не название кнопки.
const HELP_NAME_MAX: usize = 80;
/// Как часто в обходе смотреть на часы.
const CLOCK_EVERY: usize = 32;
/// Длиннее идентификатор не бывает; защита от мусора.
const MAX_RUNTIME_ID: usize = 64;
/// Программа не ответила в срок или связь с ней оборвалась: `UIA_E_TIMEOUT`, `RPC_E_CALL_CANCELED`,
/// `RPC_E_DISCONNECTED`, `RPC_S_SERVER_UNAVAILABLE`, `RPC_S_CALL_FAILED`.
const SILENT_CODES: [u32; 5] = [
    0x8013_1505,
    0x8001_0002,
    0x8001_0108,
    0x8007_06BA,
    0x8007_06BE,
];
/// `UIA_E_ELEMENTNOTAVAILABLE`: элемент успел исчезнуть.
const ELEMENT_NOT_AVAILABLE: i32 = 0x8004_0201_u32.cast_signed();

/// `UIA_E_ELEMENTNOTENABLED`: элемент выключен.
const ELEMENT_NOT_ENABLED: i32 = 0x8004_0200_u32.cast_signed();

/// Почему рука не сработала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiaFail {
    /// Окна больше нет.
    WindowGone,
    /// Элемента больше нет.
    ElementGone,
    /// У элемента нет подходящего образца или он отказал.
    Unsupported,
    /// Нажатие ушло, а элемент после него исчез или программа не ответила. Что вышло, не видно, но
    /// «не нажато» неправда: нажали бы второй раз.
    Silent,
    /// Элемент сейчас выключен: обходить это клавишами нельзя, программа действия не примет.
    Disabled,
    /// Поле отказалось принять значение напрямую: исполнитель набирает его клавишами с проверками.
    Refused,
    /// Дерево этого окна не читается: программе от этого плохо (см. `tree_gate`).
    Guarded,
    /// Личное окно самого Альфреда: не читается и не нажимается никогда.
    Private,
    /// Не удалось поднять UI Automation.
    Unavailable,
}

/// Ошибка самого нажатия: «Закрыть» уносит и кнопку, и всё окно раньше, чем приходит ответ.
fn pressed_fail(e: &::windows::core::Error) -> UiaFail {
    let code = e.code().0;
    if code == ELEMENT_NOT_AVAILABLE || SILENT_CODES.contains(&code.cast_unsigned()) {
        UiaFail::Silent
    } else {
        fail(e)
    }
}

/// Перевод ошибки COM: «элемент исчез» отделяем, остальное — отказ элемента.
fn fail(e: &::windows::core::Error) -> UiaFail {
    match e.code().0 {
        ELEMENT_NOT_AVAILABLE => UiaFail::ElementGone,
        ELEMENT_NOT_ENABLED => UiaFail::Disabled,
        _ => UiaFail::Unsupported,
    }
}

/// Один раз на поток: `CoInitializeEx`, в конце — `CoUninitialize`.
pub(super) struct ComGuard;

impl ComGuard {
    pub(super) fn init() -> Option<Self> {
        // SAFETY: вызывается в рабочем потоке один раз до любых COM-объектов; параметры
        // допустимы (нет зарезервированного указателя, режим MTA). Успех (в том числе
        // S_FALSE) требует парного CoUninitialize, его делает Drop.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        hr.is_ok().then_some(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: парный к успешному CoInitializeEx в этом же потоке; поля `Uia` с
        // COM-объектами объявлены раньше и уже отпущены.
        unsafe { CoUninitialize() };
    }
}

/// Владелец `SAFEARRAY` от UI Automation: уничтожается при выходе из области.
struct OwnedArray(*mut SAFEARRAY);

impl Drop for OwnedArray {
    fn drop(&mut self) {
        // SAFETY: массив выдан UIA вызывающему на владение (`GetRuntimeId`) и уничтожается
        // ровно один раз; ошибку уничтожения сделать нечем.
        unsafe {
            let _ = SafeArrayDestroy(self.0);
        }
    }
}

/// Снимок потомков окна: сами элементы (для действий) и их данные (для поиска).
struct WinCache {
    hwnd: u64,
    generation: u64,
    at: Instant,
    /// Наше действие меняло окно: для поиска снимок негоден, но элементы из него ещё живы,
    /// и читать их состояние можно без нового снимка (см. `locate_known`).
    stale: bool,
    elements: Vec<IUIAutomationElement>,
    items: Vec<Item>,
    /// С этого номера идут элементы, прочитанные через MSAA (см. `legacy`).
    drawn_from: usize,
    /// Окно прочитано не целиком: кончился предел числа или времени.
    truncated: bool,
    /// Что лежало поверх окна и было ли оно заперто.
    cover: Cover,
}

/// Меню и диалоги поверх окна сверху вниз; второе: заперто ли само окно.
type Cover = (Vec<u64>, bool);

fn cover_of(hwnd: u64) -> Cover {
    let over = windows_over(hwnd).into_iter().map(|w| w.handle).collect();
    (over, is_shut(hwnd))
}

impl WinCache {
    /// Личность элемента с номером `i`.
    fn id(&self, i: usize) -> Option<Box<[i32]>> {
        let (el, item) = (self.elements.get(i)?, self.items.get(i)?);
        if i < self.drawn_from {
            return identity(el, item);
        }
        legacy::id_here(el, item)
    }
}

/// Окно, последний снимок которого обрезан (0 — такого нет). Общий для всех потоков рук.
static TRUNCATED: AtomicU64 = AtomicU64::new(0);

/// Был ли последний снимок окна `hwnd` обрезан.
pub(crate) fn truncated(hwnd: u64) -> bool {
    TRUNCATED.load(Ordering::Acquire) == hwnd && hwnd != 0
}

/// Окно, чью страницу последний раз читали отдельно от него (0 — такого нет). Общее для всех потоков
/// рук: снимок такого окна целиком дорог, и по имени в нём ищет сама программа (см. `named`).
static APART: AtomicU64 = AtomicU64::new(0);

/// Клиент UI Automation одного потока. Не `Send`: живёт и умирает там, где создан.
pub(crate) struct Uia {
    // Порядок полей важен: COM-объекты отпускаются раньше `CoUninitialize`.
    automation: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    /// Доступные образцы одного найденного элемента.
    pattern_cache: IUIAutomationCacheRequest,
    /// Состояние одного найденного элемента.
    state_cache: IUIAutomationCacheRequest,
    /// Найденное самой программой: то же, что в снимке, и сразу образцы.
    named_cache: IUIAutomationCacheRequest,
    /// Программа не ответила на вопрос об образцах: до нового снимка больше не спрашиваем.
    mute: Cell<bool>,
    cached: RefCell<Option<WinCache>>,
    /// Последнее чтение окна без его страниц (см. `outside`): по нему только нажимают найденное.
    outside: RefCell<Option<WinCache>>,
    /// И видимого на странице (см. `inside`), для того же.
    in_view: RefCell<Option<WinCache>>,
    /// И найденного самой программой по имени (см. `named`).
    named: RefCell<Option<WinCache>>,
    /// Живые зеркала окон (только при `ALFRED_LIVE=1`); отпускаются раньше COM.
    live: live::Store,
    /// Где писали перед последним своим нажатием.
    place: RefCell<Option<input::Place>>,
    _com: ComGuard,
}

impl Uia {
    /// Поднять UI Automation в текущем потоке.
    pub(crate) fn new() -> Option<Self> {
        let com = ComGuard::init()?;
        // SAFETY: COM в потоке инициализирован (`com`); CLSID — константа UIA, внешнего
        // агрегата нет, запрошенный интерфейс совпадает с типом результата.
        let automation: IUIAutomation = unsafe {
            CoCreateInstance(
                &CUIAutomation,
                None::<&::windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .ok()?;
        // SAFETY: `automation` — живой объект; кэш просит свойства, нужные поиску: всё за один
        // межпроцессный запрос `FindAllBuildCache`, без обращений к каждому элементу. Образцы сюда
        // не входят: программа считает каждый у каждого элемента, а нужны они только найденным.
        let (cache, pattern_cache, state_cache, named_cache) = unsafe {
            let request = |ids: &[UIA_PROPERTY_ID]| {
                let cache = automation.CreateCacheRequest().ok()?;
                for &id in ids {
                    cache.AddProperty(id).ok()?;
                }
                Some(cache)
            };
            let item = [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_AutomationIdPropertyId,
                UIA_HelpTextPropertyId,
                // По классу узнаются поле без вида и имени и вредный узел обхода.
                UIA_ClassNamePropertyId,
                UIA_BoundingRectanglePropertyId,
            ];
            let patterns = PATTERN_PROPERTIES.map(|(id, _)| id);
            (
                request(&item)?,
                request(&patterns)?,
                request(&states::ASKED)?,
                request(&[&item[..], &patterns].concat())?,
            )
        };
        Some(Self {
            automation,
            cache,
            pattern_cache,
            state_cache,
            named_cache,
            mute: Cell::new(false),
            cached: RefCell::new(None),
            outside: RefCell::new(None),
            in_view: RefCell::new(None),
            named: RefCell::new(None),
            live: live::Store::default(),
            place: RefCell::new(None),
            _com: com,
        })
    }

    /// Ход кончился — снимок держится ещё [`inside::RECENT`]: экран для мозга собирается между
    /// кругами и спрашивает только что найденную страницу об адресе и о том, что внутри неё. Раньше
    /// ради каждого такого вопроса всё окно читалось заново (24.12, статья в Chrome: пять чтений по
    /// 250 мс перед каждым шагом). Искать по такому снимку нельзя, см. [`Self::cache_fresh`], а
    /// найденное отвечает само, см. [`Self::locate_known`]. Подписки снимает поток событий.
    pub(crate) fn sync_events(&self) {
        if !TURN_ON.load(Ordering::Acquire) {
            let old = |c: &mut WinCache| c.at.elapsed() >= inside::RECENT;
            for kept in self.kept() {
                kept.borrow_mut().take_if(old);
            }
            self.live.clear();
        }
    }

    /// Достоверен ли сохранённый снимок этого окна: в ходе, того же поколения и не старше срока
    /// (короткого, пока подписка не подтверждена, и длинного после).
    fn cache_fresh(&self, hwnd: u64) -> bool {
        TURN_ON.load(Ordering::Acquire)
            && self.cached.borrow().as_ref().is_some_and(|c| {
                c.hwnd == hwnd
                    && !c.stale
                    && cache_trusted(
                        WATCHER.confirmed(hwnd),
                        c.generation == generation(),
                        c.at.elapsed(),
                    )
                    // Диалог открылся, а событие о нём ещё не пришло.
                    && c.cover == cover_of(hwnd)
            })
    }

    /// Снимок окна: готовый и свежий или заново построенный. `true` — построен сейчас.
    fn ensure(&self, hwnd: u64) -> Result<bool, UiaFail> {
        self.sync_events();
        // Запрет действует и на готовый снимок: при таком окне не отдаём ничего.
        if !careful::allowed(hwnd) {
            return Err(careful::refused(hwnd));
        }
        if self.cache_fresh(hwnd) {
            return Ok(false);
        }
        self.rebuild(hwnd)?;
        Ok(true)
    }

    /// Все элементы окна; `false`: не целиком.
    fn tree(&self, hwnd: u64) -> Result<(Vec<IUIAutomationElement>, bool), UiaFail> {
        self.guarded_by_nodes(hwnd, |skips| {
            if skips.is_empty() {
                return self.descendants(hwnd).map(|all| (listed(&all), true));
            }
            // SAFETY: `automation` жив; мёртвый HWND даёт ошибку.
            let root = unsafe { self.automation.ElementFromHandle(to_hwnd(hwnd)) }
                .map_err(|_| UiaFail::WindowGone)?;
            self.walked(root, skips)
        })
    }

    /// Элементы окон `over`, сначала верхнего, и рамки этих окон. `false`: прочитаны не все.
    #[allow(clippy::type_complexity)]
    fn above(&self, over: &[u64]) -> (Vec<IUIAutomationElement>, (Vec<Item>, Vec<UiRect>), bool) {
        let (mut elements, mut items, mut rects) = (Vec::new(), Vec::new(), Vec::new());
        let mut all_read = true;
        for &top in over {
            let Ok((mut found, whole)) = self.tree(top) else {
                // Закрывшееся тем временем окно никому не мешает.
                all_read &= !is_visible(top);
                continue;
            };
            // Диалог, открытый из диалога, висит и в дереве нижнего.
            let had: std::collections::HashSet<_> =
                elements.iter().filter_map(runtime_id).collect();
            found.retain(|el| runtime_id(el).is_none_or(|id| !had.contains(&id)));
            let mut read = read_items(&found);
            all_read &= whole && read.len() == found.len();
            found.truncate(read.len());
            // Верхнее окно закрывает и диалоги под ним, а запертому из них отвечать нельзя.
            crate::fields::beneath(&mut read, &rects, is_shut(top));
            for item in &mut read {
                item.over = true;
            }
            elements.append(&mut found);
            items.append(&mut read);
            rects.extend(super::capture::seen_rect(top));
        }
        (elements, (items, rects), all_read)
    }

    /// Построить снимок окна: один запрос `FindAllBuildCache`, затем разбор кэша.
    fn rebuild(&self, hwnd: u64) -> Result<(), UiaFail> {
        // Поколение берём ДО запроса: событие во время построения сделает снимок устаревшим.
        let at_generation = generation();
        let started = Instant::now();
        let cover = cover_of(hwnd);
        let (above, above_items, all_read) = self.above(&cover.0);
        let (mut elements, whole) = self.tree(hwnd)?;
        if !above.is_empty() {
            // Диалог висит в дереве и под своим окном: дважды он не нужен.
            let had: std::collections::HashSet<_> = above.iter().filter_map(runtime_id).collect();
            elements.retain(|el| runtime_id(el).is_none_or(|id| !had.contains(&id)));
        }
        let mut items = read_items(&elements);
        // Программа без номеров рассказывает о себе через MSAA: правило вида для неё то же, что ниже.
        for (item, el) in items.iter_mut().zip(&elements) {
            let role = legacy::role_here(el, item.role);
            if role != item.role && runtime_id(el).is_none() {
                item.role = role;
            }
        }
        let drawn_from = elements.len();
        let mut cut = !whole || !all_read || elements.len() > items.len();
        // Номера в двух списках обязаны совпадать: недочитанное окно не дополняется.
        if items.len() == drawn_from {
            let drawn = self.drawn(hwnd, &items);
            let more = read_items(&drawn);
            cut |= drawn.len() > more.len();
            for (mut item, el) in more.into_iter().zip(drawn) {
                item.role = legacy::role_here(&el, item.role);
                // То, что окно рассказало и само, второй раз не нужно.
                if is_new(&items[..drawn_from], &item) {
                    items.push(item);
                    elements.push(el);
                }
            }
        }
        // Не прочли диалог отдельно: его кнопки могли остаться среди здешних, выключать их нельзя.
        let covers: Vec<UiRect> = above_items.1;
        crate::fields::beneath(&mut items, &covers, cover.1 && all_read);
        // Недочитанные номера сдвинулись бы: тогда сами элементы тоже обрезаются.
        elements.truncate(items.len());
        let drawn_from = drawn_from.min(items.len()) + above.len();
        let elements: Vec<_> = above.into_iter().chain(elements).collect();
        let items: Vec<_> = above_items.0.into_iter().chain(items).collect();
        self.mute.set(false);
        if cut {
            TRUNCATED.store(hwnd, Ordering::Release);
        } else {
            let _ = TRUNCATED.compare_exchange(hwnd, 0, Ordering::AcqRel, Ordering::Relaxed);
        }
        SNAPSHOTS.fetch_add(1, Ordering::Relaxed);
        SNAPSHOT_US.fetch_add(
            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        *self.cached.borrow_mut() = Some(WinCache {
            hwnd,
            generation: at_generation,
            at: Instant::now(),
            stale: false,
            elements,
            items,
            drawn_from,
            truncated: cut,
            cover,
        });
        // Подписку заказываем уже ПОСЛЕ снимка и не ждём: она занимает до секунды.
        WATCHER.request(hwnd);
        Ok(())
    }

    /// Объявить всё построенное устаревшим: действие меняло окно.
    fn invalidate(&self) {
        if let Some(c) = self.cached.borrow_mut().as_mut() {
            c.stale = true;
        }
        bump_generation();
    }

    /// Сколько элементов листа носят ровно один из этих текстов именем или значением. Лист это
    /// всё, что задевает `area`, а ещё ячейки и документы где угодно: область находится по
    /// свободному месту и первые строки таблицы может не захватить, а поле поиска ячейкой не бывает.
    pub(crate) fn count_text(
        &self,
        hwnd: u64,
        texts: &[String],
        area: UiRect,
    ) -> Result<usize, UiaFail> {
        // Обойти вредное место такой поиск не умеет: окно с ним так не читаем.
        if careful::allowed(hwnd) && !careful::whole(hwnd) {
            return Err(UiaFail::Unsupported);
        }
        let mut count = 0;
        for text in texts {
            // SAFETY: `automation` жив; условия, массив и его элементы — новые объекты этого
            // вызова, HWND — число для системы (мёртвый даёт ошибку).
            count += self.guarded(hwnd, || unsafe {
                let root = self
                    .automation
                    .ElementFromHandle(to_hwnd(hwnd))
                    .map_err(|_| UiaFail::WindowGone)?;
                let by = |id| {
                    self.automation
                        .CreatePropertyCondition(id, &VARIANT::from(text.as_str()))
                        .map_err(|_| UiaFail::Unavailable)
                };
                let either = self
                    .automation
                    .CreateOrCondition(&by(UIA_NamePropertyId)?, &by(UIA_ValueValuePropertyId)?)
                    .map_err(|_| UiaFail::Unavailable)?;
                let found = root
                    .FindAll(TreeScope_Descendants, &either)
                    .map_err(|_| UiaFail::WindowGone)?;
                let on_sheet = |i| {
                    let Ok(el) = found.GetElement(i) else {
                        return false;
                    };
                    let sheet_kind = el.CurrentControlType().is_ok_and(|c| {
                        c == UIA_DataItemControlTypeId || c == UIA_DocumentControlTypeId
                    });
                    sheet_kind
                        || el.CurrentBoundingRectangle().is_ok_and(|r| {
                            r.left < area.right
                                && r.right > area.left
                                && r.top < area.bottom
                                && r.bottom > area.top
                        })
                };
                Ok((0..found.Length().unwrap_or(0))
                    .filter(|i| on_sheet(*i))
                    .count())
            })?;
        }
        Ok(count)
    }

    /// Нажать элемент. После успеха смотрит, не открылся ли модальный диалог.
    pub(crate) fn invoke(&self, hwnd: u64, el: &UiElement) -> Result<InvokeOutcome, UiaFail> {
        let target = self.locate_known(hwnd, el)?;
        self.mark_input(hwnd);
        let r = crate::owner::own_action(|| press(&target)).unwrap_or(Err(UiaFail::Refused));
        self.invalidate();
        if r == Err(UiaFail::Silent) {
            return Ok(InvokeOutcome::TimedOut);
        }
        r?;
        Ok(match modal_title_len(hwnd) {
            Some(title_len) => InvokeOutcome::DialogOpened { title_len },
            None => InvokeOutcome::Done,
        })
    }

    /// Записать текст через `ValuePattern`.
    pub(crate) fn set_text(
        &self,
        hwnd: u64,
        el: &UiElement,
        text: &str,
    ) -> Result<InvokeOutcome, UiaFail> {
        let target = self.locate_known(hwnd, el)?;
        let r = crate::owner::own_action(|| write_value(&target, text))
            .unwrap_or(Err(UiaFail::Refused));
        self.invalidate();
        r?;
        Ok(match modal_title_len(hwnd) {
            Some(title_len) => InvokeOutcome::DialogOpened { title_len },
            None => InvokeOutcome::Done,
        })
    }

    /// Снимок поддерева окна одним запросом `FindAllBuildCache(Subtree)`: имя, вид, клавиши,
    /// родитель. Только чтение. Значения полей не читаются вовсе; имена текста, документов
    /// и картинок отбрасываются (это содержимое, а не подписи интерфейса).
    #[allow(clippy::too_many_lines)]
    pub(crate) fn snapshot(
        &self,
        hwnd: u64,
        max_nodes: usize,
        deadline: Duration,
    ) -> Result<Vec<RawNode>, UiaFail> {
        let started = Instant::now();
        // SAFETY: `automation` жив; запрос кэша и условие — новые объекты этого вызова,
        // HWND — число для системы (мёртвый даёт ошибку). Массив и элементы живут в этой функции.
        let all = self.guarded(hwnd, || unsafe {
            let cache = self
                .automation
                .CreateCacheRequest()
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .AddProperty(UIA_NamePropertyId)
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .AddProperty(UIA_ControlTypePropertyId)
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .AddProperty(UIA_AcceleratorKeyPropertyId)
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .AddProperty(UIA_AccessKeyPropertyId)
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .AddProperty(UIA_AutomationIdPropertyId)
                .map_err(|_| UiaFail::Unavailable)?;
            cache
                .SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Parent.0))
                .map_err(|_| UiaFail::Unavailable)?;
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            let all = self
                .automation
                .CreateTrueCondition()
                .map_err(|_| UiaFail::Unavailable)?;
            root.FindAllBuildCache(TreeScope_Subtree, &all, &cache)
                .map_err(|_| UiaFail::WindowGone)
        })?;
        // SAFETY: `all` — живой массив.
        let len = usize::try_from(unsafe { all.Length() }.unwrap_or(0)).unwrap_or(0);
        let len = len.min(max_nodes);
        let mut out: Vec<RawNode> = Vec::with_capacity(len);
        // Цепочка предков текущего узла: (индекс в `out`, элемент). Порядок обхода «в глубину».
        let mut stack: Vec<(u32, IUIAutomationElement)> = Vec::new();
        for i in 0..len {
            if i % CLOCK_EVERY == 0 && started.elapsed() > deadline {
                break;
            }
            let Ok(idx) = i32::try_from(i) else { break };
            // SAFETY: `idx < Length()`.
            let Ok(el) = (unsafe { all.GetElement(idx) }) else {
                break;
            };
            // SAFETY: элемент построен с кэшем этих свойств и родителя.
            let (parent_el, name, ctype, accel, access, auto_id) = unsafe {
                (
                    el.GetCachedParent().ok(),
                    el.CachedName().ok(),
                    el.CachedControlType().ok().map_or(0, |c| c.0),
                    el.CachedAcceleratorKey().ok(),
                    el.CachedAccessKey().ok(),
                    el.CachedAutomationId().ok(),
                )
            };
            // Поднимаемся по цепочке, пока вершина не окажется родителем этого узла.
            match &parent_el {
                Some(p) => {
                    while let Some((_, top)) = stack.last() {
                        // SAFETY: оба элемента живые; сравнение только читает.
                        let same = unsafe { self.automation.CompareElements(top, p) }
                            .is_ok_and(::windows::core::BOOL::as_bool);
                        if same {
                            break;
                        }
                        stack.pop();
                    }
                }
                None => stack.clear(),
            }
            let parent = stack.last().map(|(j, _)| *j);
            let content = [
                UIA_TextControlTypeId.0,
                UIA_DocumentControlTypeId.0,
                UIA_ImageControlTypeId.0,
            ]
            .contains(&ctype);
            let text = |b: Option<BSTR>| {
                b.map(|b| String::from_utf16_lossy(&b))
                    .filter(|s| !s.trim().is_empty())
                    .map(String::into_boxed_str)
            };
            let me = u32::try_from(out.len()).unwrap_or(u32::MAX);
            out.push(RawNode {
                name: if content {
                    Box::default()
                } else {
                    text(name).unwrap_or_default()
                },
                role: role_of(ctype),
                accelerator: text(accel),
                access_key: text(access),
                automation_id: text(auto_id),
                parent,
                value: None,
                help: None,
                via: alfred_desktop::Via::Direct,
            });
            stack.push((me, el));
        }
        Ok(out)
    }
}
