//! Состояние элементов, которые увидит мозг: включено ли, выбрано ли, что вписано. По одному
//! вопросу программе на элемент уже прочитанного окна.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, ToggleState_Off, ToggleState_On, UIA_IsPasswordPropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId, UIA_PROPERTY_ID,
    UIA_RangeValueValuePropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
};
use ::windows::core::BSTR;
use alfred_desktop::{ElementState, ToggleState, UiElement, UiRole};

use super::Uia;
use super::element::cached_flag;

/// Что спрашивается у каждого элемента одним запросом. Самого текста поля здесь нет: сначала
/// надо узнать, не пароль ли это.
pub(super) const ASKED: [UIA_PROPERTY_ID; 8] = [
    UIA_IsPasswordPropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_RangeValueValuePropertyId,
];

/// Выше этого, пикселей, поле уже не строка, а целый текст.
const LINE_PX: i32 = 72;

impl Uia {
    /// Состояние уже найденных в окне элементов `all`, не дольше `budget` на все вместе.
    pub(crate) fn states(
        &self,
        hwnd: u64,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>> {
        let began = Instant::now();
        self.sync_events();
        let kept = self.kept().map(RefCell::borrow);
        let here: Vec<_> = kept
            .iter()
            .filter_map(|c| c.as_ref().filter(|c| c.hwnd == hwnd))
            .collect();
        all.iter()
            .map(|want| {
                if began.elapsed() >= budget {
                    return None;
                }
                let found = here.iter().find_map(|c| c.known(want))?;
                self.state_now(&found.el, want)
            })
            .collect()
    }

    fn state_now(&self, el: &IUIAutomationElement, want: &UiElement) -> Option<ElementState> {
        // SAFETY: `el` из снимка, запрос создан тем же `automation`; мёртвый отвечает ошибкой.
        let now = unsafe { el.BuildUpdatedCache(&self.state_cache) }.ok()?;
        let has = |id| cached_flag(&now, id);
        let toggle = has(UIA_IsTogglePatternAvailablePropertyId)
            .then(|| {
                // SAFETY: свойство запрошено тем же кэшем.
                let v = unsafe { now.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId) };
                v.ok().and_then(|v| i32::try_from(&v).ok())
            })
            .flatten()
            .map(|s| match s {
                s if s == ToggleState_On.0 => ToggleState::On,
                s if s == ToggleState_Off.0 => ToggleState::Off,
                _ => ToggleState::Indeterminate,
            });
        let selected = has(UIA_IsSelectionItemPatternAvailablePropertyId)
            .then(|| has(UIA_SelectionItemIsSelectedPropertyId));
        Some(ElementState {
            enabled: want.enabled,
            toggle,
            selected,
            expanded: None,
            value: written(&now, want),
            scrolled: None,
        })
    }
}

/// Вписанное в поле одной строки или число ползунка.
fn written(now: &IUIAutomationElement, want: &UiElement) -> Option<Box<str>> {
    if !matches!(want.role, UiRole::Edit | UiRole::ComboBox | UiRole::Number) {
        return None;
    }
    // Не смогли узнать, пароль ли это: считаем паролем.
    // SAFETY: свойство запрошено тем же кэшем.
    let open = unsafe { now.GetCachedPropertyValue(UIA_IsPasswordPropertyId) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .is_some_and(|password| !password);
    let line = want.rect.is_none_or(|r| r.bottom - r.top <= LINE_PX);
    if open && line && cached_flag(now, UIA_IsValuePatternAvailablePropertyId) {
        // SAFETY: `now` — живой элемент; значение уже наше.
        let v = unsafe { now.GetCurrentPropertyValue(UIA_ValueValuePropertyId) }.ok()?;
        let v = BSTR::try_from(&v).ok()?;
        return Some(String::from_utf16_lossy(&v).into_boxed_str());
    }
    if want.role != UiRole::Number || !cached_flag(now, UIA_IsRangeValuePatternAvailablePropertyId)
    {
        return None;
    }
    // SAFETY: свойство запрошено тем же кэшем.
    let v = unsafe { now.GetCachedPropertyValue(UIA_RangeValueValuePropertyId) }.ok()?;
    Some(number_text(f64::try_from(&v).ok()?))
}

/// Число ползунка словами: «12», «37.5».
pub(super) fn number_text(v: f64) -> Box<str> {
    let v = format!("{v:.2}");
    v.trim_end_matches('0').trim_end_matches('.').into()
}
