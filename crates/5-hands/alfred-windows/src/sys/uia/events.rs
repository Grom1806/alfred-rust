//! События UI Automation только на время хода: «в окне что-то перестроилось» и «фокус ушёл».
//!
//! Обработчик делает одно: прибавляет единицу к общему счётчику поколений. Кэш окна помнит
//! поколение, на котором построен, и при расхождении строится заново. Вне хода подписок нет:
//! покой не платит за события чужих программ.
//!
//! Подписки делает отдельный поток событий ([`crate::watch`]): ни снимок, ни действие их не ждут.
//!
//! Объекты COM написаны вручную (счётчик ссылок и таблица методов), чтобы не тянуть макрос
//! `implement` и его зависимости: обработчик маленький, а ошибка в нём видна по счётчику.

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering, fence};

use ::windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use ::windows::Win32::System::Com::SAFEARRAY;
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Vtbl,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationPropertyChangedEventHandler_Vtbl,
    IUIAutomationStructureChangedEventHandler, IUIAutomationStructureChangedEventHandler_Vtbl,
    StructureChangeType, TreeScope_Subtree, UIA_IsEnabledPropertyId, UIA_NamePropertyId,
    UIA_PROPERTY_ID,
};
use ::windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

/// Описание одного обработчика: общий каркас COM-объекта, разный только метод события.
macro_rules! handler {
    (
        $module:ident, $iface:ty, $vtbl:ident, $field:ident,
        fn($window:ident $(, $arg:ident: $ty:ty)*) $body:block
    ) => {
        mod $module {
            use super::*;

            #[repr(C)]
            struct Object {
                // Первое поле: указатель на объект и указатель на таблицу совпадают.
                vtbl: *const $vtbl,
                refs: AtomicU32,
                /// Окно, на которое подписан обработчик (0 — общий, например фокус).
                window: u64,
            }

            unsafe extern "system" fn query(
                this: *mut c_void,
                iid: *const GUID,
                out: *mut *mut c_void,
            ) -> HRESULT {
                if iid.is_null() || out.is_null() {
                    return E_POINTER;
                }
                // SAFETY: система передаёт действительные указатели на GUID и на место ответа;
                // `this` — наш объект, пока у вызывающего есть ссылка.
                unsafe {
                    if *iid == IUnknown::IID || *iid == <$iface as Interface>::IID {
                        *out = this;
                        add_ref(this);
                        S_OK
                    } else {
                        *out = core::ptr::null_mut();
                        E_NOINTERFACE
                    }
                }
            }

            unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
                // SAFETY: `this` — живой `Object`, пока счётчик больше нуля.
                let obj = unsafe { &*this.cast::<Object>() };
                obj.refs.fetch_add(1, Ordering::Relaxed) + 1
            }

            unsafe extern "system" fn release(this: *mut c_void) -> u32 {
                // SAFETY: `this` — живой `Object`; последний `Release` освобождает коробку,
                // которую создал `create`, ровно один раз.
                unsafe {
                    let left = (*this.cast::<Object>()).refs.fetch_sub(1, Ordering::Release) - 1;
                    if left == 0 {
                        fence(Ordering::Acquire);
                        drop(Box::from_raw(this.cast::<Object>()));
                    }
                    left
                }
            }

            unsafe extern "system" fn handle(this: *mut c_void $(, $arg: $ty)*) -> HRESULT {
                // SAFETY: `this` — наш объект, пока у вызывающего есть ссылка на обработчик.
                let $window = unsafe { (*this.cast::<Object>()).window };
                $body
                S_OK
            }

            static VTBL: $vtbl = $vtbl {
                base__: IUnknown_Vtbl {
                    QueryInterface: query,
                    AddRef: add_ref,
                    Release: release,
                },
                $field: handle,
            };

            /// Новый обработчик с одной ссылкой, которой владеет возвращённый интерфейс.
            pub(super) fn create(window: u64) -> $iface {
                let obj = Box::new(Object {
                    vtbl: &raw const VTBL,
                    refs: AtomicU32::new(1),
                    window,
                });
                // SAFETY: `Object` начинается с указателя на таблицу методов нужного интерфейса,
                // а счётчик ссылок равен единице: её отпустит `Drop` интерфейса через `Release`.
                unsafe { <$iface as Interface>::from_raw(Box::into_raw(obj).cast()) }
            }
        }
    };
}

handler!(
    structure,
    IUIAutomationStructureChangedEventHandler,
    IUIAutomationStructureChangedEventHandler_Vtbl,
    HandleStructureChangedEvent,
    fn(window, sender: *mut c_void, kind: StructureChangeType, runtime_id: *const SAFEARRAY) {
        let _ = kind;
        super::bump();
        super::super::live::on_structure(window, sender, runtime_id);
    }
);

handler!(
    property,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationPropertyChangedEventHandler_Vtbl,
    HandlePropertyChangedEvent,
    fn(window, sender: *mut c_void, property: UIA_PROPERTY_ID, value: VARIANT) {
        // Значение принадлежит вызывающему: наш Drop его бы очистил второй раз.
        core::mem::forget(value);
        let _ = property;
        super::bump();
        super::super::live::on_property(window, sender);
    }
);

handler!(
    focus,
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationFocusChangedEventHandler_Vtbl,
    HandleFocusChangedEvent,
    fn(window, sender: *mut c_void) {
        let _ = (window, sender);
        super::bump();
    }
);

/// Прибавить поколение: всё, что построено раньше, устарело.
fn bump() {
    super::bump_generation();
}

/// Подписки одного потока рук.
#[derive(Default)]
pub(super) struct Events {
    focus: Option<IUIAutomationFocusChangedEventHandler>,
    /// Окна, на структуру которых подписаны.
    watched: Vec<u64>,
}

impl Events {
    /// Есть ли хоть одна подписка.
    pub(super) fn any(&self) -> bool {
        self.focus.is_some() || !self.watched.is_empty()
    }

    /// Подписан ли на окно.
    pub(super) fn watching(&self, hwnd: u64) -> bool {
        self.watched.contains(&hwnd)
    }

    /// Подписаться на перестройки окна (и один раз на смену фокуса). Ложь — не вышло:
    /// тогда кэш этого окна не считается достоверным.
    pub(super) fn watch(
        &mut self,
        automation: &IUIAutomation,
        hwnd: u64,
        root: &IUIAutomationElement,
    ) -> bool {
        if self.watching(hwnd) {
            return true;
        }
        // Очередь перемен заводится до подписки: событие не должно упасть мимо неё.
        if super::live::enabled() {
            super::live::feed().watch(hwnd);
        }
        let handler = structure::create(hwnd);
        // SAFETY: `automation` и `root` живые, обработчик — наш объект с корректной таблицей;
        // кэш-запроса нет (`None`), нужен только факт события.
        let ok = unsafe {
            automation
                .AddStructureChangedEventHandler(
                    root,
                    TreeScope_Subtree,
                    None::<&IUIAutomationCacheRequest>,
                    &handler,
                )
                .is_ok()
        };
        if ok {
            // Имя и «включён» меняются без перестройки дерева; без этой подписки зеркало
            // окна не заметило бы смену надписи. Не вышло — окно не помечается слушаемым.
            let live = super::live::enabled();
            let props = [UIA_NamePropertyId, UIA_IsEnabledPropertyId];
            let handler = property::create(hwnd);
            // SAFETY: те же ручки и объект, массив свойств живёт до конца вызова.
            let props_ok = !live
                || unsafe {
                    automation
                        .AddPropertyChangedEventHandlerNativeArray(
                            root,
                            TreeScope_Subtree,
                            None::<&IUIAutomationCacheRequest>,
                            &handler,
                            &props,
                        )
                        .is_ok()
                };
            if !props_ok {
                super::live::feed().unwatch(hwnd);
                return false;
            }
            self.watched.push(hwnd);
            if self.focus.is_none() {
                let f = focus::create(0);
                // SAFETY: то же; фокус общий на рабочий стол, поэтому один раз.
                if unsafe {
                    automation
                        .AddFocusChangedEventHandler(None::<&IUIAutomationCacheRequest>, &f)
                        .is_ok()
                } {
                    self.focus = Some(f);
                }
            }
        }
        ok
    }

    /// Снять все подписки: ход кончился.
    pub(super) fn clear(&mut self, automation: &IUIAutomation) {
        // SAFETY: `automation` живой; снимает только обработчики, добавленные этим объектом.
        let _ = unsafe { automation.RemoveAllEventHandlers() };
        for hwnd in &self.watched {
            super::live::feed().unwatch(*hwnd);
        }
        self.focus = None;
        self.watched.clear();
    }
}

/// Подписка настоящая: свой экземпляр UI Automation в потоке событий.
pub(super) struct EventBackend {
    automation: IUIAutomation,
    events: Events,
    _com: super::ComGuard,
}

impl EventBackend {
    /// Поднять COM и UI Automation в потоке событий.
    pub(super) fn new() -> Option<Self> {
        let com = super::ComGuard::init()?;
        // SAFETY: COM в потоке инициализирован; CLSID — константа UIA, запрошенный
        // интерфейс совпадает с типом результата.
        let automation: IUIAutomation = unsafe {
            ::windows::Win32::System::Com::CoCreateInstance(
                &::windows::Win32::UI::Accessibility::CUIAutomation,
                None::<&IUnknown>,
                ::windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
            )
        }
        .ok()?;
        Some(Self {
            automation,
            events: Events::default(),
            _com: com,
        })
    }
}

impl crate::watch::Backend for EventBackend {
    fn watch(&mut self, hwnd: u64) -> bool {
        // Подписка на поддерево — тоже чтение: при запрете не подписываемся.
        if !super::careful::whole(hwnd) {
            return false;
        }
        // SAFETY: `automation` жив; мёртвый HWND даёт ошибку, а не неопределённое поведение.
        let Ok(root) = (unsafe { self.automation.ElementFromHandle(super::to_hwnd(hwnd)) }) else {
            return false;
        };
        self.events.watch(&self.automation, hwnd, &root)
    }

    fn clear(&mut self) {
        if self.events.any() {
            self.events.clear(&self.automation);
        }
    }
}
