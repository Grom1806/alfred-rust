//! Элемент UI Automation: чтение свойств, личность, нажатие и запись значения.

use crate::fields::Item;
use ::windows::Win32::Foundation::{HWND, RECT};
use ::windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationElementArray, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationRangeValuePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HelpTextPropertyId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId, UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_LegacyIAccessiblePatternId,
    UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId, UIA_PROPERTY_ID, UIA_PaneControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_RangeValuePatternId, UIA_SelectionItemPatternId,
    UIA_SliderControlTypeId, UIA_SpinnerControlTypeId, UIA_SplitButtonControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId,
    UIA_TreeItemControlTypeId, UIA_ValuePatternId,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetLastActivePopup, GetWindowTextLengthW, IsWindowVisible,
};
use ::windows::core::BSTR;
use alfred_desktop::{Patterns, UiElement, UiRect, UiRole, id_by_place};
use core::ffi::c_void;
use std::cell::Cell;
use std::time::Instant;

use super::{
    CLOCK_EVERY, FIND_BUDGET, HELP_NAME_MAX, MAX_ELEMENTS, MAX_RUNTIME_ID, OwnedArray, UiaFail,
    fail, pressed_fail,
};

/// Безымянный элемент, найденный по идентификатору, зовётся им: тогда проверка опасных
/// названий видит, что нажимает.
pub(super) fn named_by_id(mut el: UiElement) -> UiElement {
    if el.name.is_empty() {
        el.name = el.automation_id.clone();
    }
    el
}

/// Элемент для вызывающего: данные из кэша и идентификатор.
pub(super) fn element_of(item: &Item, runtime_id: Box<[i32]>, patterns: Patterns) -> UiElement {
    UiElement {
        runtime_id,
        name: item.name.clone(),
        role: item.role,
        enabled: item.enabled,
        automation_id: item.automation_id.clone(),
        rect: item.rect,
        patterns,
        over: item.over,
    }
}

/// Элементы массива списком, на один больше предела: так видно, что окно прочитано не целиком.
pub(super) fn listed(all: &IUIAutomationElementArray) -> Vec<IUIAutomationElement> {
    // SAFETY: `all` — живой массив; номера в пределах его длины.
    unsafe {
        let len = all.Length().unwrap_or(0);
        (0..len)
            .filter_map(|i| all.GetElement(i).ok())
            .take(MAX_ELEMENTS + 1)
            .collect()
    }
}

/// Разобрать кэш всех элементов массива в данные. Не больше [`MAX_ELEMENTS`] и [`FIND_BUDGET`].
/// Номер в списке равен номеру элемента.
pub(super) fn read_items(all: &[IUIAutomationElement]) -> Vec<Item> {
    let started = Instant::now();
    let mut items = Vec::with_capacity(all.len().min(MAX_ELEMENTS));
    let mut arrows = Vec::new();
    for (i, el) in all.iter().take(MAX_ELEMENTS).enumerate() {
        if i % CLOCK_EVERY == 0 && started.elapsed() > FIND_BUDGET {
            break;
        }
        items.push(read_item(el));
        // SAFETY: `el` получен из массива, построенного с кэшем этого свойства.
        if unsafe { el.CachedControlType() }.is_ok_and(|c| c == UIA_SplitButtonControlTypeId) {
            arrows.push(i);
        }
    }
    crate::fields::settle(&mut items);
    crate::fields::whole_with_part(&mut items, &arrows);
    items
}

/// Какое свойство говорит о каком образце.
pub(super) const PATTERN_PROPERTIES: [(UIA_PROPERTY_ID, Patterns); 7] = [
    (UIA_IsInvokePatternAvailablePropertyId, Patterns::INVOKE),
    (UIA_IsTogglePatternAvailablePropertyId, Patterns::TOGGLE),
    (
        UIA_IsSelectionItemPatternAvailablePropertyId,
        Patterns::SELECT,
    ),
    (
        UIA_IsExpandCollapsePatternAvailablePropertyId,
        Patterns::EXPAND,
    ),
    (UIA_IsValuePatternAvailablePropertyId, Patterns::VALUE),
    (UIA_IsScrollPatternAvailablePropertyId, Patterns::SCROLL),
    (
        UIA_IsScrollItemPatternAvailablePropertyId,
        Patterns::SCROLL_ITEM,
    ),
];

/// Булево свойство из кэша (образец доступен?); нет значения — нет.
pub(super) fn cached_flag(el: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> bool {
    // SAFETY: `el` получен из массива, построенного с кэшем этого свойства.
    unsafe { el.GetCachedPropertyValue(id) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

/// Доступные образцы из кэша запроса.
pub(super) fn cached_patterns(el: &IUIAutomationElement) -> Patterns {
    PATTERN_PROPERTIES
        .iter()
        .filter(|(id, _)| cached_flag(el, *id))
        .fold(Patterns::NONE, |all, (_, flag)| all.with(*flag))
}

/// Данные элемента из кэша запроса.
pub(super) fn read_item(el: &IUIAutomationElement) -> Item {
    // SAFETY: `el` получен из массива, построенного с кэшем этих свойств.
    let (name, ctype, enabled, auto_id, rect) = unsafe {
        (
            el.CachedName().ok(),
            el.CachedControlType().ok(),
            el.CachedIsEnabled().ok(),
            el.CachedAutomationId().ok(),
            el.CachedBoundingRectangle().ok(),
        )
    };
    let rect = rect
        .map(|r| UiRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
        .filter(|r| !r.is_empty());
    let to_box =
        |b: Option<BSTR>| b.map_or_default(|b| String::from_utf16_lossy(&b).into_boxed_str());
    let name = shown_name(to_box(name), || {
        // SAFETY: свойство запрошено тем же кэшем.
        let help = unsafe { el.GetCachedPropertyValue(UIA_HelpTextPropertyId) };
        help.ok().and_then(|v| BSTR::try_from(&v).ok())
    });
    // Панель без имени с классом поля это поле: своего вида UIA ему не назвала.
    let class_role = (name.is_empty() && ctype == Some(UIA_PaneControlTypeId))
        .then(|| {
            // SAFETY: свойство запрошено тем же кэшем.
            unsafe { el.CachedClassName() }.ok()
        })
        .flatten()
        .and_then(|c| crate::fields::class_role(&String::from_utf16_lossy(&c)));
    Item {
        over: false,
        by_class: class_role.is_some(),
        name,
        role: class_role.unwrap_or_else(|| ctype.map_or(UiRole::Other, |c| role_of(c.0))),
        enabled: enabled.is_some_and(::windows::core::BOOL::as_bool),
        automation_id: to_box(auto_id),
        rect,
        patterns: Cell::new(None),
    }
}

/// Как называть элемент: своё имя, а у значка без имени подсказка при наведении.
pub(super) fn shown_name(name: Box<str>, help: impl FnOnce() -> Option<BSTR>) -> Box<str> {
    if name.trim().is_empty()
        && let Some(help) = help()
    {
        let help = String::from_utf16_lossy(&help);
        let help = help.trim();
        if help.chars().count() <= HELP_NAME_MAX {
            return help.into();
        }
    }
    name
}

/// Тот ли это ещё элемент: имя спрашивается у него сейчас и получается тем же правилом, что и в
/// снимке ([`read_item`] и значок без имени и подсказки, названный по `AutomationId`).
pub(super) fn still_named(el: &IUIAutomationElement, want: &UiElement) -> bool {
    // SAFETY: `el` — элемент из массива снимка; мёртвый отвечает ошибкой.
    let Ok(name) = (unsafe { el.CurrentName() }) else {
        return false;
    };
    let name = shown_name(String::from_utf16_lossy(&name).into(), || {
        // SAFETY: тот же живой элемент.
        unsafe { el.CurrentHelpText() }.ok()
    });
    if name == want.name {
        return true;
    }
    name.is_empty()
        && want.automation_id == want.name
        // SAFETY: тот же живой элемент.
        && unsafe { el.CurrentAutomationId() }
            .is_ok_and(|id| String::from_utf16_lossy(&id) == *want.name)
}

/// На том же ли месте элемент стоит сейчас.
pub(super) fn still_placed(el: &IUIAutomationElement, want: &UiElement) -> bool {
    // SAFETY: `el` — элемент из массива снимка; мёртвый отвечает ошибкой.
    let now = unsafe { el.CurrentBoundingRectangle() };
    now.is_ok_and(|r| {
        want.rect.is_some_and(|w| {
            (r.left, r.top, r.right, r.bottom) == (w.left, w.top, w.right, w.bottom)
        })
    })
}

/// Непустая рамка целиком внутри `area`.
pub(super) fn within(r: RECT, area: UiRect) -> bool {
    r.right > r.left
        && r.bottom > r.top
        && r.left >= area.left
        && r.top >= area.top
        && r.right <= area.right
        && r.bottom <= area.bottom
}

/// Всё та же безымянная панель поля: вид по классу прежний, своего имени не появилось.
pub(super) fn still_nameless_field(el: &IUIAutomationElement, role: UiRole) -> bool {
    // SAFETY: `el` — элемент из массива снимка; мёртвый отвечает ошибкой.
    unsafe {
        el.CurrentName().is_ok_and(|n| n.is_empty())
            && el.CurrentClassName().is_ok_and(|c| {
                crate::fields::class_role(&String::from_utf16_lossy(&c)) == Some(role)
            })
    }
}

/// Записать значение в поле (`ValuePattern`); только для записываемых полей.
pub(super) fn write_value(target: &IUIAutomationElement, text: &str) -> Result<(), UiaFail> {
    let value = BSTR::from(text);
    // SAFETY: `target` — живой элемент; образец запрошен по его собственному идентификатору,
    // `value` живёт до конца вызова.
    unsafe {
        let p = target
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .filter(|p| {
                !p.CurrentIsReadOnly()
                    .is_ok_and(::windows::core::BOOL::as_bool)
            });
        // Ошибка самого поля не подменяется «нет образца»: иначе текст ушёл бы клавишами.
        let mut refused = UiaFail::Unsupported;
        if let Some(p) = p {
            match p.SetValue(&value) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    refused = match fail(&e) {
                        UiaFail::Unsupported => UiaFail::Refused,
                        other => other,
                    };
                }
            }
        }
        // Ползунок (толщина кисти Paint) принимает только число через `RangeValue`.
        let number: f64 = text.trim().parse().map_err(|_| refused)?;
        target
            .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
            .map_err(|_| refused)?
            .SetValue(number)
            .map_err(|e| fail(&e))
    }
}

/// Нажатие: `Invoke`, иначе `Toggle`, иначе `SelectionItem`, иначе `DoDefaultAction`.
/// Каждый образец запрашивается у самого элемента; отсутствующий — переход к следующему.
pub(super) fn press(el: &IUIAutomationElement) -> Result<(), UiaFail> {
    // SAFETY: `el` — живой элемент; интерфейсы образцов запрашиваются по их же идентификаторам.
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            return p.Invoke().map_err(|e| pressed_fail(&e));
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            return p.Toggle().map_err(|e| pressed_fail(&e));
        }
        if let Ok(p) =
            el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            return p.Select().map_err(|e| pressed_fail(&e));
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) {
            return p.DoDefaultAction().map_err(|e| pressed_fail(&e));
        }
    }
    Err(UiaFail::Unsupported)
}

/// Личность элемента: его номер, а если программа номера не дала, вид и место. Раньше элемент без
/// номера молча пропадал, и окна, которые рассказывают о себе только через MSAA, были пустыми.
pub(super) fn identity(el: &IUIAutomationElement, item: &Item) -> Option<Box<[i32]>> {
    runtime_id(el).or_else(|| id_by_place(item.role, item.rect))
}

pub(super) fn role_of(control_type: i32) -> UiRole {
    const BUTTON: i32 = UIA_ButtonControlTypeId.0;
    const CHECK_BOX: i32 = UIA_CheckBoxControlTypeId.0;
    const EDIT: i32 = UIA_EditControlTypeId.0;
    const HYPERLINK: i32 = UIA_HyperlinkControlTypeId.0;
    const LIST_ITEM: i32 = UIA_ListItemControlTypeId.0;
    const MENU_ITEM: i32 = UIA_MenuItemControlTypeId.0;
    const TAB_ITEM: i32 = UIA_TabItemControlTypeId.0;
    const COMBO_BOX: i32 = UIA_ComboBoxControlTypeId.0;
    const RADIO: i32 = UIA_RadioButtonControlTypeId.0;
    const TREE_ITEM: i32 = UIA_TreeItemControlTypeId.0;
    const TEXT: i32 = UIA_TextControlTypeId.0;
    const DOCUMENT: i32 = UIA_DocumentControlTypeId.0;
    const SPLIT_BUTTON: i32 = UIA_SplitButtonControlTypeId.0;
    const SLIDER: i32 = UIA_SliderControlTypeId.0;
    const SPINNER: i32 = UIA_SpinnerControlTypeId.0;
    match control_type {
        COMBO_BOX => UiRole::ComboBox,
        RADIO => UiRole::RadioButton,
        TREE_ITEM => UiRole::TreeItem,
        TEXT => UiRole::Text,
        DOCUMENT => UiRole::Document,
        // Кнопка со стрелкой списка: главное действие у неё то же, что у кнопки.
        BUTTON | SPLIT_BUTTON => UiRole::Button,
        SLIDER | SPINNER => UiRole::Number,
        CHECK_BOX => UiRole::CheckBox,
        EDIT => UiRole::Edit,
        HYPERLINK => UiRole::Hyperlink,
        LIST_ITEM => UiRole::ListItem,
        MENU_ITEM => UiRole::MenuItem,
        TAB_ITEM => UiRole::Tab,
        _ => UiRole::Other,
    }
}

/// Идентификатор элемента (живой вызов; зовём только для подходящих под запрос).
pub(super) fn runtime_id(el: &IUIAutomationElement) -> Option<Box<[i32]>> {
    // SAFETY: `GetRuntimeId` отдаёт одномерный SAFEARRAY из `i32` на наше владение;
    // `OwnedArray` его уничтожит. Размерность и размер элемента проверяем до чтения,
    // границы берём у самого массива, данные копируем между Access/Unaccess.
    unsafe {
        let raw = el.GetRuntimeId().ok()?;
        if raw.is_null() {
            return None;
        }
        let owned = OwnedArray(raw);
        let psa = owned.0;
        if (*psa).cDims != 1 || usize::try_from((*psa).cbElements).ok()? != size_of::<i32>() {
            return None;
        }
        let lower = SafeArrayGetLBound(psa, 1).ok()?;
        let upper = SafeArrayGetUBound(psa, 1).ok()?;
        let count = usize::try_from(upper.checked_sub(lower)?.checked_add(1)?).ok()?;
        if count == 0 || count > MAX_RUNTIME_ID {
            return None;
        }
        let mut data: *mut c_void = core::ptr::null_mut();
        SafeArrayAccessData(psa, &raw mut data).ok()?;
        let copy = if data.is_null() {
            None
        } else {
            Some(core::slice::from_raw_parts(data.cast::<i32>(), count).to_vec())
        };
        let _ = SafeArrayUnaccessData(psa);
        copy.map(Vec::into_boxed_slice)
    }
}

/// Длина заголовка модального диалога над окном, если он открыт (текст не читаем).
pub(super) fn modal_title_len(hwnd: u64) -> Option<usize> {
    let owner = to_hwnd(hwnd);
    // SAFETY: функции принимают любой дескриптор; для мёртвого вернут «нет».
    unsafe {
        let popup = GetLastActivePopup(owner);
        if popup == owner || popup.0.is_null() || !IsWindowVisible(popup).as_bool() {
            return None;
        }
        Some(usize::try_from(GetWindowTextLengthW(popup)).unwrap_or(0))
    }
}

/// Число обратно в дескриптор окна (невозможное значение даёт null, и система скажет «нет»).
pub(super) fn to_hwnd(h: u64) -> HWND {
    HWND(usize::try_from(h).unwrap_or(0) as *mut c_void)
}
