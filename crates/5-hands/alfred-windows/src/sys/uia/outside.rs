//! Окно без содержимого его страниц и документов: кнопки, вкладки и поля самой программы.
//!
//! Страница на тысячи мест читается до секунды, а «открылась ли строка поиска» и «какие вкладки
//! открыты» от неё не зависят. Дерево проходится сверху по узлам, в документ не заходят.

use std::time::Instant;

use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ImageControlTypeId, UIA_RadioButtonControlTypeId, UIA_SeparatorControlTypeId,
    UIA_TextControlTypeId,
};
use alfred_desktop::{Patterns, UiElement, UiRect};

use super::element::{element_of, read_items, to_hwnd};
use super::{
    Cover, MAX_ELEMENTS, Uia, UiaFail, WALK_BUDGET, WinCache, careful, cover_of, generation,
};

/// Дальше этого узла идти незачем: внутри страницы её содержимое, а внутри кнопки, поля и подписи
/// только их же надписи.
fn ends_here(control_type: i32) -> bool {
    [
        UIA_DocumentControlTypeId,
        UIA_ButtonControlTypeId,
        UIA_EditControlTypeId,
        UIA_TextControlTypeId,
        UIA_HyperlinkControlTypeId,
        UIA_CheckBoxControlTypeId,
        UIA_RadioButtonControlTypeId,
        UIA_ImageControlTypeId,
        UIA_SeparatorControlTypeId,
    ]
    .iter()
    .any(|t| t.0 == control_type)
}

impl Uia {
    /// Элементы окна, кроме лежащих внутри его документов. Недочитанное окно это ошибка: из
    /// неполного списка не следует, что поля или вкладки нет.
    pub(crate) fn outside_documents(&self, hwnd: u64) -> Result<Vec<UiElement>, UiaFail> {
        let cover = cover_of(hwnd);
        let (elements, whole) = self.guarded_by_nodes(hwnd, |skips| {
            // SAFETY: `automation` жив; мёртвый HWND даёт ошибку.
            let root = unsafe { self.automation.ElementFromHandle(to_hwnd(hwnd)) }
                .map_err(|_| UiaFail::WindowGone)?;
            careful::descendants_without(
                &self.automation,
                &self.cache,
                root,
                (skips, ends_here),
                MAX_ELEMENTS,
                WALK_BUDGET,
            )
            .ok_or(UiaFail::Unsupported)
        })?;
        if !whole {
            return Err(UiaFail::Unsupported);
        }
        let part = part_of(hwnd, elements, cover)?;
        let found = part.everything();
        *self.outside.borrow_mut() = Some(part);
        Ok(found)
    }
}

/// Часть окна, прочитанная отдельно, для следующих вопросов. Искать в ней нельзя, а нажать найденное
/// или спросить о нём можно без чтения всего окна. Недочитанная часть это ошибка: из неполного списка
/// не следует, что поля или вкладки нет.
pub(super) fn part_of(
    hwnd: u64,
    elements: Vec<IUIAutomationElement>,
    cover: Cover,
) -> Result<WinCache, UiaFail> {
    let mut items = read_items(&elements);
    if items.len() < elements.len() {
        return Err(UiaFail::Unsupported);
    }
    let over = cover.0.iter();
    let over: Vec<UiRect> = over
        .filter_map(|&top| crate::sys::capture::seen_rect(top))
        .collect();
    crate::fields::beneath(&mut items, &over, cover.1);
    Ok(WinCache {
        hwnd,
        generation: generation(),
        at: Instant::now(),
        stale: true,
        drawn_from: elements.len(),
        elements,
        items,
        truncated: true,
        cover,
    })
}

impl WinCache {
    /// Всё, что в ней есть. Образцы не спрашиваются.
    pub(super) fn everything(&self) -> Vec<UiElement> {
        let one = |(i, item)| Some(element_of(item, self.id(i)?, Patterns::ALL));
        self.items.iter().enumerate().filter_map(one).collect()
    }
}
