//! Содержимое окна одним запросом `FindAllBuildCache(Subtree)`: рамка, вид, имя, выделение.
//!
//! Только чтение. Пароли пропускаются, значения полей не читаются (у поля берётся лишь подпись),
//! скрытые и нулевые по размеру элементы не нужны. Вид объекта выводится из типа управления
//! UI Automation и не зависит от программы.

use std::time::{Duration, Instant};

use ::windows::Win32::UI::Accessibility::{
    IUIAutomation6, TreeScope_Subtree, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_CustomControlTypeId, UIA_DataGridControlTypeId, UIA_DataItemControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_GroupControlTypeId,
    UIA_HasKeyboardFocusPropertyId, UIA_ImageControlTypeId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId, UIA_NamePropertyId, UIA_PaneControlTypeId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_TableControlTypeId, UIA_TextControlTypeId,
    UIA_TreeItemControlTypeId,
};
use ::windows::core::Interface;
use alfred_desktop::{
    Content, ContentCut, ContentItem, ContentKind, ContentLimits, UiRect, clip_name,
};

use super::explore::CALL_TIMEOUT_MS;
use super::{CLOCK_EVERY, Uia, UiaFail, cached_flag, to_hwnd};

/// Вид объекта по типу управления; `None` — это интерфейс программы, а не содержимое.
fn kind_of(control_type: i32) -> Option<ContentKind> {
    const IMAGE: i32 = UIA_ImageControlTypeId.0;
    const TABLE: i32 = UIA_TableControlTypeId.0;
    const GRID: i32 = UIA_DataGridControlTypeId.0;
    const DATA_ITEM: i32 = UIA_DataItemControlTypeId.0;
    const TEXT: i32 = UIA_TextControlTypeId.0;
    const DOCUMENT: i32 = UIA_DocumentControlTypeId.0;
    const LIST_ITEM: i32 = UIA_ListItemControlTypeId.0;
    const TREE_ITEM: i32 = UIA_TreeItemControlTypeId.0;
    const EDIT: i32 = UIA_EditControlTypeId.0;
    const GROUP: i32 = UIA_GroupControlTypeId.0;
    const PANE: i32 = UIA_PaneControlTypeId.0;
    const CUSTOM: i32 = UIA_CustomControlTypeId.0;
    match control_type {
        IMAGE => Some(ContentKind::Picture),
        TABLE | GRID => Some(ContentKind::Table),
        DATA_ITEM => Some(ContentKind::Cell),
        TEXT => Some(ContentKind::Text),
        DOCUMENT => Some(ContentKind::Document),
        LIST_ITEM | TREE_ITEM => Some(ContentKind::Item),
        EDIT => Some(ContentKind::Field),
        GROUP | PANE | CUSTOM => Some(ContentKind::Shape),
        _ => None,
    }
}

/// Нужен ли объект без имени: картинка, таблица и документ значимы и так.
const fn nameless_ok(kind: ContentKind) -> bool {
    matches!(
        kind,
        ContentKind::Picture | ContentKind::Table | ContentKind::Document
    )
}

impl Uia {
    /// Клиент для чтения содержимого: вызовы в программу ограничены по времени.
    pub(crate) fn for_content() -> Option<Self> {
        let uia = Self::new()?;
        if let Ok(a6) = uia.automation.cast::<IUIAutomation6>() {
            // SAFETY: `a6` — тот же живой объект; меняются только его сроки.
            unsafe {
                let _ = a6.SetConnectionTimeout(CALL_TIMEOUT_MS);
                let _ = a6.SetTransactionTimeout(CALL_TIMEOUT_MS);
            }
        }
        Some(uia)
    }

    /// Прочитать содержимое окна `hwnd`: не больше `limits.max_items` объектов и не дольше
    /// `deadline` на разбор (сам запрос к программе ограничен сроком рабочего потока).
    pub(crate) fn content(
        &self,
        hwnd: u64,
        limits: ContentLimits,
        deadline: Duration,
    ) -> Result<Content, UiaFail> {
        let started = Instant::now();
        // SAFETY: `automation` жив; запрос кэша и условие — новые объекты этого вызова, HWND —
        // число для системы (мёртвый даёт ошибку). Массив и элементы живут в этой функции.
        let all = self.guarded(hwnd, || unsafe {
            let cache = self
                .automation
                .CreateCacheRequest()
                .map_err(|_| UiaFail::Unavailable)?;
            for id in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_HasKeyboardFocusPropertyId,
            ] {
                cache.AddProperty(id).map_err(|_| UiaFail::Unavailable)?;
            }
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            let control = self
                .automation
                .ControlViewCondition()
                .map_err(|_| UiaFail::Unavailable)?;
            root.FindAllBuildCache(TreeScope_Subtree, &control, &cache)
                .map_err(|_| UiaFail::WindowGone)
        })?;
        // SAFETY: `all` — живой массив.
        let len = usize::try_from(unsafe { all.Length() }.unwrap_or(0)).unwrap_or(0);
        let mut out = Content::default();
        for i in 0..len {
            if i % CLOCK_EVERY == 0 && started.elapsed() > deadline {
                out.cut = Some(ContentCut::Time);
                break;
            }
            let Ok(idx) = i32::try_from(i) else { break };
            // SAFETY: `idx < Length()`.
            let Ok(el) = (unsafe { all.GetElement(idx) }) else {
                break;
            };
            // SAFETY: элемент построен с кэшем этих свойств.
            let (name, ctype, rect) = unsafe {
                (
                    el.CachedName().ok(),
                    el.CachedControlType().ok().map_or(0, |c| c.0),
                    el.CachedBoundingRectangle().ok(),
                )
            };
            let Some(kind) = kind_of(ctype) else { continue };
            if cached_flag(&el, UIA_IsPasswordPropertyId) {
                continue;
            }
            let rect = rect.map_or(
                UiRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                |r| UiRect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
            );
            if rect.is_empty() || cached_flag(&el, UIA_IsOffscreenPropertyId) {
                continue;
            }
            let name = name.map_or_else(Box::default, |b| clip_name(&String::from_utf16_lossy(&b)));
            if name.is_empty() && !nameless_ok(kind) {
                continue;
            }
            if out.items.len() >= limits.max_items {
                out.cut = Some(ContentCut::Count);
                break;
            }
            out.items.push(ContentItem {
                rect,
                kind,
                name,
                selected: cached_flag(&el, UIA_SelectionItemIsSelectedPropertyId),
                focused: cached_flag(&el, UIA_HasKeyboardFocusPropertyId),
            });
        }
        Ok(out)
    }
}
