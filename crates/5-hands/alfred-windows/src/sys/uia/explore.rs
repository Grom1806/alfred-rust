//! Дерево UI Automation для изучения интерфейса (`alfred_desktop::walk`).
//!
//! Видимое сразу читается одним запросом `BuildUpdatedCache(Subtree)`: дальше дети берутся из
//! кэша без обращений к программе. Содержимое документов (страницы, текст редактора) в запрос не
//! входит вовсе: дерево Chromium без него в десятки раз меньше. Действий два: раскрыть и
//! свернуть (`ExpandCollapsePattern`), выбрать вкладку (`SelectionItemPattern`); `Invoke` нет.

use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationSelectionItemPattern, TreeScope_Children,
    TreeScope_Subtree, UIA_AcceleratorKeyPropertyId, UIA_AccessKeyPropertyId,
    UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_ExpandCollapsePatternId, UIA_HelpTextPropertyId, UIA_ImageControlTypeId,
    UIA_IsEnabledPropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_NamePropertyId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId, UIA_TextControlTypeId,
};
use ::windows::core::{BSTR, Interface};
use alfred_desktop::{Info, Kind, Patterns, Sub, Tree};

use super::{Uia, cached_flag, role_of, to_hwnd};
use crate::sys::last_input_tick;
use ::windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// Дольше этого один вызов в программу не ждём: зависшее меню не должно держать обход.
pub(super) const CALL_TIMEOUT_MS: u32 = 1500;
/// Длиннее подсказки не бывает; дальше уже текст, а не подпись.
const HELP_CHARS: usize = 120;
/// Всплывающее меню `WinUI` появляется не под пунктом и не сразу: сколько раз и с каким шагом ждать.
const POPUP_TRIES: u32 = 8;
const POPUP_STEP: std::time::Duration = std::time::Duration::from_millis(50);
/// Предел элементов одной всплывающей панели.
const POPUP_CAP: usize = 400;

/// Дерево окна `hwnd` для обхода. Живёт в потоке, где создан `Uia`.
pub(crate) struct UiaTree<'a> {
    uia: &'a Uia,
    hwnd: u64,
    cache: IUIAutomationCacheRequest,
    /// Дерево стало под запретом по ходу обхода: итог тогда не отдаётся.
    refused: std::cell::Cell<bool>,
    /// Метка ввода при начале обхода: изменилась — хозяин вернулся.
    input_at_start: Option<u32>,
    /// Программа была впереди перед последним свёртыванием, и после него это ещё не сверено.
    held: bool,
    /// Следить ли за вводом хозяина.
    watch_input: bool,
    /// Последний раскрытый пункт и пункты всплывающих панелей, стоявшие до него.
    opened: Option<(IUIAutomationElement, Vec<IUIAutomationElement>)>,
}

impl<'a> UiaTree<'a> {
    /// Подготовить дерево окна. `None` — UI Automation не отдала запрос кэша.
    pub(crate) fn new(uia: &'a Uia, hwnd: u64, watch_input: bool) -> Option<Self> {
        // SAFETY: `automation` жив; все объекты ниже новые и принадлежат этому вызову.
        let cache = unsafe {
            if let Ok(a6) = uia.automation.cast::<IUIAutomation6>() {
                let _ = a6.SetConnectionTimeout(CALL_TIMEOUT_MS);
                let _ = a6.SetTransactionTimeout(CALL_TIMEOUT_MS);
            }
            let cache = uia.automation.CreateCacheRequest().ok()?;
            for id in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_AcceleratorKeyPropertyId,
                UIA_AccessKeyPropertyId,
                UIA_AutomationIdPropertyId,
                UIA_HelpTextPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
            ] {
                cache.AddProperty(id).ok()?;
            }
            cache.SetTreeScope(TreeScope_Subtree).ok()?;
            // Управляющие элементы без документов: страницы и текст редактора не читаются.
            let control = uia.automation.ControlViewCondition().ok()?;
            let document = uia
                .automation
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &VARIANT::from(UIA_DocumentControlTypeId.0),
                )
                .ok()?;
            let not_document = uia.automation.CreateNotCondition(&document).ok()?;
            let filter = uia
                .automation
                .CreateAndCondition(&control, &not_document)
                .ok()?;
            cache.SetTreeFilter(&filter).ok()?;
            cache
        };
        Some(Self {
            uia,
            hwnd,
            cache,
            input_at_start: last_input_tick(),
            held: false,
            watch_input,
            opened: None,
            refused: std::cell::Cell::new(false),
        })
    }

    /// Закрытое меню иногда отдаёт передний план чужой программе: вернуть его. Только если перед
    /// закрытием впереди была эта программа: иначе план забрал кто-то другой, и он там нужен.
    /// Хозяин тронул ввод — не трогаем. Пустое событие ради этого шлётся только в уроке.
    fn keep_front(&mut self) {
        if !std::mem::take(&mut self.held)
            || !crate::sys::is_window(self.hwnd)
            || program_in_front(self.hwnd)
            || self.touched()
        {
            return;
        }
        crate::sys::bring_to_front(self.hwnd, crate::owner::watching());
    }

    /// Тронул ли хозяин ввод с начала обхода. В уроке это знает слежение: оно отличает свой ввод.
    /// Не смогли узнать метку — считаем, что тронул: лучше остановиться.
    fn touched(&self) -> bool {
        if crate::owner::watching() {
            return crate::owner_came();
        }
        !matches!((self.input_at_start, last_input_tick()), (Some(a), Some(b)) if a == b)
    }

    /// Своё действие: ввод, который посылает за нас система, хозяином не считается.
    /// `None`: хозяин вернулся.
    fn own<T>(&mut self, act: impl FnOnce() -> T) -> Option<T> {
        if crate::owner::watching() {
            return crate::owner::own_action(act);
        }
        let quiet = !self.touched();
        let out = act();
        if quiet {
            self.input_at_start = last_input_tick();
        }
        Some(out)
    }

    fn root(&self) -> Option<IUIAutomationElement> {
        // SAFETY: HWND — число для системы; мёртвый даёт ошибку.
        unsafe { self.uia.automation.ElementFromHandle(to_hwnd(self.hwnd)) }.ok()
    }

    /// Пункты меню из всплывающих панелей окна (`…PopupWindowSiteBridge`).
    fn popup_items(&self) -> Vec<Sub<IUIAutomationElement>> {
        let mut out = Vec::new();
        let Some(root) = self.root() else {
            return out;
        };
        // SAFETY: `root` жив; массив и элементы живут, пока их держим.
        let Some(kids) = self.read(|| unsafe {
            self.uia
                .automation
                .CreateTrueCondition()
                .and_then(|all| root.FindAll(TreeScope_Children, &all))
        }) else {
            return out;
        };
        let len = unsafe { kids.Length() }.unwrap_or(0);
        for i in 0..len {
            // SAFETY: номер в пределах длины массива.
            let Ok(kid) = (unsafe { kids.GetElement(i) }) else {
                continue;
            };
            // SAFETY: чтение имени класса живого элемента.
            let popup = unsafe { kid.CurrentClassName() }
                .is_ok_and(|c| String::from_utf16_lossy(&c).contains("Popup"));
            if popup {
                out.extend(
                    self.cached(&kid, POPUP_CAP)
                        .into_iter()
                        .filter(|s| s.info.role == alfred_desktop::UiRole::MenuItem)
                        .map(|s| Sub { parent: None, ..s }),
                );
            }
        }
        out
    }

    /// Каждое чтение дерева идёт через защиту: раскрытое меню могло открыть опасное окно.
    fn read<T>(&self, read: impl FnOnce() -> ::windows::core::Result<T>) -> Option<T> {
        if let Ok(done) = super::careful::guarded(&self.uia.automation, self.hwnd, read) {
            return done.ok();
        }
        // Окна уже нет: это не запрет, пропажу назовёт сам обход.
        self.refused
            .set(self.refused.get() || crate::sys::is_window(self.hwnd));
        None
    }

    /// Потомки `start` одним запросом кэша, в порядке «в глубину».
    fn cached(&self, start: &IUIAutomationElement, max: usize) -> Vec<Sub<IUIAutomationElement>> {
        // SAFETY: `start` жив; `BuildUpdatedCache` читает программу одним запросом.
        let Some(top) = self.read(|| unsafe { start.BuildUpdatedCache(&self.cache) }) else {
            return Vec::new();
        };
        let mut out: Vec<Sub<IUIAutomationElement>> = Vec::new();
        // Кадр: массив детей, его длина, следующий номер, индекс родителя в `out`.
        let mut stack = Vec::new();
        // SAFETY (для всех вызовов ниже): элементы и массивы получены из кэша этого запроса;
        // номера не выходят за длину массива.
        if let Ok(kids) = unsafe { top.GetCachedChildren() } {
            let len = unsafe { kids.Length() }.unwrap_or(0);
            stack.push((kids, len, 0_i32, None::<usize>));
        }
        while let Some(frame) = stack.last_mut() {
            if frame.2 >= frame.1 || out.len() >= max {
                stack.pop();
                if out.len() >= max {
                    break;
                }
                continue;
            }
            let (idx, parent) = (frame.2, frame.3);
            frame.2 += 1;
            let Ok(el) = (unsafe { frame.0.GetElement(idx) }) else {
                continue;
            };
            let info = info_of(&el);
            let me = out.len();
            let nested = unsafe { el.GetCachedChildren() }.ok();
            out.push(Sub { el, info, parent });
            if let Some(kids) = nested {
                let len = unsafe { kids.Length() }.unwrap_or(0);
                if len > 0 {
                    stack.push((kids, len, 0, Some(me)));
                }
            }
        }
        out
    }
}

/// Впереди ли программа этого окна (её меню и диалоги тоже её окна).
fn program_in_front(hwnd: u64) -> bool {
    let mut pid = 0;
    // SAFETY: дескриптор годится любой, `pid` живёт на стеке.
    unsafe { GetWindowThreadProcessId(to_hwnd(hwnd), Some(&raw mut pid)) };
    crate::sys::foreground_root().is_some_and(|front| front.pid == pid)
}

/// Сведения об элементе из кэша запроса. Имя содержимого (текст, документ, картинка) не читается.
fn info_of(el: &IUIAutomationElement) -> Info {
    // SAFETY: элемент получен из кэша, построенного с этими свойствами.
    let (name, ctype, accel, access, auto_id, help, enabled, offscreen, password) = unsafe {
        (
            el.CachedName().ok(),
            el.CachedControlType().ok().map_or(0, |c| c.0),
            el.CachedAcceleratorKey().ok(),
            el.CachedAccessKey().ok(),
            el.CachedAutomationId().ok(),
            el.CachedHelpText().ok(),
            el.CachedIsEnabled().ok(),
            el.CachedIsOffscreen().ok(),
            el.CachedIsPassword().ok(),
        )
    };
    let text = |b: Option<BSTR>| {
        b.map(|b| String::from_utf16_lossy(&b).trim().to_owned())
            .filter(|s| !s.is_empty())
            .map(String::into_boxed_str)
    };
    let content = [
        UIA_TextControlTypeId.0,
        UIA_DocumentControlTypeId.0,
        UIA_ImageControlTypeId.0,
    ]
    .contains(&ctype);
    let flag = ::windows::core::BOOL::as_bool;
    let label = if content { None } else { text(name) };
    let mut info = Info::new(label.as_deref().unwrap_or(""), role_of(ctype));
    info.accelerator = text(accel);
    info.access_key = text(access);
    info.automation_id = text(auto_id);
    info.help = text(help).map(|h| h.chars().take(HELP_CHARS).collect::<String>().into());
    if cached_flag(el, UIA_IsExpandCollapsePatternAvailablePropertyId) {
        info.patterns = info.patterns.with(Patterns::EXPAND);
    }
    if cached_flag(el, UIA_IsSelectionItemPatternAvailablePropertyId) {
        info.patterns = info.patterns.with(Patterns::SELECT);
    }
    info.selected = cached_flag(el, UIA_SelectionItemIsSelectedPropertyId);
    info.enabled = enabled.is_none_or(flag);
    info.offscreen = offscreen.is_some_and(flag);
    info.kind = if password.is_some_and(flag) {
        Kind::Password
    } else if content {
        Kind::Content
    } else {
        Kind::Plain
    };
    info
}

impl Tree for UiaTree<'_> {
    type El = IUIAutomationElement;

    fn subtree(
        &mut self,
        root: Option<&IUIAutomationElement>,
        max: usize,
    ) -> Vec<Sub<IUIAutomationElement>> {
        let start = match root {
            Some(e) => Some(e.clone()),
            None => self.root(),
        };
        let mut out = start.map_or_else(Vec::new, |e| self.cached(&e, max));
        // Под раскрытым пунктом пусто: меню `WinUI` открылось отдельной панелью окна.
        let popup = out.is_empty()
            && matches!((root, &self.opened), (Some(r), Some((o, _)))
                // SAFETY: оба элемента живые.
                if unsafe { self.uia.automation.CompareElements(r, o) }
                    .is_ok_and(::windows::core::BOOL::as_bool));
        if popup && let Some((_, before)) = &self.opened {
            for _ in 0..POPUP_TRIES {
                out = self.popup_items();
                // По самому элементу (runtime id), а не по имени: тёзки подменю остаются.
                out.retain(|s| {
                    !before.iter().any(|b| {
                        // SAFETY: оба элемента живые.
                        unsafe { self.uia.automation.CompareElements(b, &s.el) }
                            .is_ok_and(::windows::core::BOOL::as_bool)
                    })
                });
                if !out.is_empty() {
                    break;
                }
                std::thread::sleep(POPUP_STEP);
            }
            out.truncate(max);
        }
        out
    }

    fn parent(&mut self, el: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        // SAFETY: обход дерева только читает; элементы живые.
        let (walker, root) =
            unsafe { (self.uia.automation.ControlViewWalker().ok()?, self.root()?) };
        let parent = unsafe { walker.GetParentElement(el) }.ok()?;
        let same = unsafe { self.uia.automation.CompareElements(&parent, &root) }
            .is_ok_and(::windows::core::BOOL::as_bool);
        (!same).then_some(parent)
    }

    fn expand(&mut self, el: &IUIAutomationElement) -> bool {
        self.keep_front();
        let before = self.popup_items();
        let before = before.into_iter().map(|s| s.el).collect();
        self.opened = Some((el.clone(), before));
        // SAFETY: образец запрашивается у самого элемента по его идентификатору.
        self.own(|| unsafe {
            el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
            .and_then(|p| p.Expand())
            .is_ok()
        })
        .unwrap_or(false)
    }

    fn collapse(&mut self, el: &IUIAutomationElement) {
        self.held = program_in_front(self.hwnd);
        // SAFETY: как выше. Ошибку свёртывания сделать нечем: пункт мог закрыться сам.
        let _ = self.own(|| unsafe {
            el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
            .and_then(|p| p.Collapse())
        });
    }

    fn select(&mut self, el: &IUIAutomationElement) -> bool {
        self.keep_front();
        // SAFETY: как выше.
        self.own(|| unsafe {
            el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                .and_then(|p| p.Select())
                .is_ok()
        })
        .unwrap_or(false)
    }

    fn alive(&mut self) -> bool {
        crate::sys::is_window(self.hwnd)
    }

    fn input_changed(&mut self) -> bool {
        self.watch_input && self.touched()
    }
}

/// Изучить окно в текущем потоке: поднять свой UI Automation, понизить приоритет, обойти дерево.
pub(crate) fn explore_window(
    hwnd: u64,
    limits: alfred_desktop::ExploreLimits,
    known: &[(u32, u64)],
    abort: &dyn Fn() -> bool,
) -> Result<alfred_desktop::Explored, super::UiaFail> {
    crate::sys::lower_thread_priority();
    let uia = Uia::new().ok_or(super::UiaFail::Unavailable)?;
    let mut tree =
        UiaTree::new(&uia, hwnd, limits.watch_input).ok_or(super::UiaFail::Unavailable)?;
    let explored = alfred_desktop::walk(&mut tree, limits, known, abort);
    tree.keep_front();
    // Пустой итог после отказа записался бы как «изучено»: это ошибка. Пропажу окна отдаём
    // всегда: иначе раздел, который его закрыл, не запомнится и закроет его снова.
    if tree.refused.get() && explored.stop != Some(alfred_desktop::Stop::Gone) {
        return Err(super::careful::refused(hwnd));
    }
    Ok(explored)
}
